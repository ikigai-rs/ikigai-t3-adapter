//! The adapter against the real gonk: the released `ikigai-gonk`, in a scratch home, on free ports.
//!
//! It is ignored by default, because it needs that program. Run it by name:
//!
//! ```sh
//! cargo test --test real_gonk -- --ignored
//! ```
//!
//! It uses the `ikigai-gonk` on the `PATH`, or the one `REAL_GONK` names, and fails when there is
//! none. It opens no port a running gonk uses, and reads nothing of yours.

mod common;

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use common::program::{run, text, Serving};
use ikigai_core::{ArgRef, Capability, Error, Iri, Representation, Request, Verb};
use ikigai_quic::{Identity, QuicResolver};
use serde_json::{json, Value};

const PATIENCE: Duration = Duration::from_secs(60);

/// A gonk of this test's own.
struct Gonk {
    /// Under `/tmp`, because the socket's path may be 104 bytes long at most.
    home: tempfile::TempDir,
    address: SocketAddr,
    running: Option<Child>,
}

impl Gonk {
    fn command(&self) -> Command {
        let home = self.home.path();
        let mut command =
            Command::new(std::env::var_os("REAL_GONK").unwrap_or("ikigai-gonk".into()));
        command
            .current_dir(home)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("c"))
            .stdin(Stdio::null());
        command
    }

    fn homes(&self) -> [PathBuf; 4] {
        let home = self.home.path();
        [
            "--config-home".into(),
            home.join("c/ikigai"),
            "--data-home".into(),
            home.join("d"),
        ]
    }

    /// Enrolls a client, or replaces its grant, and gives back the folder `client add` made for it.
    fn add(&self, name: &str, grants: &[&str]) -> PathBuf {
        let mut command = self.command();
        command.args(["client", "add", name]);
        for grant in grants {
            command.args(["--ledger", grant]);
        }
        let added = command
            .arg("--force")
            .args(self.homes())
            .output()
            .unwrap_or_else(|e| {
                panic!("this test needs ikigai-gonk on the PATH or in REAL_GONK: {e}")
            });
        assert!(added.status.success(), "{}", text(&added.stderr));
        let folder = self.home.path().join("c/ikigai/gonk/quic/clients");
        folder.join(name)
    }

    /// Starts it, the second time at the port it had the first.
    fn start(&mut self) {
        let socket = self.home.path().join("g.sock");
        let mut child = self
            .command()
            .args(["--port", "0", "--no-backup"])
            .args(self.homes())
            .arg("--socket")
            .arg(socket)
            .args(["--quic-bind", &self.address.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tell, told) = mpsc::channel();
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        // Read to the end, or gonk would have nowhere to write its log.
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = tell.send(line);
            }
        });
        self.running = Some(child);
        let mut said = String::new();
        loop {
            let line = told
                .recv_timeout(PATIENCE)
                .unwrap_or_else(|_| panic!("gonk did not start:\n{said}"));
            said.push_str(&line);
            said.push('\n');
            let line = line.trim_start();
            if let Some((_, rest)) = line.split_once("udp ").filter(|_| line.starts_with("quic")) {
                let address = rest.split_whitespace().next().unwrap();
                self.address = address.parse().unwrap();
            }
            if line.starts_with("mount") {
                break;
            }
        }
        assert_ne!(self.address.port(), 0, "{said}");
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Gonk {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A client of gonk's that is not the adapter's code, for what the adapter cannot do itself.
struct Client(QuicResolver);

impl Client {
    fn with(folder: &Path, address: SocketAddr) -> Client {
        let read = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap();
        let identity = Identity {
            cert_pem: read("client.crt"),
            key_pem: read("client.key"),
        };
        let server = read("server.crt");
        Client(ikigai_quic::connect_with(address, &identity, &server, PATIENCE).unwrap())
    }

    fn issue(&self, verb: Verb, iri: &str, args: &[(&str, &str)]) -> Result<Representation, Error> {
        let mut request = Request::new(verb, Iri::parse(iri).unwrap());
        for (name, value) in args {
            request = request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec()));
        }
        let answer = self
            .0
            .issue_as_within(request, &Capability::root(), PATIENCE);
        answer.map(|(answer, _)| answer)
    }

    fn file(&self, ledger: &str, title: &str) -> Result<Representation, Error> {
        let append = format!("urn:iki:ledger:{ledger}:append");
        self.issue(Verb::Sink, &append, &[("content", title)])
    }

    fn items(&self, ledger: &str) -> String {
        let items = format!("urn:iki:ledger:{ledger}:items");
        let json = [("as", "application/json")];
        text(&self.issue(Verb::Source, &items, &json).unwrap().bytes)
    }
}

fn teams(adapter: &Serving<Gonk>) -> Value {
    let reply = adapter.call().send();
    assert_eq!(reply.status, 200);
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    reply.body["data"]["teams"]["nodes"].clone()
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn the_adapter_reads_what_it_is_granted_and_can_write_nothing() {
    let mut gonk = Gonk {
        home: tempfile::Builder::new().tempdir_in("/tmp").unwrap(),
        address: "127.0.0.1:0".parse().unwrap(),
        running: None,
    };
    let writer = gonk.add("writer", &["my-app=write", "secret=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    writer.file("my-app", "The first item").unwrap();
    writer.file("secret", "Not for T3").unwrap();

    // The folder is used where `client add` left it.
    let home = tempfile::tempdir().unwrap();
    let settings = format!(
        "t3-adapter.port = 0\nt3-adapter.gonk = \"{}\"\nt3-adapter.cert-dir = \"{}\"\n",
        gonk.address,
        folder.display()
    );
    std::fs::write(home.path().join("config.toml"), settings).unwrap();
    let check = run(home.path(), &["check"]);
    let said = text(&check.stderr);
    assert!(check.status.success(), "{said}");
    assert!(said.contains("T3 shows the ledger `my-app` as MYAPP.\n"));
    assert!(!said.contains("secret"), "{said}");

    // The granted ledger is a team, and the other is not.
    let mut adapter = Serving::configured(home.path(), gonk);
    let my_app = json!([{ "id": "my-app", "key": "MYAPP", "name": "my-app" }]);
    assert_eq!(teams(&adapter), my_app);

    // A ledger added to the grant is there at the next query, and one taken away is gone.
    let grant = |ledgers: &[&str]| adapter.gonk.add("t3-adapter", ledgers);
    grant(&["my-app=read", "secret=read"]);
    let secret = json!({ "id": "secret", "key": "SECRET", "name": "secret" });
    assert_eq!(teams(&adapter), json!([my_app[0], secret]));
    grant(&["my-app=read"]);
    assert_eq!(teams(&adapter), my_app);

    // The adapter's own certificate is refused a write, by gonk, where the writer's is not.
    let as_adapter = Client::with(&folder, adapter.gonk.address);
    let before = as_adapter.items("my-app");
    assert!(before.contains("The first item"), "{before}");
    for ledger in ["my-app", "secret", "new"] {
        let refused = as_adapter.file(ledger, "Written by the adapter");
        assert!(matches!(refused, Err(Error::Denied(_))), "{refused:?}");
    }
    assert_eq!(as_adapter.items("my-app"), before);
    writer.file("my-app", "The second item").unwrap();
    assert!(as_adapter.items("my-app").contains("The second item"));

    // Stopped, T3 is told so. Started again, the next query is answered by the same adapter.
    adapter.gonk.stop();
    let reply = adapter.call().send();
    assert_eq!(reply.status, 200);
    assert!(reply.refusal().starts_with("gonk "), "{}", reply.refusal());
    adapter.gonk.start();
    assert_eq!(teams(&adapter), my_app);
    // And once more, with no query in between to notice.
    adapter.gonk.stop();
    adapter.gonk.start();
    assert_eq!(teams(&adapter), my_app);
}
