//! The connection to gonk, against a door that speaks the same QUIC and says what a test tells it.

mod common;

use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::gonk_door::{write_bundle, Answer, GonkDoor, Write};
use ikigai_core::Error;
use ikigai_t3_adapter::gonk::{Comments, GonkError, GonkState, Inventory, Items, State, Unwritten};
use ikigai_t3_adapter::items::{Ask, Sort, Status};
use ikigai_t3_adapter::quic::{QuicGonk, MAX_ANSWER, READ_LIMIT};
use ikigai_t3_adapter::reads::MAX_READS;
use serde_json::{json, Value};

struct Scene {
    door: GonkDoor,
    home: tempfile::TempDir,
    gonk: QuicGonk,
}

const TOO_LARGE: &str = "gonk's answer is larger than 2048 KiB, the most this adapter reads.";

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
    gonk.names().unwrap_err().said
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
fn label_discovery_reads_only_the_named_graph_and_checks_the_answer() {
    let answer = |bindings: Value| {
        Answer::Text(
            json!({"head": {"vars": ["label"]}, "results": {"bindings": bindings}}).to_string(),
        )
    };
    let scene = scene(answer(
        json!([{"label": {"type": "literal", "value": "bug"}}]),
    ));
    let labels = || scene.gonk.labels("my-app", 251);
    assert_eq!(labels(), names(&["bug"]));
    let last = scene.door.last.lock().unwrap().clone();
    assert_eq!(last[0], "urn:iki:store:graph-select");
    assert_eq!(last[1], "as=application/sparql-results+json");
    assert_eq!(last[2], "graph=urn:iki:ledger:graph:my-app");
    assert!(last[3].contains("SELECT DISTINCT ?label"));
    assert!(last[3].ends_with("ORDER BY ?label LIMIT 251"));
    assert!(scene
        .gonk
        .labels("my-app urn:iki:ledger:graph:other", 251)
        .is_err());
    assert_eq!(scene.door.asked(), 1);
    scene.door.says(answer(json!([])));
    assert_eq!(labels(), names(&[]));
    for bad in [
        json!([{}]),
        json!([{"label":{"type":"uri","value":"urn:x"}}]),
        Value::Null,
    ] {
        scene.door.says(answer(bad));
        assert!(labels().unwrap_err().said.contains("cannot be read"));
    }
    scene.door.says(Answer::Denied("no graph grant".into()));
    assert!(labels()
        .unwrap_err()
        .said
        .contains("does not let this adapter list the labels"));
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

    // gonk's own words are for the log, and T3 is told what a person can do.
    let why = format!("not\u{1b}[2J\nyours{}", "!".repeat(5_000));
    scene.door.says(Answer::Denied(why.clone()));
    let refused = scene.gonk.names().unwrap_err();
    let said = format!(
        "gonk at {} does not let this adapter list its ledgers. On gonk's machine, `ikigai-gonk \
         client list` names the grant of this certificate, and `gonk/grants.json` in gonk's \
         config home has the ledgers of each grant.",
        scene.door.address
    );
    assert_eq!(refused.said, said);
    assert_eq!(refused.gonk, Some(format!("denied: {why}")));
    // At a terminal, where nobody else would have them, gonk's words follow, made plain and short.
    let in_full = refused.in_full();
    assert!(
        in_full.starts_with(&format!(
            "{said} gonk said: denied: not\\u{{1b}}[2J\\nyours!!!"
        )),
        "{in_full}"
    );
    assert!(in_full.ends_with("!….") && in_full.len() < 800, "{in_full}");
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

/// An item as gonk writes one, with fields this program does not read.
fn item(number: u64) -> Value {
    json!({
        "number": number, "display": format!("#{number}"),
        "iri": format!("urn:iki:ledger:my-app:item:01test{number}"),
        "kind": null, "title": "An item", "body": "", "status": "open", "closed_reason": null,
        "priority": 1, "deferred": false, "labels": ["bug"], "author": null,
        "claim": { "holder": "robin", "purpose": null }, "created": "2026-01-01T00:00:00.000Z",
        "modified": "2026-01-02T00:00:00.000Z", "links": [], "comments": [],
        "omitted": ["body", "comments"], "a later field": {},
    })
}

fn list(items: &[u64], total: usize, offset: usize) -> Value {
    let items: Vec<_> = items.iter().map(|number| item(*number)).collect();
    json!({
        "schema": 1, "ledger": "my-app", "count": items.len(), "total": total, "offset": offset,
        "items": items, "unreadable": [],
    })
}

fn ask() -> Ask {
    Ask {
        ledger: "my-app".to_string(),
        status: None,
        holder: None,
        labels: Vec::new(),
        text: None,
        sort: Sort::Modified,
        limit: 3,
        offset: 0,
    }
}

#[test]
fn a_list_is_asked_for_in_gonks_words_and_without_its_text() {
    let scene = scene(Answer::Text(list(&[3, 2, 1], 9, 0).to_string()));
    let last = || scene.door.last.lock().unwrap().clone();
    let page = scene.gonk.page(&ask()).unwrap();
    assert_eq!((page.items.len(), page.total), (3, 9));
    assert_eq!(page.items[0].claim.as_ref().unwrap().holder, "robin");
    assert!(page.items[0].omits("body") && page.items[0].omits("comments"));
    assert_eq!(
        last(),
        [
            "urn:iki:ledger:my-app:items",
            "as=application/json",
            "comments=none",
            "limit=3",
            "offset=0",
            "omit=body,attribution",
            "sort=-modified",
            "status=all",
        ]
    );

    scene.door.says(Answer::Text(list(&[], 0, 50).to_string()));
    let whole = Ask {
        status: Some(Status::Open),
        holder: Some("robin & sam".to_string()),
        labels: vec!["bug".to_string(), "ui".to_string()],
        text: Some("a, b = c".to_string()),
        sort: Sort::Created,
        offset: 50,
        ..ask()
    };
    scene.gonk.page(&whole).unwrap();
    assert_eq!(
        last(),
        [
            "urn:iki:ledger:my-app:items",
            "as=application/json",
            "comments=none",
            "holder=robin & sam",
            "labels=bug,ui",
            "limit=3",
            "match=title,body",
            "offset=50",
            "omit=body,attribution",
            "sort=-created",
            "status=open",
            "text=a, b = c",
        ]
    );
    let closed = Ask {
        status: Some(Status::Closed),
        ..whole
    };
    scene.gonk.page(&closed).unwrap();
    assert!(last().contains(&"status=closed".to_string()));
}

#[test]
fn a_page_that_is_not_what_was_asked_for_is_refused() {
    let scene = scene(Answer::NotFound);
    let refused = |document: &Value| {
        scene.door.says(Answer::Text(document.to_string()));
        scene.gonk.page(&ask()).unwrap_err().said
    };
    let because = |why: &str| {
        format!(
            "gonk's list of the items in `my-app` cannot be read: {why}. This version of \
             ikigai-t3-adapter may be too old for that gonk."
        )
    };
    assert_eq!(
        scene.gonk.page(&ask()).unwrap_err().said,
        because("gonk has none")
    );
    let with = |change: fn(&mut Value)| {
        let mut document = list(&[3, 2, 1], 9, 0);
        change(&mut document);
        document
    };
    let not_the_page = because("it is not the page that was asked for");
    let short = because("it has fewer items than it says");
    let other = because("it has an item of another ledger");
    let number = because("it has an item with an impossible number");
    for (document, sentence) in [
        (
            with(|d| d["schema"] = json!(2)),
            because("it is in format 2"),
        ),
        (with(|d| d["ledger"] = json!("other")), not_the_page.clone()),
        (with(|d| d["offset"] = json!(3)), not_the_page.clone()),
        (list(&[4, 3, 2, 1], 9, 0), not_the_page),
        (list(&[2, 1], 9, 0), short.clone()),
        (list(&[], 1, 0), short),
        (
            with(|d| d["items"][1]["iri"] = json!("urn:iki:ledger:my-app2:item:01")),
            other.clone(),
        ),
        (
            with(|d| d["items"][1]["iri"] = json!("urn:iki:ledger:my-app:item:")),
            other,
        ),
        (with(|d| d["items"][1]["number"] = json!(0)), number.clone()),
        (
            with(|d| d["items"][1]["number"] = json!((1u64 << 53) + 1)),
            number,
        ),
    ] {
        assert_eq!(refused(&document), sentence);
    }
    for (field, says) in [
        ("total", "missing field `total`"),
        ("unreadable", "missing field `unreadable`"),
    ] {
        let mut document = list(&[3, 2, 1], 9, 0);
        document.as_object_mut().unwrap().remove(field);
        assert!(refused(&document).contains(says));
    }
    // A state this version does not know is not shown as one it does.
    let half = with(|d| d["items"][1]["status"] = json!("half-open"));
    assert!(refused(&half).contains("unknown variant `half-open`"));

    // The last page is as short as it says, and items gonk cannot read are why one is shorter.
    scene.door.says(Answer::Text(list(&[1], 1, 0).to_string()));
    assert_eq!(scene.gonk.page(&ask()).unwrap().items.len(), 1);
    let mut damaged = list(&[2, 1], 3, 0);
    let iri = "urn:iki:ledger:my-app:item:01test3";
    damaged["unreadable"] = json!([{ "iri": iri, "defects": ["missing ledger:number"] }]);
    scene.door.says(Answer::Text(damaged.to_string()));
    let page = scene.gonk.page(&ask()).unwrap();
    assert_eq!(
        (page.items.len(), page.unreadable),
        (2, vec![iri.to_string()])
    );
}

#[test]
fn an_item_is_there_or_not_or_could_not_be_read() {
    let mut row = item(12);
    row["omitted"] = json!([]);
    let whole = json!({ "schema": 1, "ledger": "my-app", "item": row });
    let name = "urn:iki:ledger:my-app:item:12";
    let scene = scene(Answer::Each(vec![(name, whole.to_string())]));
    let found = scene.gonk.item("my-app", "12").unwrap().unwrap();
    assert_eq!(found.number, 12);
    assert_eq!(
        scene.door.last.lock().unwrap().clone(),
        [name, "as=application/json", "comments=none"]
    );
    assert_eq!(scene.gonk.item("my-app", "13"), Ok(None));

    let refused = || scene.gonk.item("my-app", "12").unwrap_err().said;
    let because = |why: &str| {
        format!(
            "gonk's item in `my-app` cannot be read: {why}. This version of ikigai-t3-adapter may \
             be too old for that gonk."
        )
    };
    let mut other = whole.clone();
    other["ledger"] = json!("other");
    scene.door.says(Answer::Text(other.to_string()));
    assert_eq!(refused(), because("it is of another ledger"));
    other = whole.clone();
    other["item"]["iri"] = json!("urn:iki:ledger:other:item:01");
    scene.door.says(Answer::Text(other.to_string()));
    assert_eq!(refused(), because("it has an item of another ledger"));

    // Refused and gone are not "no such item".
    scene.door.says(Answer::Denied("no".to_string()));
    assert!(refused().contains(" does not let this adapter read this issue. "));
    scene.door.says(Answer::Text(" ".repeat(MAX_ANSWER + 1)));
    assert_eq!(refused(), TOO_LARGE);
    let address = scene.door.address;
    let mut scene = scene;
    scene.door.stop();
    let down = scene.gonk.item("my-app", "12").unwrap_err().said;
    assert!(down.contains(&address.to_string()), "{down}");
}

/// A gonk with comment pages leaves the comments out of the item, as it was asked, and gives the
/// newest page of them on the same connection.
#[test]
fn an_item_comes_with_the_newest_page_of_its_comments() {
    let name = "urn:iki:ledger:my-app:item:12";
    let source = "urn:iki:ledger:my-app:comment";
    let iri = "urn:iki:ledger:my-app:item:01test12";
    let mut row = item(12);
    row["omitted"] = json!(["comments"]);
    let whole = json!({ "schema": 1, "ledger": "my-app", "item": row });
    let comment = |n: u64| {
        json!({
            "id": format!("urn:iki:ledger:my-app:comment:0{n}"), "author": null,
            "time": "2026-01-03T00:00:00.000Z", "text": format!("comment {n}"), "kind": "comment",
        })
    };
    let page = json!({
        "schema": 1, "ledger": "my-app", "item": iri, "total": 9,
        "comments": [comment(9), comment(8)], "next": "urn:iki:ledger:my-app:comment:08",
    });
    let answers = vec![(name, whole.to_string()), (source, page.to_string())];
    let scene = scene(Answer::Each(answers));
    let found = scene.gonk.item("my-app", "12").unwrap().unwrap();
    let texts: Vec<_> = found.comments.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["comment 8", "comment 9"]);
    assert_eq!(found.comments_total, Some(9));
    assert_eq!(
        found.older.as_deref(),
        Some("urn:iki:ledger:my-app:comment:08")
    );
    assert!(!found.omits("comments"));
    assert_eq!(scene.door.opened.load(Ordering::SeqCst), 1);
    assert_eq!(
        scene.door.last.lock().unwrap().clone(),
        [
            source,
            "as=application/json",
            &format!("item={iri}"),
            "limit=100",
            "max-bytes=1048576",
        ]
    );

    // An older page names the comment it ends before.
    let older = scene
        .gonk
        .comments("my-app", iri, "urn:iki:ledger:my-app:comment:08", 50)
        .unwrap();
    assert_eq!(older.total, 9);
    assert_eq!(
        scene.door.last.lock().unwrap().clone(),
        [
            source,
            "as=application/json",
            "before=urn:iki:ledger:my-app:comment:08",
            &format!("item={iri}"),
            "limit=50",
            "max-bytes=1048576",
        ]
    );

    // A page of another item is not this item's.
    let mut other = page.clone();
    other["item"] = json!("urn:iki:ledger:my-app:item:01other");
    let answers = vec![(name, whole.to_string()), (source, other.to_string())];
    scene.door.says(Answer::Each(answers));
    let refused = scene.gonk.item("my-app", "12").unwrap_err().said;
    assert!(refused.contains("they are of another item"), "{refused}");

    // One comment larger than the adapter reads is said as that, and not as a large answer.
    let large = format!("{{\"schema\":1,\"x\":\"{}\"}}", "x".repeat(MAX_ANSWER));
    let answers = vec![(name, whole.to_string()), (source, large)];
    scene.door.says(Answer::Each(answers));
    assert_eq!(
        scene.gonk.item("my-app", "12").unwrap_err().said,
        "A comment of this issue is larger than 2048 KiB, the most this adapter reads, so T3 \
         cannot show it or the comments before it. Read them on gonk's page."
    );
}

#[test]
fn items_are_held_to_the_same_limit_as_ledgers() {
    let limit = Duration::from_millis(500);
    let scene = scene_within(Answer::Silence(Duration::from_secs(3)), limit);
    let asked = Instant::now();
    let silent = scene.gonk.page(&ask()).unwrap_err().said;
    assert!(silent.starts_with("gonk did not answer at "), "{silent}");
    let silent = scene.gonk.item("my-app", "12").unwrap_err().said;
    assert!(silent.starts_with("gonk did not answer at "), "{silent}");
    assert!(asked.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_connection_lost_during_an_answer_is_said_in_words() {
    let mut scene = scene(Answer::Endless(1024, Duration::from_millis(20)));
    let gonk = scene.gonk.clone();
    let reading = std::thread::spawn(move || gonk.page(&ask()).unwrap_err());
    while scene.door.sent.load(Ordering::SeqCst) == 0 {
        std::thread::sleep(Duration::from_millis(10));
    }
    scene.door.stop();
    let lost = reading.join().unwrap();
    assert_eq!(
        lost.said,
        format!(
            "The connection to gonk at {} was lost before gonk could list these items. Try again \
             in a moment.",
            scene.door.address
        )
    );
    assert!(lost.gonk.is_some(), "{lost:?}");
}

const ITEM: &str = "urn:iki:ledger:my-app:item:01test12";

fn written(door: &GonkDoor) -> Vec<Vec<String>> {
    door.written()
}

#[test]
fn a_comment_is_one_sink_of_its_item_and_its_text_and_nothing_else() {
    let scene = scene(Answer::NotFound);
    let text = "# Title\r\n---\n@robin \"q\" \\ \u{1f600} handback=true";
    assert_eq!(scene.gonk.comment("my-app", ITEM, text), Ok(()));
    assert_eq!(
        written(&scene.door),
        [vec![
            "urn:iki:ledger:my-app:comment".to_string(),
            format!("content={text}"),
            format!("item={ITEM}"),
        ]]
    );
    // It is no read.
    assert_eq!(scene.door.asked(), 0);
}

#[test]
fn a_comment_gonk_refuses_says_that_nothing_was_written() {
    let scene = scene(Answer::NotFound);
    let refused = |error: fn() -> Error| {
        *scene.door.write.lock().unwrap() = Write::Refuses(error);
        match scene.gonk.comment("my-app", ITEM, "Text.") {
            Err(Unwritten::Refused(why)) => {
                assert!(why.gonk.is_some(), "{why:?}");
                why.said
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        refused(|| Error::Denied("no comment grant".into())),
        "This program was given read access to the ledger `my-app` and not the right to comment \
         in it, so nothing was written. The section \"Allow comments\" of ikigai-t3-adapter's \
         README says how to allow it."
    );
    assert_eq!(
        refused(|| Error::NotFound("no item".into())),
        "gonk has no such issue now, so nothing was written. Load the issue again."
    );
    let address = scene.door.address;
    assert_eq!(
        refused(|| Error::InvalidArgument {
            name: "content".into(),
            detail: "no".into()
        }),
        format!(
            "gonk at {address} refused the comment, so nothing was written. The log where \
             `ikigai-t3-adapter serve` runs has gonk's reason."
        )
    );
    assert_eq!(
        refused(|| Error::RetryAfter {
            delay: Some(Duration::from_secs(3)),
            detail: String::new()
        }),
        "gonk is too busy to take a comment now, so nothing was written. Try again in 3 seconds."
    );
    // Each was sent once.
    assert_eq!(written(&scene.door).len(), 4);
}

/// The time runs out, or the connection is cut, after the comment was sent: nobody knows.
#[test]
fn a_comment_sent_without_an_answer_may_have_been_written() {
    let scene = scene_within(Answer::NotFound, Duration::from_millis(800));
    let maybe = |what: &str| {
        format!(
            "{what} after the comment was sent, so it may have been written. Load the issue again \
             to see whether it was, before you write it a second time."
        )
    };
    let address = scene.door.address;
    *scene.door.write.lock().unwrap() = Write::Silence(Duration::from_secs(20));
    let silent = scene.gonk.comment("my-app", ITEM, "Text.");
    let Err(Unwritten::Unknown(why)) = silent else {
        panic!("{silent:?}")
    };
    assert_eq!(
        why.said,
        maybe(&format!("gonk at {address} did not answer"))
    );
    assert_eq!(written(&scene.door).len(), 1);

    // Cut while gonk has it, well inside the limit.
    let mut scene = self::scene(Answer::NotFound);
    let address = scene.door.address;
    *scene.door.write.lock().unwrap() = Write::Silence(Duration::from_secs(20));
    let gonk = scene.gonk.clone();
    let writing = std::thread::spawn(move || gonk.comment("my-app", ITEM, "Cut."));
    while written(&scene.door).is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    scene.door.stop();
    let cut = writing.join().unwrap();
    let Err(Unwritten::Unknown(why)) = cut else {
        panic!("{cut:?}")
    };
    assert_eq!(
        why.said,
        maybe(&format!("The connection to gonk at {address} was lost"))
    );
    assert!(why.gonk.is_some(), "{why:?}");
    assert_eq!(written(&scene.door).len(), 1);

    // And a gonk that is not there was never sent anything.
    let down = scene.gonk.comment("my-app", ITEM, "Never.");
    let Err(Unwritten::NotSent(why)) = down else {
        panic!("{down:?}")
    };
    assert!(why.said.contains(&address.to_string()), "{why:?}");
    assert_eq!(written(&scene.door).len(), 1);
}

fn guarded_item() -> Value {
    let mut row = item(12);
    row["claim"] = Value::Null;
    row["omitted"] = json!([]);
    row["digest"] = json!(format!("sha256:{}", "a".repeat(64)));
    json!({"schema": 1, "ledger": "my-app", "item": row})
}

#[test]
fn state_write_sends_only_item_reason_and_the_read_digest() {
    let scene = scene(Answer::Text(guarded_item().to_string()));
    let id = "urn:iki:ledger:my-app:item:01test12";
    assert_eq!(
        scene.gonk.set_state("my-app", id, State::Done, "robin"),
        Ok(())
    );
    assert_eq!(scene.door.opened.load(Ordering::SeqCst), 1);
    assert_eq!(scene.door.asked(), 1);
    assert_eq!(
        written(&scene.door),
        vec![vec![
            "urn:iki:ledger:my-app:close".to_string(),
            format!("if_digest=sha256:{}", "a".repeat(64)),
            format!("item={id}"),
            "reason=done".to_string()
        ]]
    );
}

#[test]
fn state_write_outcomes_never_retry() {
    let scene = scene_within(
        Answer::Text(guarded_item().to_string()),
        Duration::from_millis(500),
    );
    let id = "urn:iki:ledger:my-app:item:01test12";
    let test = |write, expected: &str| {
        *scene.door.write.lock().unwrap() = write;
        let result = scene.gonk.set_state("my-app", id, State::Done, "robin");
        assert_eq!(result.unwrap_err().error().said, expected);
    };
    test(Write::Refuses(|| Error::Denied("no grant".into())), "This program does not have the right to close or reopen items in `my-app`, so nothing was written; see Allow closing and reopening in the README.");
    test(
        Write::Refuses(|| Error::Conflict("expected digest changed".into())),
        "The item changed, so nothing was written; load the issue again.",
    );
    test(
        Write::Refuses(|| Error::Conflict("close condition is not met".into())),
        "The item's close condition did not hold, so nothing was written; check it on gonk's page.",
    );
    test(Write::Refuses(|| Error::Conflict("another reason".into())), "gonk refused the state change, so nothing was written. Check the adapter's log for its reason.");
    test(Write::Silence(Duration::from_secs(2)), "The state change was sent and may have been written. Load the issue again before trying again.");
    assert_eq!(scene.door.written().len(), 5);
}

#[test]
fn state_read_failure_never_sends_a_write() {
    let scene = scene(Answer::Denied("no read grant".to_string()));
    let result = scene.gonk.set_state(
        "my-app",
        "urn:iki:ledger:my-app:item:01test12",
        State::Done,
        "robin",
    );
    assert!(matches!(result, Err(Unwritten::NotSent(_))));
    assert!(scene.door.written().is_empty());
}

#[test]
fn a_change_between_read_and_write_refuses_the_old_digest() {
    let original = guarded_item();
    let mut changed = original.clone();
    changed["item"]["title"] = json!("Changed");
    changed["item"]["digest"] = json!(format!("sha256:{}", "b".repeat(64)));
    let scene = scene(Answer::Text(original.to_string()));
    *scene.door.write.lock().unwrap() = Write::ChangeThenRefuse(Answer::Text(changed.to_string()));
    let id = "urn:iki:ledger:my-app:item:01test12";
    let result = scene.gonk.set_state("my-app", id, State::Done, "robin");
    assert!(matches!(result, Err(Unwritten::Refused(_))));
    assert_eq!(
        scene
            .gonk
            .item("my-app", "01test12")
            .unwrap()
            .unwrap()
            .title,
        "Changed"
    );
    assert_eq!(scene.door.written().len(), 1);
    assert!(scene.door.written()[0].contains(&format!("if_digest=sha256:{}", "a".repeat(64))));
}

/// A gonk whose close takes `if_claim_digest` (ikigai-ledger 0.28.6) gets the claim digest of the
/// same read, and the read leaves the item's comments out.
#[test]
fn a_close_sends_the_claim_digest_read_where_gonk_takes_it() {
    let mut read = guarded_item();
    read["item"]["claim_digest"] = json!(format!("sha256:{}", "c".repeat(64)));
    let scene = scene(Answer::Text(read.to_string()));
    scene.door.claim_guard.store(true, Ordering::SeqCst);
    let id = "urn:iki:ledger:my-app:item:01test12";
    assert_eq!(
        scene.gonk.set_state("my-app", id, State::Done, "robin"),
        Ok(())
    );
    assert_eq!(
        *scene.door.last.lock().unwrap(),
        vec![
            id.to_string(),
            "as=application/json".to_string(),
            "comments=none".to_string()
        ]
    );
    assert_eq!(
        written(&scene.door),
        vec![vec![
            "urn:iki:ledger:my-app:close".to_string(),
            format!("if_claim_digest=sha256:{}", "c".repeat(64)),
            format!("if_digest=sha256:{}", "a".repeat(64)),
            format!("item={id}"),
            "reason=done".to_string()
        ]]
    );
    // A reopen and a claim are guarded as before: only close takes the claim digest.
    let mut closed = read.clone();
    closed["item"]["status"] = json!("closed");
    closed["item"]["closed_reason"] = json!("done");
    scene.door.says(Answer::Text(closed.to_string()));
    assert_eq!(
        scene.gonk.set_state("my-app", id, State::Open, "robin"),
        Ok(())
    );
    assert_eq!(
        written(&scene.door)[1],
        vec![
            "urn:iki:ledger:my-app:reopen".to_string(),
            format!("if_digest=sha256:{}", "a".repeat(64)),
            format!("item={id}"),
        ]
    );
}

/// gonk's refusal of the claim digest reaches the person as one sentence: who claimed the item,
/// and that nothing was closed.
#[test]
fn a_claim_made_between_read_and_close_is_named_and_nothing_is_closed() {
    let mut read = guarded_item();
    read["item"]["claim_digest"] = json!(format!("sha256:{}", "c".repeat(64)));
    let scene = scene(Answer::Text(read.to_string()));
    scene.door.claim_guard.store(true, Ordering::SeqCst);
    let id = "urn:iki:ledger:my-app:item:01test12";
    let test = |write, expected: &str| {
        *scene.door.write.lock().unwrap() = write;
        let result = scene.gonk.set_state("my-app", id, State::Done, "robin");
        let Err(Unwritten::Refused(why)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(why.said, expected);
    };
    test(
        Write::Refuses(|| {
            Error::Conflict(format!(
                "#12 was not closed because the write expected claim digest sha256:{} and #12 is \
                 now held by sam at epoch 3, so nothing was written — read #12 again and, if the \
                 close is still wanted, retry with its new claim digest.",
                "c".repeat(64)
            ))
        }),
        "sam claimed this item just now, so nothing was closed.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict(
                "#12 was not closed because the write expected claim digest sha256:0 and #12 is \
                 now held by sam\u{1b}[31m, so nothing was written."
                    .into(),
            )
        }),
        "sam\\u{1b}[31m claimed this item just now, so nothing was closed.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict(
                "#12 was not closed because the write expected digest sha256:1 and #12 is now \
                 titled x, and #12 was not closed because the write expected claim digest \
                 sha256:0 and #12 is now held by sam at epoch 1, so nothing was written."
                    .into(),
            )
        }),
        "sam claimed this item just now, so nothing was closed.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict(
                "#12 was not closed because the write expected claim digest sha256:0 and #12 is \
                 now handed back and awaits its dispatcher, so nothing was written."
                    .into(),
            )
        }),
        "This item was handed back to its dispatcher just now, so nothing was closed.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict(
                "#12 was not closed because the write expected claim digest sha256:0 and nobody \
                 holds #12 any more, so nothing was written."
                    .into(),
            )
        }),
        "Who holds this item changed just now, so nothing was closed. Load the issue again.",
    );
    assert_eq!(scene.door.written().len(), 5);
}

/// A gonk that gives no claim digest while its close takes one is not sent a close.
#[test]
fn a_close_without_a_claim_digest_to_send_is_not_sent() {
    let scene = scene(Answer::Text(guarded_item().to_string()));
    scene.door.claim_guard.store(true, Ordering::SeqCst);
    let id = "urn:iki:ledger:my-app:item:01test12";
    let result = scene.gonk.set_state("my-app", id, State::Done, "robin");
    assert!(matches!(result, Err(Unwritten::NotSent(_))), "{result:?}");
    assert!(scene.door.written().is_empty());
}

#[test]
fn reopen_sends_only_item_and_the_read_digest() {
    let mut closed = guarded_item();
    closed["item"]["status"] = json!("closed");
    closed["item"]["closed_reason"] = json!("done");
    let scene = scene(Answer::Text(closed.to_string()));
    let id = "urn:iki:ledger:my-app:item:01test12";
    assert_eq!(
        scene.gonk.set_state("my-app", id, State::Open, "robin"),
        Ok(())
    );
    assert_eq!(
        written(&scene.door),
        vec![vec![
            "urn:iki:ledger:my-app:reopen".to_string(),
            format!("if_digest=sha256:{}", "a".repeat(64)),
            format!("item={id}")
        ]]
    );
}

fn claimed_item(holder: &str, principal: Option<&str>) -> Value {
    let mut whole = guarded_item();
    whole["item"]["claim"] = json!({ "holder": holder, "principal": principal });
    whole
}

#[test]
fn a_claim_sends_the_item_the_viewer_and_the_lease_and_nothing_else() {
    let scene = scene(Answer::Text(guarded_item().to_string()));
    let gonk = scene.gonk.clone().with_lease("90000s");
    let id = "urn:iki:ledger:my-app:item:01test12";
    assert_eq!(
        gonk.set_state("my-app", id, State::Claimed, "robin"),
        Ok(())
    );
    assert_eq!(
        written(&scene.door),
        vec![vec![
            "urn:iki:ledger:my-app:claim".to_string(),
            "content=robin".to_string(),
            format!("item={id}"),
            "lease=90000s".to_string(),
        ]]
    );
    // Seven days unless set.
    assert_eq!(
        scene.gonk.set_state("my-app", id, State::Claimed, "robin"),
        Ok(())
    );
    assert!(written(&scene.door)[1].contains(&"lease=604800s".to_string()));
}

#[test]
fn a_release_is_a_delete_from_the_principal_that_was_read() {
    let scene = scene(Answer::NotFound);
    let elsewhere = tempfile::tempdir().unwrap();
    let ours = scene
        .door
        .enroll(elsewhere.path())
        .load()
        .unwrap()
        .principal();
    let other = format!("urn:iki:host:gonk:client:{}", "f".repeat(64));
    let id = "urn:iki:ledger:my-app:item:01test12";
    // Another certificate's claim, even under the viewer's name, is never released.
    scene.door.says(Answer::Text(
        claimed_item("robin", Some(&other)).to_string(),
    ));
    let refused = scene
        .gonk
        .set_state("my-app", id, State::Unassigned, "robin");
    assert!(matches!(refused, Err(Unwritten::Refused(_))), "{refused:?}");
    assert!(written(&scene.door).is_empty());
    scene
        .door
        .says(Answer::Text(claimed_item("robin", Some(&ours)).to_string()));
    assert_eq!(
        scene
            .gonk
            .set_state("my-app", id, State::Unassigned, "robin"),
        Ok(())
    );
    assert_eq!(
        written(&scene.door),
        vec![vec![
            "delete urn:iki:ledger:my-app:claim".to_string(),
            format!("from={ours}"),
            format!("item={id}"),
        ]]
    );
}

#[test]
fn a_release_raced_by_a_new_holder_does_not_drop_the_new_claim() {
    let scene = scene(Answer::Text(claimed_item("robin", None).to_string()));
    let id = "urn:iki:ledger:my-app:item:01test12";
    // gonk's own words when `from` no longer holds the claim (ikigai-ledger 0.28.5).
    *scene.door.write.lock().unwrap() = Write::Refuses(|| {
        Error::Conflict(
            "my-app#12 is held by sam, not robin: a release with `from` is a compare-and-set"
                .into(),
        )
    });
    let raced = scene.gonk.set_state("my-app", id, State::Open, "robin");
    let Err(Unwritten::Refused(why)) = raced else {
        panic!("{raced:?}")
    };
    assert_eq!(
        why.said,
        "The claim changed hands or ended, so nothing was written. Load the issue again to see who \
         holds it."
    );
    // Sent once, and only from the holder that was read, for gonk recorded no principal.
    let sent = written(&scene.door);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains(&"from=robin".to_string()), "{sent:?}");
    // gonk's own words to a certificate that cannot close (ikigai-ledger 0.28.5): a denial, and
    // the sentence still does not send anybody to fix the grant.
    *scene.door.write.lock().unwrap() = Write::Refuses(|| {
        Error::Denied(
            "my-app#12 is held by robin, and this capability acts as `another`: a claim taken as a \
             principal is released by that principal"
                .into(),
        )
    });
    let raced = scene.gonk.set_state("my-app", id, State::Open, "robin");
    assert_eq!(raced.unwrap_err().error().said, why.said);
}

#[test]
fn gonks_refusal_of_a_claim_is_a_sentence_a_person_can_act_on() {
    let scene = scene(Answer::Text(guarded_item().to_string()));
    let id = "urn:iki:ledger:my-app:item:01test12";
    let test = |write, expected: &str| {
        *scene.door.write.lock().unwrap() = write;
        let result = scene.gonk.set_state("my-app", id, State::Claimed, "robin");
        assert_eq!(result.unwrap_err().error().said, expected);
    };
    test(
        Write::Refuses(|| Error::Denied("no grant".into())),
        "This program does not have the right to claim or release items in `my-app`, so \
         nothing was written; see Allow claiming and releasing in the README.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict(
                "my-app#12 was not claimed: its ready condition is not met. Nothing was written."
                    .into(),
            )
        }),
        "This item is not ready to be claimed, so nothing was written. Its page on gonk says what \
         it waits for.",
    );
    test(
        Write::Refuses(|| Error::Conflict("my-app#12 is offered to sam until then".into())),
        "This item is offered to somebody waiting for it, so nothing was written. Its page on \
         gonk says until when.",
    );
    test(
        Write::Refuses(|| {
            Error::Conflict("my-app#12 is closed: closed work is held by nobody".into())
        }),
        "This item was closed, so nothing was written. Load the issue again.",
    );
    // Nothing is sent a second time, and never with `takeover` or `early`.
    let sent = written(&scene.door);
    assert_eq!(sent.len(), 4);
    for write in sent {
        assert!(
            write
                .iter()
                .all(|arg| !arg.starts_with("takeover=") && !arg.starts_with("early=")),
            "{write:?}"
        );
    }
}
