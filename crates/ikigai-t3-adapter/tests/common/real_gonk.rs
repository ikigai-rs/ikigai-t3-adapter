//! The released `ikigai-gonk`, in a scratch home, on free ports.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use ikigai_core::{ArgRef, Capability, Error, Iri, Representation, Request, Verb};
use ikigai_quic::{Identity, QuicResolver};

use super::program::text;

const PATIENCE: Duration = Duration::from_secs(60);

/// A gonk of this test's own.
pub struct Gonk {
    /// Under `/tmp`, because the socket's path may be 104 bytes long at most.
    home: tempfile::TempDir,
    pub address: SocketAddr,
    running: Option<Child>,
}

impl Gonk {
    /// Not started yet, because gonk reads its certificates when it starts.
    pub fn scratch() -> Gonk {
        Gonk {
            home: tempfile::Builder::new().tempdir_in("/tmp").unwrap(),
            address: "127.0.0.1:0".parse().unwrap(),
            running: None,
        }
    }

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
    pub fn add(&self, name: &str, grants: &[&str]) -> PathBuf {
        self.add_with(name, grants, &[])
    }

    /// [`add`](Self::add), with scopes no `--ledger` names, such as the two a comment needs.
    pub fn add_with(&self, name: &str, grants: &[&str], scopes: &[&str]) -> PathBuf {
        let mut command = self.command();
        command.args(["client", "add", name]);
        for grant in grants {
            command.args(["--ledger", grant]);
        }
        for scope in scopes {
            command.args(["--scope", scope]);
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
    pub fn start(&mut self) {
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

    pub fn stop(&mut self) {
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
pub struct Client(QuicResolver);

impl Client {
    pub fn with(folder: &Path, address: SocketAddr) -> Client {
        let read = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap();
        let identity = Identity {
            cert_pem: read("client.crt"),
            key_pem: read("client.key"),
        };
        let server = read("server.crt");
        Client(ikigai_quic::connect_with(address, &identity, &server, PATIENCE).unwrap())
    }

    pub fn issue(
        &self,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
    ) -> Result<Representation, Error> {
        let mut request = Request::new(verb, Iri::parse(iri).unwrap());
        for (name, value) in args {
            request = request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec()));
        }
        let answer = self
            .0
            .issue_as_within(request, &Capability::root(), PATIENCE);
        answer.map(|(answer, _)| answer)
    }

    pub fn file(&self, ledger: &str, title: &str) -> Result<Representation, Error> {
        let append = format!("urn:iki:ledger:{ledger}:append");
        self.issue(Verb::Sink, &append, &[("content", title)])
    }

    pub fn items(&self, ledger: &str) -> String {
        let items = format!("urn:iki:ledger:{ledger}:items");
        let json = [("as", "application/json")];
        text(&self.issue(Verb::Source, &items, &json).unwrap().bytes)
    }
}
