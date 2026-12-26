//! The program itself, run as a person runs it, in a child process.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;

use super::gonk_door::{Answer, GonkDoor};
use super::{port_of, Call};

pub fn program(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ikigai-t3-adapter"));
    command.arg("--config-home").arg(home);
    command
}

pub fn run(home: &Path, words: &[&str]) -> Output {
    program(home).args(words).output().unwrap()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// `key new`, giving back the key it printed.
pub fn key_new(home: &Path) -> String {
    let made = run(home, &["key", "new"]);
    assert!(made.status.success(), "{}", text(&made.stderr));
    text(&made.stdout).trim_end().to_string()
}

/// Settings and certificates for a gonk at a door that takes any free port for T3.
pub fn configure(home: &Path, gonk: &GonkDoor) {
    gonk.enroll(home);
    let config = format!("t3-adapter.port = 0\n{}", gonk.settings());
    std::fs::write(home.join("config.toml"), config).unwrap();
}

/// A running `serve`, stopped when the test ends.
///
/// `gonk` is what it reads, kept here so that it lives as long.
pub struct Serving<G = GonkDoor> {
    pub gonk: G,
    pub child: Child,
    pub port: u16,
    pub banner: Vec<String>,
    /// What it says after the banner.
    pub later: mpsc::Receiver<String>,
    pub key: String,
}

/// How the last line of the banner starts.
pub const LAST: &str = "The key expires on ";

pub fn listening(banner: &[String]) -> u16 {
    let url = |line: &String| line.strip_prefix("Listening at ").map(port_of);
    banner.iter().find_map(url).unwrap()
}

impl Serving {
    pub fn start(home: &Path) -> Serving {
        Serving::over(home, GonkDoor::open(Answer::ledgers(&["my-app"])))
    }

    pub fn over(home: &Path, gonk: GonkDoor) -> Serving {
        configure(home, &gonk);
        Serving::configured(home, gonk)
    }
}

impl<G> Serving<G> {
    /// Starts it in a config home that has its settings and certificates.
    pub fn configured(home: &Path, gonk: G) -> Serving<G> {
        let key = key_new(home);
        let mut child = program(home)
            .arg("serve")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut banner: Vec<String> = Vec::new();
        while !banner.last().is_some_and(|line| line.starts_with(LAST)) {
            let line = lines.next();
            banner.push(line.unwrap_or_else(|| panic!("{banner:?}")).unwrap());
        }
        let port = listening(&banner);
        // What it says from here on is read too, or it would have nowhere to say it.
        let (tell, later) = mpsc::channel();
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|l| tell.send(l)));
        Serving {
            port,
            later,
            gonk,
            child,
            banner,
            key,
        }
    }

    pub fn call(&self) -> Call {
        Call::as_node_sends_it(self.port, &self.key)
    }
}

impl<G> Drop for Serving<G> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
