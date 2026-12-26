//! The connection to gonk, against a door that speaks the same QUIC and says what a test tells it.

mod common;

use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::gonk_door::{write_bundle, Answer, GonkDoor};
use ikigai_t3_adapter::gonk::{GonkError, Inventory};
use ikigai_t3_adapter::quic::{QuicGonk, MAX_ANSWER, READ_LIMIT};
use ikigai_t3_adapter::schema::MAX_READS;

struct Scene {
    door: GonkDoor,
    home: tempfile::TempDir,
    gonk: QuicGonk,
}

const TOO_LARGE: &str = "gonk's answer is larger than 1024 KiB, the most this adapter reads.";

fn scene(answer: Answer) -> Scene {
    scene_within(answer, READ_LIMIT)
}

fn scene_within(answer: Answer, limit: Duration) -> Scene {
    let door = GonkDoor::open(answer);
    let home = tempfile::tempdir().unwrap();
    let files = door.enroll(home.path());
    Scene {
        gonk: QuicGonk::with_limit(door.address, files, limit),
        home,
        door,
    }
}

fn names(names: &[&str]) -> Result<Vec<String>, GonkError> {
    Ok(names.iter().map(|name| name.to_string()).collect())
}

fn refusal(gonk: &QuicGonk) -> String {
    gonk.names().unwrap_err().0
}

#[test]
fn it_lists_what_gonk_lists_now() {
    let scene = scene(Answer::ledgers(&["my-app", "other"]));
    assert_eq!(scene.gonk.names(), names(&["my-app", "other"]));
    // Nothing is remembered from one read to the next.
    scene.door.says(Answer::ledgers(&["other"]));
    assert_eq!(scene.gonk.names(), names(&["other"]));
    scene.door.says(Answer::ledgers(&[]));
    assert_eq!(scene.gonk.names(), names(&[]));
    assert_eq!(scene.door.asked(), 3);
}

#[test]
fn a_restarted_gonk_is_found_again() {
    let mut scene = scene(Answer::ledgers(&["my-app"]));
    assert_eq!(scene.gonk.names(), names(&["my-app"]));
    // Stopped and started between two reads.
    scene.door.stop();
    scene.door.start();
    assert_eq!(scene.gonk.names(), names(&["my-app"]));
    // Read while it is down.
    scene.door.stop();
    let asked = Instant::now();
    let down = refusal(&scene.gonk);
    assert!(asked.elapsed() < READ_LIMIT + Duration::from_secs(1));
    let start = format!("gonk could not be reached at {}: ", scene.door.address);
    let silent = format!(
        "gonk did not answer at {}. Check that it is running there, then try again.",
        scene.door.address
    );
    assert!(down.starts_with(&start) || down == silent, "{down}");
    scene.door.start();
    assert_eq!(scene.gonk.names(), names(&["my-app"]));
}

#[test]
fn a_gonk_that_says_nothing_is_not_waited_for() {
    let limit = Duration::from_millis(500);
    let scene = scene_within(Answer::Silence(Duration::from_secs(3)), limit);
    let asked = Instant::now();
    let sentence = format!(
        "gonk did not answer at {}. Check that it is running there, then try again.",
        scene.door.address
    );
    assert_eq!(refusal(&scene.gonk), sentence);
    assert!(asked.elapsed() < Duration::from_secs(2));
    // The next read is not behind the one that was given up.
    scene.door.says(Answer::ledgers(&["my-app"]));
    assert_eq!(scene.gonk.names(), names(&["my-app"]));

    // A port that takes every packet and never answers one.
    let hole = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = hole.local_addr().unwrap();
    let gonk = QuicGonk::new(address, scene.door.enroll(scene.home.path()));
    let asked = Instant::now();
    assert!(refusal(&gonk).starts_with("gonk did not answer at "));
    assert!(asked.elapsed() < READ_LIMIT);
}

#[test]
fn a_slow_gonk_has_the_whole_limit_to_begin() {
    let limit = Duration::from_secs(3);
    let slow = Answer::Silence(limit * 6 / 10);
    assert_eq!(scene_within(slow, limit).gonk.names(), names(&[]));
}

/// A read that never ends is given up, and its connection is counted until it does end.
#[test]
fn reads_that_never_end_do_not_pile_up() {
    let mut scene = scene_within(Answer::ledgers(&["my-app"]), Duration::from_secs(1));
    let closed = scene.door.allow_no_call();
    std::thread::scope(|threads| {
        for _ in 0..MAX_READS * 2 {
            threads.spawn(|| {
                let asked = Instant::now();
                assert!(refusal(&scene.gonk).starts_with("gonk did not answer at "));
                assert!(asked.elapsed() < Duration::from_millis(1500));
            });
        }
    });
    assert_eq!(closed.opened(), MAX_READS);
    // A gonk that is started again answers them, and the places are free.
    drop(closed);
    scene.door.start();
    let started = Instant::now();
    while scene.gonk.names() != names(&["my-app"]) {
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}

/// gonk gives a connection what the grant held when it was opened.
#[test]
fn each_read_is_on_a_connection_of_its_own() {
    let scene = scene(Answer::ledgers(&["my-app"]));
    for read in 1..=3 {
        scene.gonk.names().unwrap();
        assert_eq!(scene.door.opened.load(Ordering::SeqCst), read);
    }
}

#[test]
fn an_answer_that_never_ends_is_not_taken_in() {
    let scene = scene(Answer::Endless(64 * 1024, Duration::ZERO));
    assert_eq!(refusal(&scene.gonk), TOO_LARGE);
    // What was on its way comes on top, and no more: QUIC holds the rest back at gonk.
    let sent = scene.door.sent.load(Ordering::SeqCst);
    assert!(sent > MAX_ANSWER as u64);
    std::thread::sleep(Duration::from_millis(200));
    let sent = scene.door.sent.load(Ordering::SeqCst);
    assert!(sent < 32 * 1024 * 1024, "{sent}");
}

#[test]
fn an_answer_that_drips_in_is_held_to_the_same_limit() {
    let limit = Duration::from_secs(2);
    let scene = scene_within(Answer::Endless(1, Duration::from_millis(50)), limit);
    std::thread::scope(|threads| {
        for _ in 0..MAX_READS {
            threads.spawn(|| {
                let asked = Instant::now();
                assert!(refusal(&scene.gonk).starts_with("gonk did not answer at "));
                assert!(asked.elapsed() < limit * 5 / 4, "{:?}", asked.elapsed());
            });
        }
    });
    assert!(scene.door.sent.load(Ordering::SeqCst) > 5);
    // They gave their places back.
    scene.door.says(Answer::ledgers(&["my-app"]));
    assert_eq!(scene.gonk.names(), names(&["my-app"]));
}

#[test]
fn what_gonk_returns_is_bounded_and_made_plain() {
    let scene = scene(Answer::Text(" ".repeat(MAX_ANSWER + 1)));
    assert_eq!(refusal(&scene.gonk), TOO_LARGE);
    let too_old = "This version of ikigai-t3-adapter may be too old for that gonk.";
    for (answer, why) in [
        (r#"{"schema":2,"ledgers":[]}"#, "it is in format 2. "),
        (r#"{"ledgers":[]}"#, "missing field `schema`"),
        (r#"{"schema":1,"ledgers":[{}]}"#, "missing field `name`"),
        ("no ledgers\u{1b}[2J", "expected"),
    ] {
        scene.door.says(Answer::Text(answer.to_string()));
        let refused = refusal(&scene.gonk);
        let start = "gonk's list of ledgers cannot be read: ";
        assert!(refused.starts_with(start), "{refused}");
        assert!(refused.contains(why), "{refused}");
        assert!(refused.ends_with(too_old), "{refused}");
    }

    let why = format!("not\u{1b}[2J\nyours{}", "!".repeat(5_000));
    scene.door.says(Answer::Denied(why));
    let refused = refusal(&scene.gonk);
    let start = format!("gonk at {} refused this adapter: ", scene.door.address);
    assert!(refused.starts_with(&start), "{refused}");
    assert!(refused.contains("not\\u{1b}[2J\\nyours!!!"), "{refused}");
    let end = "!…. On gonk's machine, `ikigai-gonk client list` names the grant of this \
               certificate, and `gonk/grants.json` in gonk's config home has the ledgers of each \
               grant.";
    assert!(refused.ends_with(end), "{refused}");
    assert!(refused.len() < 600);
}

#[test]
fn only_an_enrolled_certificate_and_only_the_pinned_gonk() {
    let scene = scene(Answer::ledgers(&["my-app"]));
    let stranger = ikigai_quic::generate();
    let elsewhere = tempfile::tempdir().unwrap();
    let good = scene.door.enroll(scene.home.path());
    let server = std::fs::read_to_string(&good.server).unwrap();
    let files = write_bundle(elsewhere.path(), &stranger, &server);
    let refused = refusal(&QuicGonk::new(scene.door.address, files.clone()));
    let start = format!("gonk could not be reached at {}: ", scene.door.address);
    let end = ". Check that it is running there, and that it was restarted after `ikigai-gonk \
               client add`.";
    assert!(refused.starts_with(&start), "{refused}");
    assert!(refused.ends_with(end), "{refused}");

    // Something else at gonk's address, which does not hold the pinned certificate's key.
    let mut impostor = good.clone();
    impostor.server = files.client();
    let changed = format!(
        "What answers at {} is not the gonk this adapter knows: its certificate is not the one in \
         {}. If gonk got a new certificate, copy its `server.crt` there again.",
        scene.door.address,
        impostor.server.display()
    );
    assert_eq!(
        refusal(&QuicGonk::new(scene.door.address, impostor)),
        changed
    );
    assert_eq!(scene.door.asked(), 0);
}

#[test]
fn certificates_that_cannot_be_used_are_said_in_words() {
    let scene = scene(Answer::ledgers(&["my-app"]));
    let files = scene.door.enroll(scene.home.path());
    let said = || {
        let loaded = files.load().err().unwrap();
        // The same words reach T3 if it happens while running.
        assert_eq!(refusal(&scene.gonk), loaded);
        loaded
    };
    let key = files.dir.join("client.key");
    let good = std::fs::read_to_string(&key).unwrap();

    std::fs::write(&key, ikigai_quic::generate().key_pem).unwrap();
    let start = format!(
        "The certificate in {} cannot be used with gonk's in {}: ",
        files.dir.display(),
        files.server.display()
    );
    assert!(said().starts_with(&start), "{}", said());
    std::fs::write(&key, "not a key").unwrap();
    assert!(said().starts_with(&start), "{}", said());
    assert!(!said().contains("not a key"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&key, &good).unwrap();
        for mode in [0o640, 0o604, 0o620] {
            std::fs::set_permissions(&key, PermissionsExt::from_mode(mode)).unwrap();
            let sentence = format!(
                "Other people on this machine can open the private key {}. Make it yours alone \
                 with `chmod 600`.",
                key.display()
            );
            assert_eq!(said(), sentence);
        }
        std::fs::set_permissions(&key, PermissionsExt::from_mode(0o600)).unwrap();
        assert_eq!(scene.gonk.names(), names(&["my-app"]));
    }

    std::fs::remove_file(&files.server).unwrap();
    assert_eq!(
        files.load().err().unwrap(),
        format!(
            "There is no {}, which this program needs to sign in to gonk. On gonk's machine, run \
             `ikigai-gonk client add t3-adapter --ledger <ledger>=read` and restart gonk. Then \
             copy the folder it made to {}.",
            files.server.display(),
            files.dir.display()
        )
    );
}
