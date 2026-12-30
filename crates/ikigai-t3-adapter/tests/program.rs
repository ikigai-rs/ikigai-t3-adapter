//! The program itself, run as a person runs it, in a child process.

mod common;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::gonk_door::{write_bundle, Answer, GonkDoor, Write};
use common::program::{configure, key_new, listening, program, run, text, Serving, LAST};
use common::{connect, Call, Reply};
use ikigai_t3_adapter::document::{MAX_BRACKETS, MAX_TEXT, MAX_VALUES, MAX_VALUE_DEPTH};
use ikigai_t3_adapter::quic::READ_LIMIT;
use serde_json::{json, Value};

/// A certificate for a gonk that is not there.
fn write_certificates(home: &Path) {
    write_bundle(
        home,
        &ikigai_quic::generate(),
        &ikigai_quic::generate().cert_pem,
    );
}

#[cfg(unix)]
#[test]
fn the_key_file_is_the_owners_alone_and_does_not_hold_the_key() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("t3-adapter").join("key.json");
    // An earlier file anyone could read does not make the new one readable.
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{}").unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).unwrap();

    let made = run(home.path(), &["key", "new"]);
    assert!(made.status.success());
    let printed = text(&made.stdout);
    let key = printed.strip_suffix('\n').unwrap();
    let secret = key.strip_prefix("gonkt3_").unwrap();
    assert_eq!(secret.len(), 52, "32 bytes in base32");

    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let kept = std::fs::read_to_string(&file).unwrap();
    let raw = data_encoding::BASE32_NOPAD
        .decode(secret.as_bytes())
        .unwrap();
    for form in [
        secret.to_string(),
        data_encoding::HEXLOWER.encode(&raw),
        data_encoding::BASE64.encode(&raw),
    ] {
        assert!(!kept.to_lowercase().contains(&form.to_lowercase()));
    }
    let names: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["key.json"], "nothing is left beside it");

    // The words around the key say what to do and never repeat it.
    let said = text(&made.stderr);
    assert!(!said.contains(secret));
    assert!(said.starts_with(
        "This is the only time the key is shown. Paste it into T3's Linear key field.\nIt works until "
    ));
    assert!(said.contains("Any earlier key has stopped working."));
}

#[test]
fn no_setting_opens_another_address() {
    let home = tempfile::tempdir().unwrap();
    key_new(home.path());
    for (line, says) in [
        (
            "t3-adapter.bind = \"0.0.0.0:0\"",
            "`t3-adapter.bind` is not a setting of this program, which reads t3-adapter.port, \
             t3-adapter.viewer, t3-adapter.gonk, t3-adapter.gonk-page, t3-adapter.cert-dir, \
             t3-adapter.server-cert and t3-adapter.claim-lease. It always listens on 127.0.0.1, \
             and no setting changes that.",
        ),
        (
            "t3-adapter.host = \"0.0.0.0\"",
            "It always listens on 127.0.0.1",
        ),
        (
            "t3-adapter.port = \"0.0.0.0:0\"",
            "`t3-adapter.port` must be a number",
        ),
    ] {
        std::fs::write(home.path().join("config.toml"), line).unwrap();
        let refused = run(home.path(), &["serve"]);
        assert_eq!(refused.status.code(), Some(1), "{line}");
        let said = text(&refused.stderr);
        assert!(said.contains(says), "{said}");
        assert!(!said.contains("Listening"), "{said}");
    }
    let flag = run(home.path(), &["serve", "--bind", "0.0.0.0:0"]);
    assert_eq!(flag.status.code(), Some(2));
}

#[test]
fn it_does_not_start_without_a_key() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "t3-adapter.port = 0\n").unwrap();
    let refused = run(home.path(), &["serve"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(
        text(&refused.stderr),
        "There is no key yet. Run `ikigai-t3-adapter key new`.\n"
    );
}

#[test]
fn a_port_in_use_and_an_unknown_command_are_said_in_words() {
    let home = tempfile::tempdir().unwrap();
    key_new(home.path());
    write_certificates(home.path());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let config = format!("t3-adapter.port = {port}\n");
    std::fs::write(home.path().join("config.toml"), config).unwrap();
    let refused = run(home.path(), &["serve"]);
    assert_eq!(refused.status.code(), Some(1));
    let said = text(&refused.stderr);
    let sentence = format!("127.0.0.1:{port} could not be opened: ");
    assert!(said.starts_with(&sentence), "{said}");

    let unknown = run(home.path(), &["start"]);
    assert_eq!(unknown.status.code(), Some(2));
    let said = text(&unknown.stderr);
    let start =
        "`start` is not a command.\n\nShows gonk ledgers in T3 Code's Issues panel, with comments and guarded state changes.\n";
    assert!(said.starts_with(start), "{said}");
}

#[test]
fn it_says_which_gonk_which_ledgers_where_it_listens_and_which_t3() {
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::start(home.path());
    let url = format!("http://127.0.0.1:{}/graphql", serving.port);
    let crt = home.path().join("t3-adapter/gonk/client.crt");
    let fingerprint =
        ikigai_quic::fingerprint_of_pem(&std::fs::read_to_string(&crt).unwrap()).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let said = [
        format!("ikigai-t3-adapter {version}, for T3 Code v0.1.17 and v0.1.18."),
        format!("gonk is at {}.", serving.gonk.address),
        format!(
            "The certificate is {}, with the fingerprint {fingerprint}.",
            crt.display()
        ),
        no_codes(home.path()),
        "T3 shows the ledger `my-app` as MYAPP.".to_string(),
        format!("Listening at {url}"),
        format!("Start T3's server with T3CODE_LINEAR_API_URL={url}"),
    ];
    assert_eq!(serving.banner[..7], said);
    assert_eq!(serving.banner.len(), 8);
    no_secret(&serving.banner.join("\n"), home.path(), Some(&serving.key));
    let teams = serving.call().send().body["data"]["teams"].clone();
    let my_app = json!({ "id": "my-app", "key": "MYAPP", "name": "my-app" });
    assert_eq!(teams["nodes"], json!([my_app]));
}

/// Said at the first start, and at any start after the file was lost.
fn no_codes(home: &Path) -> String {
    format!(
        "There is no codes file {}, so every ledger gets a new code. If T3 has shown your ledgers \
         before, stop this program and bring the file back first.",
        home.join("t3-adapter/codes.toml").display()
    )
}

/// Neither key is in what was said: not T3's, and not a line of the certificate's.
fn no_secret(said: &str, home: &Path, key: Option<&str>) {
    let pem = std::fs::read_to_string(home.join("t3-adapter/gonk/client.key")).unwrap();
    for line in pem.lines().chain(key) {
        assert!(!said.contains(line), "{said}");
    }
}

#[test]
fn check_says_the_same_and_changes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let mut gonk = GonkDoor::open(Answer::ledgers(&["my-app", "2026"]));
    configure(home.path(), &gonk);
    let codes = home.path().join("t3-adapter/codes.toml");
    let check = || run(home.path(), &["check"]);

    let good = check();
    let said = text(&good.stderr);
    assert!(good.status.success(), "{said}");
    let lines: Vec<&str> = said.lines().collect();
    assert!(lines[0].ends_with(", for T3 Code v0.1.17 and v0.1.18."));
    assert_eq!(lines[1], format!("gonk is at {}.", gonk.address));
    assert!(lines[2].starts_with("The certificate is "));
    assert_eq!(
        lines[3..],
        [
            &no_codes(home.path()),
            "T3 shows the ledger `my-app` as MYAPP.",
            "`2026` is not shown: its name makes no code, because a code starts with a letter. \
             Give it one with `ikigai-t3-adapter code set 2026 <CODE>`.",
            "Whether gonk lets T3 comment in each of these ledgers cannot be told without writing \
             a comment, which `check` never does. On gonk's machine, `ikigai-gonk client list` \
             shows this certificate's grant.",
        ]
    );
    assert!(gonk.written().is_empty());
    assert!(good.stdout.is_empty());
    no_secret(&said, home.path(), None);
    assert!(!codes.exists());

    // The one that is left out is not said to be missing from gonk.
    gonk.says(Answer::ledgers(&["2026"]));
    assert!(!text(&check().stderr).contains("no ledger yet"));

    gonk.says(Answer::ledgers(&[]));
    assert!(text(&check().stderr).ends_with(
        "T3 shows no ledger yet. gonk lists a ledger once something is filed in it and this \
         certificate may read it.\n"
    ));

    gonk.stop();
    let down = check();
    assert_eq!(down.status.code(), Some(1));
    let said = text(&down.stderr);
    assert!(said.contains("gonk is at "), "{said}");
    assert!(said.lines().last().unwrap().starts_with("gonk "), "{said}");
}

#[test]
fn a_collision_stops_the_start_until_a_code_is_set() {
    let home = tempfile::tempdir().unwrap();
    let gonk = GonkDoor::open(Answer::ledgers(&["my-app", "my_app", "2026"]));
    configure(home.path(), &gonk);
    key_new(home.path());
    let collision = "`my-app` and `my_app` are not shown: their names make the same code, MYAPP. \
                     Give one of them another with `ikigai-t3-adapter code set my-app <CODE>`.\n";
    for command in ["serve", "check"] {
        let refused = run(home.path(), &[command]);
        assert_eq!(refused.status.code(), Some(1));
        let said = text(&refused.stderr);
        assert!(said.ends_with(collision), "{said}");
        assert!(!said.contains("Listening"), "{said}");
    }

    let set = |ledger: &str, code: &str| {
        let done = run(home.path(), &["code", "set", ledger, code]);
        (done.status.code().unwrap(), text(&done.stderr))
    };
    let shows = "T3 shows the ledger `my_app` as APP from its next query on.\n";
    assert_eq!(set("my_app", "app"), (0, shows.to_string()));
    let already = "The ledger `my_app` has the code APP already.\n";
    assert_eq!(set("my_app", "APP"), (0, already.to_string()));
    let unknown = "gonk lists no ledger named `my-ap` for this certificate, so no code was set.\n";
    assert_eq!(set("my-ap", "MA"), (1, unknown.to_string()));
    assert_eq!(set("my-app", "APP").0, 1);
    assert_eq!(set("my-app", "1").0, 1);
    let short = run(home.path(), &["code", "set", "my-app"]);
    assert_eq!(short.status.code(), Some(2));
    let needs = "`code set` needs a ledger and a code, as in `code set my-app APP`.\n";
    assert!(text(&short.stderr).starts_with(needs));

    let serving = Serving::over(home.path(), gonk);
    let key_of = |n: usize| {
        let answer = serving.call().send();
        answer.body["data"]["teams"]["nodes"][n]["key"].clone()
    };
    assert_eq!([key_of(0), key_of(1)], [json!("APP"), json!("MYAPP")]);
    // A code set while it runs is used at the next query.
    assert_eq!(set("2026", "Y2026").0, 0);
    assert_eq!(key_of(2), json!("Y2026"));
}

#[test]
fn commands_at_the_same_time_lose_no_code() {
    let home = tempfile::tempdir().unwrap();
    let ledgers: Vec<String> = (0..8).map(|n| format!("{n}")).collect();
    let names: Vec<&str> = ledgers.iter().map(String::as_str).collect();
    let gonk = GonkDoor::open(Answer::ledgers(&names));
    configure(home.path(), &gonk);
    let running: Vec<Child> = names
        .iter()
        .map(|name| {
            let mut command = program(home.path());
            command.args(["code", "set", name, &format!("L{name}")]);
            command.spawn().unwrap()
        })
        .collect();
    for mut child in running {
        assert!(child.wait().unwrap().success());
    }
    let kept = std::fs::read_to_string(home.path().join("t3-adapter/codes.toml")).unwrap();
    for name in names {
        assert!(kept.contains(&format!("{name} = \"L{name}\"\n")), "{kept}");
    }
}

#[test]
fn a_ledger_that_collides_while_it_runs_is_said_once_and_the_rest_is_served() {
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::start(home.path());
    let later = Answer::ledgers(&["a-b", "ab", "my-app", "x;y"]);
    serving.gonk.says(later);
    for _ in 0..3 {
        let reply = serving.call().send();
        let nodes = &reply.body["data"]["teams"]["nodes"];
        assert_eq!(nodes.as_array().unwrap().len(), 1, "{}", reply.body);
        assert_eq!(nodes[0]["key"], "MYAPP");
    }
    let said: Vec<String> = serving.later.try_iter().collect();
    assert_eq!(
        said,
        [
            "`a-b` and `ab` are not shown: their names make the same code, AB. Give one of them \
             another with `ikigai-t3-adapter code set a-b <CODE>`.",
            "gonk lists a ledger named `x;y`, which is not shown: this version of \
             ikigai-t3-adapter does not know such a name.",
        ]
    );
}

#[test]
fn codes_that_go_missing_while_it_runs_are_not_given_again() {
    let home = tempfile::tempdir().unwrap();
    let gonk = GonkDoor::open(Answer::ledgers(&["my-app"]));
    configure(home.path(), &gonk);
    let set = run(home.path(), &["code", "set", "my-app", "APP"]);
    assert!(set.status.success());
    let serving = Serving::over(home.path(), gonk);
    assert!(!serving.banner.contains(&no_codes(home.path())));
    let codes = home.path().join("t3-adapter/codes.toml");
    let kept = std::fs::read(&codes).unwrap();

    std::fs::remove_file(&codes).unwrap();
    serving.gonk.says(Answer::ledgers(&["my-app", "app"]));
    let sentence = format!(
        "The codes file {} no longer says that APP is the code of `my-app`, which it said before. \
         Nothing was written. Bring the file back. If it is back already, start this program \
         again. Without the file, ledgers may get other codes, and T3 may show one ledger for \
         another.",
        codes.display()
    );
    let reply = serving.call().send();
    assert_eq!((reply.status, reply.refusal()), (200, &sentence[..]));
    assert!(!codes.exists());

    std::fs::write(&codes, kept).unwrap();
    let reply = serving.call().send();
    let nodes = &reply.body["data"]["teams"]["nodes"];
    assert_eq!(nodes.as_array().unwrap().len(), 1, "{}", reply.body);
    assert_eq!(nodes[0]["key"], "APP");
    assert_eq!(nodes[0]["name"], "my-app");
}

#[cfg(unix)]
#[test]
fn a_new_ledger_whose_code_cannot_be_written_hides_no_other() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::start(home.path());
    let folder = home.path().join("t3-adapter");
    let allow = |mode| std::fs::set_permissions(&folder, PermissionsExt::from_mode(mode)).unwrap();
    allow(0o500);
    serving.gonk.says(Answer::ledgers(&["my-app", "new"]));
    for _ in 0..3 {
        let reply = serving.call().send();
        let nodes = &reply.body["data"]["teams"]["nodes"];
        assert_eq!(nodes.as_array().unwrap().len(), 1, "{}", reply.body);
        assert_eq!(nodes[0]["key"], "MYAPP");
    }
    allow(0o700);
    let reply = serving.call().send();
    assert_eq!(reply.body["data"]["teams"]["nodes"][1]["key"], "NEW");
    let said: Vec<String> = serving.later.try_iter().collect();
    let sentence = format!(
        "`new` is not shown, because a new code must be written down first. {} could not be \
         written: permission denied.",
        folder.join("codes.toml").display()
    );
    assert_eq!(said, [sentence]);
}

#[test]
fn it_starts_without_gonk_and_finds_it_later() {
    let home = tempfile::tempdir().unwrap();
    let mut gonk = GonkDoor::open(Answer::ledgers(&["my-app"]));
    gonk.stop();
    let mut serving = Serving::over(home.path(), gonk);
    let missing = &serving.banner[4];
    assert!(missing.starts_with("gonk "), "{missing}");
    assert!(
        missing.ends_with(" T3's next query tries again."),
        "{missing}"
    );
    // T3 is told why, not shown an empty list, and not told that its key is wrong.
    let reply = serving.call().send();
    assert_eq!(reply.status, 200);
    assert!(missing.starts_with(reply.refusal()), "{reply:?}");
    assert!(!home.path().join("t3-adapter/codes.toml").exists());

    serving.gonk.start();
    let reply = serving.call().send();
    assert_eq!(reply.body["data"]["teams"]["nodes"][0]["key"], "MYAPP");
}

/// It is let in and may ask nothing. No limit of the connection's own ends that wait.
#[test]
fn a_gonk_that_allows_no_call_holds_up_neither_the_start_nor_t3() {
    let home = tempfile::tempdir().unwrap();
    let mut gonk = GonkDoor::open(Answer::ledgers(&["my-app"]));
    let _closed = gonk.allow_no_call();
    let started = Instant::now();
    let serving = Serving::over(home.path(), gonk);
    let silent = format!(
        "gonk did not answer at {}. Check that it is running there, then try again.",
        serving.gonk.address
    );
    assert_eq!(
        serving.banner[4],
        format!("{silent} T3's next query tries again.")
    );
    assert_eq!(serving.call().send().refusal(), silent);
    let took = started.elapsed();
    assert!(took < READ_LIMIT * 2 + Duration::from_secs(4), "{took:?}");
}

#[test]
fn a_damaged_codes_file_or_a_missing_certificate_stops_the_start() {
    let home = tempfile::tempdir().unwrap();
    let gonk = GonkDoor::open(Answer::ledgers(&["my-app"]));
    configure(home.path(), &gonk);
    key_new(home.path());
    let codes = home.path().join("t3-adapter/codes.toml");
    std::fs::write(&codes, "format = 1\n[codes]\na = \"X\"\nb = \"X\"\n").unwrap();
    let damaged = format!(
        "The codes file {} cannot be used: it gives X to two ledgers. It was left as it is. \
         Correct it or bring back a copy. Without it, a ledger may get another code than the one \
         in T3's issue keys.\n",
        codes.display()
    );
    for command in ["serve", "check"] {
        let refused = run(home.path(), &[command]);
        assert_eq!(refused.status.code(), Some(1));
        let said = text(&refused.stderr);
        assert!(said.ends_with(&damaged), "{said}");
    }
    assert_eq!(gonk.asked(), 0);

    std::fs::remove_dir_all(home.path().join("t3-adapter/gonk")).unwrap();
    let refused = run(home.path(), &["serve"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(text(&refused.stderr).starts_with("There is no "));
}

/// A read that gonk never answers holds a thread of the program, and must not hold the program.
#[cfg(unix)]
#[test]
fn it_stops_when_it_is_told_to_even_during_a_read() {
    let home = tempfile::tempdir().unwrap();
    let mut serving = Serving::start(home.path());
    let hang = Answer::Silence(Duration::from_secs(5));
    serving.gonk.says(hang);
    let asked = serving.gonk.asked();
    let call = serving.call();
    let waiting = std::thread::spawn(move || {
        // The answer never comes, because the program is gone.
        let _ = std::panic::catch_unwind(|| call.send());
    });
    let started = Instant::now();
    while serving.gonk.asked() == asked {
        assert!(started.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    let told = Instant::now();
    let pid = serving.child.id().to_string();
    assert!(Command::new("kill").arg(pid).status().unwrap().success());
    serving.child.wait().unwrap();
    assert!(told.elapsed() < Duration::from_secs(1));
    waiting.join().unwrap();
}

/// The parser recurses on a worker's 2 MiB stack, and an overflow aborts the process. So the
/// adapter is a child here: this test survives to say that it did not. Of these documents, the
/// lists and objects a few hundred deep are the ones that overflowed; past about 700 the parser's
/// own limit stops it first.
#[test]
fn a_document_that_nests_too_deep_is_refused_and_the_process_lives() {
    let home = tempfile::tempdir().unwrap();
    let mut serving = Serving::start(home.path());
    let brackets = |query: &str| query.matches(['{', '[', '(']).count();
    let mut answers = |reply: Reply, says: &str| {
        assert_eq!(reply.status, 200);
        assert!(reply.refusal().contains(says), "{}", reply.refusal());
        assert!(serving.child.try_wait().unwrap().is_none());
    };
    let port = serving.port;
    let key = serving.key.clone();
    let call = || Call::as_node_sends_it(port, &key);

    let too_many = "opening brackets, and this adapter reads at most 128.";
    let values = |n: usize, open: &str, close: &str| {
        format!("{{a(b:{}1{})}}", open.repeat(n), close.repeat(n))
    };
    for deep in [
        values(400, "[", "]"),
        values(600, "[", "]"),
        values(400, "{c:", "}"),
        values(600, "{c:", "}"),
        "{a".repeat(20_000),
        format!("{{a(b:{}", "[".repeat(50_000)),
        format!("query($a:{}", "[".repeat(50_000)),
        // Strings and comments that seem to close what was opened.
        format!("{{a(b:{}", "[\"]\"#]\n".repeat(6_000)),
    ] {
        answers(call().query(&deep).send(), too_many);
    }

    // At the limit exactly, the parser runs, and what it read is measured before anything else
    // walks it. The library itself never sees values as deep as these.
    let fields = MAX_BRACKETS;
    let deepest = format!("{}a{}", "{a".repeat(fields - 1) + "{", "}".repeat(fields));
    assert_eq!(brackets(&deepest), MAX_BRACKETS);
    answers(call().query(&deepest).send(), "The query");
    let list = MAX_BRACKETS - 2;
    let deepest = values(list, "[", "]");
    assert_eq!(brackets(&deepest), MAX_BRACKETS);
    let values_nest = "The query's values nest 126 levels deep with its variables, and this \
                       adapter reads at most 16.";
    answers(call().query(&deepest).send(), values_nest);
    let deepest = values(list, "{c:", "}");
    answers(call().query(&deepest).send(), values_nest);

    let mut filter = "{\"and\":[".repeat(5_000);
    filter = format!("{{\"query\":\"{{a}}\",\"variables\":{{\"filter\":{filter}");
    let reply = call().body(filter).send();
    assert_eq!(reply.status, 400);
    assert!(serving.child.try_wait().unwrap().is_none());
}

/// T3Issues' first page, with a filter around `$f`, the way a program that is not T3 could write it.
fn issues(filter: &str, declared: &str, f: Value) -> Value {
    json!({
        "query": format!(
            "query T3Issues($f:IssueFilter!{declared}){{issues(first:1,filter:{filter},orderBy:createdAt)\
             {{nodes{{id}}}}}}"
        ),
        "variables": { "f": f },
    })
}

/// The library writes a variable out at every use, so a request of a few kilobytes could nest far
/// enough to abort the process, or come to gigabytes. Each of these is refused before that, within
/// two seconds even on a busy machine, and the process lives.
#[test]
fn variables_that_nest_or_multiply_are_refused_before_they_are_written_out() {
    let home = tempfile::tempdir().unwrap();
    let mut serving = Serving::start(home.path());
    let nested = |n: usize| (0..n).fold(json!({}), |inside, _| json!({ "and": inside }));
    let around = |n: usize, f: &str| format!("{}{f}{}", "{and:".repeat(n), "}".repeat(n));
    let uses = |n: usize| format!("{{or:[{}]}}", "$f ".repeat(n));
    let empties = |n: usize| json!({ "or": vec![json!({}); n] });
    let depth = |n: usize| {
        format!(
            "The query's values nest {n} levels deep with its variables, and this adapter reads at \
             most {MAX_VALUE_DEPTH}."
        )
    };
    let count = format!(
        "The query comes to more than {MAX_VALUES} values once its variables are written out."
    );
    let text = format!(
        "The query comes to more than {} KiB of text once its variables and fragments are written \
         out.",
        MAX_TEXT / 1024
    );
    let titles = |n: usize| format!("{{title:{{in:[{}]}}}}", "$t ".repeat(n));
    let long = |uses: usize| {
        let mut request = issues(&titles(uses), " $t:String!", json!({}));
        request["variables"]["t"] = json!("x".repeat(30_000));
        request
    };
    // The same three through the default a query declares, with nothing sent.
    let default = |filter: &str, default: &str| {
        let query = format!(
            "query T3Issues($f:IssueFilter={default}){{issues(first:1,filter:{filter},orderBy:createdAt)\
             {{nodes{{id}}}}}}"
        );
        json!({ "query": query })
    };
    let list = format!("{{number:{{in:[{}]}}}}", "0 ".repeat(5_000));
    let string = format!("{{title:{{eq:\"{}\"}}}}", "x".repeat(30_000));

    let cases = [
        // 38 levels in the variable were enough to abort a debug build.
        (issues(&around(110, "$f"), "", nested(38)), depth(149)),
        (issues(&around(110, "$f"), "", nested(124)), depth(235)),
        (issues("{}", "", nested(124)), depth(125)),
        // These came to 0.8, 4.4 and over 12 GB. The smallest is first, for the day this fails.
        (issues(&uses(300), "", empties(3_000)), count.clone()),
        (issues(&uses(1_000), "", empties(5_000)), count.clone()),
        (issues(&uses(2_000), "", empties(9_000)), count.clone()),
        (long(1_000), text.clone()),
        // And this to 950 MB, in 60 KB of body.
        (long(10_000), count.clone()),
        (default(&around(60, "$f"), &around(50, "{}")), depth(111)),
        (default(&uses(1_000), &list), count),
        (default(&uses(500), &string), text),
    ];
    for (body, sentence) in cases {
        let asked = Instant::now();
        let reply = serving.call().body(body.to_string()).send();
        let took = asked.elapsed();
        assert_eq!((reply.status, reply.refusal()), (200, sentence.as_str()));
        assert!(took < Duration::from_secs(2), "{sentence}: {took:?}");
        assert!(serving.child.try_wait().unwrap().is_none());
    }

    // What T3 does send still arrives: a long description, and values as deep as the bound.
    let description = json!({ "id": "MYAPP-12", "input": { "description": "x".repeat(60_000) } });
    let reply = serving.call().graphql("T3IssueUpdate", description).send();
    let read_only =
        "Through T3, a gonk ledger takes comments and supported state changes only. Make this change \
                     on gonk's own page.";
    assert_eq!(reply.refusal(), read_only);
    let deepest = issues(
        &around(MAX_VALUE_DEPTH / 2, "$f"),
        "",
        nested(MAX_VALUE_DEPTH / 2 - 1),
    );
    let reply = serving.call().body(deepest.to_string()).send();
    let no_ledger = "An issue list is of one ledger, named by `team.key.eq`.";
    assert_eq!(reply.refusal(), no_ledger);
}

/// Issues hold comments and comments hold their issue, so an answer can nest as deep as a query may.
/// Each level is a call inside a call on a worker's stack.
#[test]
fn an_answer_that_nests_as_deep_as_a_query_may_is_sent() {
    let home = tempfile::tempdir().unwrap();
    let mut serving = Serving::over(home.path(), GonkDoor::open(items(0)));
    let mut query = "id".to_string();
    for level in 0..4 {
        let field = if level == 3 {
            "issue(id:\"MYAPP-1\")"
        } else {
            "issue"
        };
        let more = format!("comments(first:1,orderBy:createdAt){{nodes{{{query}}}}}");
        query = format!("{field}{{{more}}}");
    }
    let nested = format!("query T3Issue{{{query}}}");
    let reply = serving.call().query(&nested).send();
    let nodes = "/comments/nodes/0";
    let deepest = format!("/data{}/id", format!("/issue{nodes}").repeat(4));
    let id = "urn:iki:ledger:my-app:item:01test1#urn:iki:ledger:my-app:comment:01test";
    assert_eq!(reply.body.pointer(&deepest).unwrap(), id, "{}", reply.body);
    let deep = nested.replace(
        "nodes{id}",
        "nodes{issue{team{states(first:1){nodes{id}}}}}",
    );
    let reply = serving.call().query(&deep).send();
    let says = "The query nests 17 levels deep, and this adapter answers at most 15.";
    assert_eq!(reply.refusal(), says);
    let deep = nested.replace("nodes{id}", "nodes{issue{state{id}}}");
    let reply = serving.call().query(&deep).send();
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    assert!(serving.child.try_wait().unwrap().is_none());
}

/// A gonk with the ledger `my-app`, whose list has one item, and says that it has as many more as
/// `unreadable` that it cannot read.
fn items(unreadable: usize) -> Answer {
    let time = "2026-01-01T00:00:00.000Z";
    let item = json!({
        "number": 1, "iri": "urn:iki:ledger:my-app:item:01test1", "title": "An item", "body": "",
        "status": "open", "closed_reason": null, "digest": format!("sha256:{}", "a".repeat(64)), "labels": [], "author": null, "claim": null,
        "created": time, "modified": time, "comments": [{
            "id": "urn:iki:ledger:my-app:comment:01test", "author": null, "time": time, "text": "",
        }],
    });
    let bad = |n: usize| json!({ "iri": format!("urn:iki:ledger:my-app:item:bad\u{1b}{n}") });
    let list = json!({
        "schema": 1, "ledger": "my-app", "total": 1 + unreadable, "offset": 0, "items": [item],
        "unreadable": (0..unreadable).map(bad).collect::<Vec<_>>(),
    });
    let ledgers = json!({ "schema": 1, "ledgers": [{ "name": "my-app" }] });
    let one = json!({ "schema": 1, "ledger": "my-app", "item": item });
    Answer::Each(vec![
        ("urn:iki:ledger:ledgers", ledgers.to_string()),
        ("urn:iki:ledger:my-app:items", list.to_string()),
        ("urn:iki:ledger:my-app:item:1", one.to_string()),
        ("urn:iki:ledger:my-app:item:01test1", one.to_string()),
    ])
}

/// The connection to gonk is cut after the comment was sent: one write, and T3 is told that it
/// may have been written. The text is not in the log.
#[test]
fn a_comment_cut_off_after_it_was_sent_may_have_been_written() {
    let home = tempfile::tempdir().unwrap();
    let mut serving = Serving::over(home.path(), GonkDoor::open(items(0)));
    let address = serving.gonk.address;
    *serving.gonk.write.lock().unwrap() = Write::Silence(Duration::from_secs(20));
    let text = "A secret plan \u{1f600}";
    let input =
        json!({ "input": { "issueId": "urn:iki:ledger:my-app:item:01test1", "body": text } });
    let call = serving.call().graphql("T3CommentCreate", input);
    let sending = std::thread::spawn(move || call.send());
    while serving.gonk.written().is_empty() {
        std::thread::sleep(Duration::from_millis(5));
    }
    serving.gonk.stop();
    let reply = sending.join().unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.refusal(),
        format!(
            "The connection to gonk at {address} was lost after the comment was sent, so it may \
             have been written. Load the issue again to see whether it was, before you write it a \
             second time."
        )
    );
    assert_eq!(serving.gonk.written().len(), 1);
    let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        said.starts_with(
            "T3's `T3CommentCreate` could not comment in the ledger `my-app`, because gonk said: "
        ),
        "{said}"
    );
    assert!(!said.contains("secret"), "{said}");
    // It is not sent again, by this program, when gonk is back.
    serving.gonk.start();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(serving.gonk.written().len(), 1);
}

#[test]
fn items_gonk_cannot_read_hide_no_other_and_are_logged_once() {
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::over(home.path(), GonkDoor::open(items(7)));
    let list = || {
        let filter = json!({ "team": { "key": { "eq": "MYAPP" } } });
        let list = json!({ "first": 50, "orderBy": "updatedAt", "filter": filter });
        let reply = serving.call().graphql("T3Issues", list).send();
        let nodes = &reply.body["data"]["issues"]["nodes"];
        assert_eq!(nodes[0]["identifier"], "MYAPP-1", "{}", reply.body);
    };
    let bad = |n: usize| format!("urn:iki:ledger:my-app:item:bad\\u{{1b}}{n}");
    let first: Vec<_> = (0..5).map(bad).collect();
    list();
    list();
    serving.gonk.says(items(1));
    list();
    // Mended, and then broken again in the same way.
    serving.gonk.says(items(0));
    list();
    serving.gonk.says(items(1));
    list();
    let one = format!(
        "gonk cannot read an item of `my-app`, so T3 is not shown it: {}.",
        bad(0)
    );
    let expected = [
        format!(
            "gonk cannot read some items of `my-app`, so T3 is not shown them: {} and 2 more.",
            first.join(", ")
        ),
        one.clone(),
        one,
    ];
    for line in expected {
        let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(said, line);
    }
    let more = serving.later.recv_timeout(Duration::from_millis(200));
    assert!(more.is_err(), "{more:?}");
}

#[test]
fn labels_t3_may_not_see_are_logged_once() {
    let home = tempfile::tempdir().unwrap();
    let time = "2026-01-01T00:00:00.000Z";
    let item = |number: usize| {
        let labels = if number == 1 { 251 } else { 0 };
        json!({
            "number": number, "iri": format!("urn:iki:ledger:my-app:item:01test{number}"),
            "title": "An item", "body": "", "status": "open", "closed_reason": null,
            "labels": (0..labels).map(|n| format!("l{n}")).collect::<Vec<_>>(), "author": null,
            "claim": null, "created": time, "modified": time, "comments": [],
        })
    };
    let list = json!({
        "schema": 1, "ledger": "my-app", "total": 501, "offset": 0, "unreadable": [],
        "items": (1..=500).map(item).collect::<Vec<_>>(),
    });
    let ledgers = json!({ "schema": 1, "ledgers": [{ "name": "my-app" }] });
    let one = json!({ "schema": 1, "ledger": "my-app", "item": item(1) });
    let answers = Answer::Each(vec![
        ("urn:iki:ledger:ledgers", ledgers.to_string()),
        ("urn:iki:ledger:my-app:items", list.to_string()),
        ("urn:iki:ledger:my-app:item:1", one.to_string()),
    ]);
    let serving = Serving::over(home.path(), GonkDoor::open(answers));
    for _ in 0..2 {
        let team = json!({ "key": "MYAPP" });
        let reply = serving.call().graphql("T3Team", team).send();
        let labels = &reply.body["data"]["teams"]["nodes"][0]["labels"];
        assert_eq!(labels["pageInfo"]["hasNextPage"], true, "{}", reply.body);
    }
    let said = |line: &str| {
        let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(said, line);
    };
    said(
        "T3 is offered the labels of the 500 items of `my-app` that changed last, because the \
         ledger has more items than that.",
    );
    // T3 asks for the labels twice in this query, once with no limit.
    for _ in 0..2 {
        let issue = json!({ "id": "MYAPP-1", "comments": 50 });
        let reply = serving.call().graphql("T3Issue", issue).send();
        let labels = &reply.body["data"]["issue"]["allLabels"]["nodes"];
        assert_eq!(labels.as_array().unwrap().len(), 250, "{}", reply.body);
    }
    said("T3 reads at most 250 labels of MYAPP-1, which has 251.");
    let more = serving.later.recv_timeout(Duration::from_millis(200));
    assert!(more.is_err(), "{more:?}");
}

#[test]
fn ledgers_t3_does_not_read_are_logged_once() {
    let home = tempfile::tempdir().unwrap();
    let names: Vec<_> = (0..252).map(|n| format!("l{n:03}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let serving = Serving::over(home.path(), GonkDoor::open(Answer::ledgers(&names)));
    for _ in 0..2 {
        let reply = serving.call().graphql("T3Viewer", json!({})).send();
        let teams = &reply.body["data"]["teams"]["nodes"];
        assert_eq!(teams.as_array().unwrap().len(), 250, "{}", reply.body);
        // A question about one ledger is not about the others.
        let one = "query T3Team{teams(first:250,filter:{key:{eq:\"L000\"}}){nodes{key}}}";
        let reply = serving.call().query(one).send();
        assert_eq!(reply.body["data"]["teams"]["nodes"][0]["key"], "L000");
    }
    let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
    let line = "T3 reads at most 250 ledgers, so these are not shown: l250, l251.";
    assert_eq!(said, line);
    // The question about one ledger is not in T3's own form, and that is said once too.
    let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        said.starts_with("T3 sent its operation `T3Team` in a form "),
        "{said}"
    );
    let more = serving.later.recv_timeout(Duration::from_millis(200));
    assert!(more.is_err(), "{more:?}");
}

/// A machine with no open files left cannot read the key file or accept a connection. Neither says
/// anything about the key.
#[cfg(unix)]
#[test]
fn running_out_of_open_files_is_said_once_and_never_blamed_on_the_key() {
    let home = tempfile::tempdir().unwrap();
    let gonk = GonkDoor::open(Answer::ledgers(&["my-app"]));
    configure(home.path(), &gonk);
    let key = key_new(home.path());
    let log = home.path().join("log");
    // Fewer open files than the connections it would serve.
    let child = Command::new("sh")
        .args([
            "-c",
            "ulimit -n 40 && exec \"$0\" --config-home \"$1\" serve",
        ])
        .arg(env!("CARGO_BIN_EXE_ikigai-t3-adapter"))
        .arg(home.path())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let mut serving = Serving {
        gonk,
        child,
        port: 0,
        banner: Vec::new(),
        later: mpsc::channel().1,
        key,
    };
    let said = || std::fs::read_to_string(&log).unwrap();
    let started = Instant::now();
    while !said().contains(LAST) {
        assert!(started.elapsed() < Duration::from_secs(8), "{}", said());
        std::thread::sleep(Duration::from_millis(20));
    }
    serving.banner = said().lines().map(str::to_string).collect();
    serving.port = listening(&serving.banner);

    let good = serving.call().with_length();
    let mut inside = connect(serving.port);
    assert_eq!(good.send_on(&mut inside).status, 200);
    let silent: Vec<_> = (0..60).map(|_| connect(serving.port)).collect();
    while !said().contains("could not be accepted") {
        assert!(started.elapsed() < Duration::from_secs(8), "{}", said());
        std::thread::sleep(Duration::from_millis(20));
    }
    let reply = good.send_on(&mut inside);
    assert_eq!(reply.status, 503);
    let sentence = reply.refusal();
    assert!(
        sentence.contains(" could not be read just now: "),
        "{sentence}"
    );
    assert!(
        sentence.ends_with(". Your key may still be good, so try again."),
        "{sentence}"
    );
    // It is tried again five times a second.
    std::thread::sleep(Duration::from_secs(1));
    let lines = said();
    let failed: Vec<_> = lines.lines().skip(serving.banner.len()).collect();
    assert_eq!(failed.len(), 1, "{lines}");
    assert!(failed[0].starts_with("A connection could not be accepted: "));
    assert!(failed[0].ends_with(". This is said once, until a minute passes without it."));
    drop(silent);
}

type Refused = (&'static str, fn() -> ikigai_core::Error, String, String);

/// A read gonk refuses reaches T3 as one sentence a person can act on, chosen by the kind of the
/// refusal and never by its words. gonk's own words are in the log, with the operation and the
/// ledger, and the read is not made again.
#[test]
fn a_read_gonk_refuses_is_said_in_words_a_person_can_act_on() {
    use ikigai_core::Error;
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::over(home.path(), GonkDoor::open(items(0)));
    let address = serving.gonk.address;
    let Answer::Each(answers) = items(0) else {
        unreachable!()
    };
    let over_budget = || Error::OverBudget {
        detail: "Narrow the query \u{2014} fewer joins, a bound subject, a LIMIT \u{2014} or ask \
                 the host for a larger budget. This SPARQL query ran past its time budget of \
                 5000 ms and was stopped\u{1b}[2J"
            .into(),
    };
    let denied = || Error::Denied("no grant reads `my-app`".into());
    let unavailable = || Error::Unavailable("the store is closed".into());
    let gave_up = || Error::GaveUp {
        attempts: 3,
        elapsed: Duration::from_secs(2),
        detail: "unavailable: the store is closed".into(),
    };
    let later = || Error::RetryAfter {
        delay: Some(Duration::from_millis(2500)),
        detail: "rate-limited".into(),
    };
    let other = || Error::Endpoint("the index is being rebuilt".into());
    let list = "urn:iki:ledger:my-app:items";
    let ledgers = "urn:iki:ledger:ledgers";
    let grants = "On gonk's machine, `ikigai-gonk client list` names the grant of this \
                  certificate, and `gonk/grants.json` in gonk's config home has the ledgers of \
                  each grant.";
    let restarted = "Check that it is running there, and that it was restarted after \
                     `ikigai-gonk client add`.";
    // The read refused, how, the sentence T3 is given and the line in the log.
    let cases: [Refused; 7] = [
        (
            list,
            over_budget,
            "gonk took too long to list these items. It may be busy: try again in a moment, or \
             choose a narrower filter."
                .to_string(),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: over budget: \
             Narrow the query \u{2014} fewer joins, a bound subject, a LIMIT \u{2014} or ask the \
             host for a larger budget. This SPARQL query ran past its time budget of 5000 ms and \
             was stopped\\u{1b}[2J"
                .to_string(),
        ),
        (
            ledgers,
            over_budget,
            "gonk took too long to list its ledgers. It may be busy: try again in a moment."
                .to_string(),
            "T3's `T3Issues` could not read the list of ledgers, because gonk said: over budget: \
             Narrow the query \u{2014} fewer joins, a bound subject, a LIMIT \u{2014} or ask the \
             host for a larger budget. This SPARQL query ran past its time budget of 5000 ms and \
             was stopped\\u{1b}[2J"
                .to_string(),
        ),
        (
            list,
            denied,
            format!("gonk at {address} does not let this adapter list these items. {grants}"),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: denied: no \
             grant reads `my-app`"
                .to_string(),
        ),
        (
            list,
            unavailable,
            format!("gonk could not be reached at {address}: unavailable: the store is closed. {restarted}"),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: \
             unavailable: the store is closed"
                .to_string(),
        ),
        (
            list,
            gave_up,
            format!(
                "gonk could not be reached at {address}: gave up after 3 attempts over 2000 ms: \
                 unavailable: the store is closed. {restarted}"
            ),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: gave up \
             after 3 attempts over 2000 ms: unavailable: the store is closed"
                .to_string(),
        ),
        (
            list,
            later,
            "gonk is too busy to list these items now. Try again in 3 seconds.".to_string(),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: retry after \
             2500 ms: rate-limited"
                .to_string(),
        ),
        (
            list,
            other,
            format!(
                "gonk at {address} could not list these items. The log where \
                 `ikigai-t3-adapter serve` runs has gonk's reason."
            ),
            "T3's `T3Issues` could not read the ledger `my-app`, because gonk said: endpoint \
             error: the index is being rebuilt"
                .to_string(),
        ),
    ];
    let filter = json!({ "team": { "key": { "eq": "MYAPP" } }, "state": { "type": { "in": ["completed", "canceled", "duplicate"] } } });
    let ask = json!({ "first": 50, "orderBy": "updatedAt", "filter": filter });
    for (refused, error, sentence, line) in cases {
        serving
            .gonk
            .says(Answer::Refuses(refused, error, answers.clone()));
        let asked = serving.gonk.asked();
        let reply = serving.call().graphql("T3Issues", ask.clone()).send();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.refusal(), sentence, "{}", reply.body);
        let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(said, line);
        // Not read again: a query that ran out of time would cost gonk the same.
        let reads = if refused == ledgers { 1 } else { 2 };
        assert_eq!(serving.gonk.asked() - asked, reads);
    }
    // A request may name its one operation only in the document, and the log still names it.
    serving
        .gonk
        .says(Answer::Refuses(list, denied, answers.clone()));
    let query = common::operations::Operations::pinned().document("T3Issues");
    let unnamed = json!({ "query": query, "variables": ask }).to_string();
    let reply = serving.call().body(unnamed).send();
    assert!(
        reply.refusal().contains(" does not let this adapter "),
        "{}",
        reply.body
    );
    let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        said.starts_with("T3's `T3Issues` could not read the ledger `my-app`, "),
        "{said}"
    );
    let more = serving.later.recv_timeout(Duration::from_millis(200));
    assert!(more.is_err(), "{more:?}");
}

/// T3 sending one of its operations in a new form is said once for each form, and the form is
/// answered while it validates. The form is told by its parsed document, so T3's own form with other
/// spacing is not a change.
#[test]
fn a_changed_operation_is_answered_and_said_once_for_each_form() {
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::start(home.path());
    let pinned = common::operations::Operations::pinned().document("T3Viewer");
    let said = |form: &str| {
        let reply = serving.call().query(form).send();
        assert_eq!(reply.status, 200, "{form}");
        assert!(reply.body.get("errors").is_none(), "{}", reply.body);
        assert_eq!(reply.body["data"]["viewer"]["id"], "author:t3-adapter");
        let more = serving.later.recv_timeout(Duration::from_millis(500));
        more.ok()
    };
    let sentence = "T3 sent its operation `T3Viewer` in a form T3 Code v0.1.17 and v0.1.18 do not \
                    send. It is answered if it is valid, and refused with the reason if not. If \
                    T3 was updated, update this adapter too. Each new form is said once.";
    // T3's own form, and the same with other spacing and a comment, say nothing.
    assert_eq!(said(&pinned), None);
    let respaced = format!("# T3\n{}", pinned.replace("\n", "\n\n  "));
    assert_eq!(said(&respaced), None);
    // A new form, then the same again, then another.
    let renamed = pinned.replacen("  organization {", "  org: organization {", 1);
    assert_ne!(renamed, pinned);
    assert_eq!(said(&renamed).as_deref(), Some(sentence));
    assert_eq!(said(&renamed), None);
    let twice = pinned.replacen("urlKey", "urlKey\n    urlKey", 1);
    assert_eq!(said(&twice).as_deref(), Some(sentence));
    assert_eq!(said(&twice), None);
}

#[test]
fn a_state_refusal_is_logged_without_control_characters() {
    use ikigai_core::Error;
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::over(home.path(), GonkDoor::open(items(0)));
    *serving.gonk.write.lock().unwrap() =
        Write::Refuses(|| Error::Denied("refused\u{1b}[2J".into()));
    let reply = serving
        .call()
        .graphql(
            "T3IssueUpdate",
            json!({"id":"MYAPP-1", "input":{"stateId":"gonk-done"}}),
        )
        .send();
    assert_eq!(reply.refusal(), "This program does not have the right to close or reopen items in `my-app`, so nothing was written; see Allow closing and reopening in the README.");
    let said = serving.later.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(said.starts_with("T3's `T3IssueUpdate` could not change the state in the ledger `my-app`, because gonk said: "), "{said}");
    assert!(said.contains("\\u{1b}"), "{said}");
    assert!(!said.contains('\u{1b}'));
    assert_eq!(serving.gonk.written().len(), 1);
}
