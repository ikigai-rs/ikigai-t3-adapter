//! The program itself, run as a person runs it, in a child process.

mod common;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use common::{port_of, Call, Reply};
use ikigai_t3_adapter::document::MAX_BRACKETS;
use serde_json::json;

fn program(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ikigai-t3-adapter"));
    command.arg("--config-home").arg(home);
    command
}

fn run(home: &Path, words: &[&str]) -> Output {
    program(home).args(words).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// `key new`, giving back the key it printed.
fn key_new(home: &Path) -> String {
    let made = run(home, &["key", "new"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    text(&made.stdout).trim_end().to_string()
}

/// A running `serve`, stopped when the test ends.
struct Serving {
    child: Child,
    port: u16,
    banner: Vec<String>,
    key: String,
}

impl Serving {
    fn start(home: &Path) -> Serving {
        std::fs::write(home.join("config.toml"), "t3-adapter.port = 0\n").unwrap();
        let key = key_new(home);
        let mut child = program(home)
            .arg("serve")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let banner: Vec<String> = lines.map(Result::unwrap).take(5).collect();
        let url = banner[1].strip_prefix("Listening at ").unwrap();
        Serving {
            port: port_of(url),
            child,
            banner,
            key,
        }
    }

    fn call(&self) -> Call {
        Call::as_node_sends_it(self.port, &self.key)
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
            "`t3-adapter.bind` is not a setting of this program, which reads t3-adapter.port and \
             t3-adapter.viewer. It always listens on 127.0.0.1, and no setting changes that.",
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
        "`start` is not a command.\n\nShows gonk ledgers in T3 Code's Issues panel, read-only.\n";
    assert!(said.starts_with(start), "{said}");
}

#[test]
fn it_says_where_it_listens_which_t3_it_supports_and_what_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let serving = Serving::start(home.path());
    let url = format!("http://127.0.0.1:{}/graphql", serving.port);
    assert!(serving.banner[0].ends_with(", for T3 Code v0.1.17."));
    assert_eq!(serving.banner[1], format!("Listening at {url}"));
    assert_eq!(
        serving.banner[2],
        format!("Start T3's server with T3CODE_LINEAR_API_URL={url}")
    );
    assert!(serving.banner[3].starts_with("The key expires on "));
    let not_yet = "This version of ikigai-t3-adapter cannot connect to gonk yet.";
    assert_eq!(serving.banner[4], not_yet);
    assert!(!serving.banner.concat().contains(&serving.key));
    // T3 is told the same, and is not shown an empty list.
    assert_eq!(serving.call().send().refusal(), not_yet);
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

    // At the limit exactly, the parser runs on the deepest input it can be given.
    let fields = MAX_BRACKETS;
    let deepest = format!("{}a{}", "{a".repeat(fields - 1) + "{", "}".repeat(fields));
    assert_eq!(brackets(&deepest), MAX_BRACKETS);
    answers(call().query(&deepest).send(), "The query");
    let list = MAX_BRACKETS - 2;
    let deepest = values(list, "[", "]");
    assert_eq!(brackets(&deepest), MAX_BRACKETS);
    answers(call().query(&deepest).send(), "Unknown field");
    let deepest = values(list, "{c:", "}");
    answers(call().query(&deepest).send(), "Unknown field");

    // Variables nest too, as far as the JSON reader lets them.
    let mut filter = json!({});
    for _ in 0..60 {
        filter = json!({ "and": [filter] });
    }
    let nested = json!({ "first": 1, "filter": filter, "orderBy": "createdAt" });
    answers(
        call().graphql("T3Issues", nested).send(),
        "cannot show their items yet",
    );
    let mut filter = "{\"and\":[".repeat(5_000);
    filter = format!("{{\"query\":\"{{a}}\",\"variables\":{{\"filter\":{filter}");
    let reply = call().body(filter).send();
    assert_eq!(reply.status, 400);
    assert!(serving.child.try_wait().unwrap().is_none());
}
