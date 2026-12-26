//! A running adapter, and an HTTP client that sends exactly the bytes a test names.
#![allow(dead_code)] // Each test file uses the part it needs.

pub mod generated;
pub mod gonk_door;
pub mod operations;
pub mod program;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use ikigai_t3_adapter::door::Door;
use ikigai_t3_adapter::gonk::{Gonk, GonkError, Team};
use ikigai_t3_adapter::key::KeyFile;
use ikigai_t3_adapter::quic::READ_LIMIT;
use ikigai_t3_adapter::{schema, SUPPORTED_T3};
use jiff::Timestamp;

/// A file copied from the supported T3 release.
pub fn pinned(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/t3")
        .join(SUPPORTED_T3)
        .join(file)
}

/// A gonk that answers from memory and counts how often it was asked.
pub struct FakeGonk {
    pub teams: Result<Vec<Team>, GonkError>,
    pub asked: AtomicUsize,
    /// How long each read blocks.
    pub takes: Duration,
    /// How long the schema waits for a read.
    pub patience: Duration,
    /// Reads going on now, and the most there were at once.
    pub reading: AtomicUsize,
    pub most: AtomicUsize,
}

impl FakeGonk {
    pub fn with(teams: &[(&str, &str)]) -> FakeGonk {
        FakeGonk {
            teams: Ok(teams
                .iter()
                .map(|(ledger, code)| Team {
                    ledger: ledger.to_string(),
                    code: code.to_string(),
                })
                .collect()),
            asked: AtomicUsize::new(0),
            takes: Duration::ZERO,
            patience: schema::PATIENCE,
            reading: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
        }
    }
}

impl Gonk for FakeGonk {
    fn teams(&self) -> Result<Vec<Team>, GonkError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let reading = self.reading.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(reading, Ordering::SeqCst);
        std::thread::sleep(self.takes);
        self.reading.fetch_sub(1, Ordering::SeqCst);
        self.teams.clone()
    }
}

/// The adapter's own door on a free port, over a fake gonk.
pub struct Adapter {
    pub port: u16,
    pub key: String,
    pub keys: KeyFile,
    pub gonk: Arc<FakeGonk>,
    _home: tempfile::TempDir,
}

impl Adapter {
    pub fn start(gonk: FakeGonk) -> Adapter {
        Adapter::start_with_key_made_at(gonk, Timestamp::now())
    }

    pub fn start_with_key_made_at(gonk: FakeGonk, made: Timestamp) -> Adapter {
        let home = tempfile::tempdir().unwrap();
        let keys = KeyFile::in_home(home.path());
        let key = keys.replace(made).unwrap().key;
        let gonk = Arc::new(gonk);
        let schema = schema::schema_with_patience(gonk.clone(), "robin".to_string(), gonk.patience);
        let (tell, told) = mpsc::channel();
        let served_keys = keys.clone();
        // The thread ends with the test process.
        std::thread::spawn(move || {
            // One async worker, so that anything that blocks it stops every other answer.
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let door = Door::open(0).await.unwrap();
                tell.send(port_of(&door.url())).unwrap();
                door.serve(schema, served_keys).await;
            });
        });
        Adapter {
            port: told.recv().unwrap(),
            key,
            keys,
            gonk,
            _home: home,
        }
    }

    /// A call this adapter accepts, for a test to change one thing about.
    pub fn call(&self) -> Call {
        Call::as_node_sends_it(self.port, &self.key)
    }
}

pub fn port_of(url: &str) -> u16 {
    let rest = url.strip_prefix("http://127.0.0.1:").unwrap();
    rest.strip_suffix("/graphql").unwrap().parse().unwrap()
}

/// A connection that has said nothing yet.
pub fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    // Longer than a read of gonk may take.
    let patience = Some(READ_LIMIT * 2);
    stream.set_read_timeout(patience).unwrap();
    stream
}

/// One HTTP request, header by header.
#[derive(Clone)]
pub struct Call {
    port: u16,
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Call {
    /// The headers Node 26's built-in `fetch` sends by itself for a POST like T3's. T3 also sets
    /// its own `accept`, which the door does not read.
    pub fn as_node_sends_it(port: u16, key: &str) -> Call {
        let headers = [
            ("host", format!("127.0.0.1:{port}")),
            ("connection", "keep-alive".to_string()),
            ("authorization", key.to_string()),
            ("content-type", "application/json".to_string()),
            ("accept", "*/*".to_string()),
            ("accept-language", "*".to_string()),
            ("sec-fetch-mode", "cors".to_string()),
            ("user-agent", "node".to_string()),
            ("accept-encoding", "gzip, deflate".to_string()),
        ];
        Call {
            port,
            line: "POST /graphql HTTP/1.1".to_string(),
            headers: headers.map(|(n, v)| (n.to_string(), v)).to_vec(),
            body: Vec::new(),
        }
        .graphql("T3Viewer", serde_json::json!({}))
    }

    pub fn line(mut self, line: &str) -> Call {
        self.line = line.to_string();
        self
    }

    /// Adds a header, keeping any of the same name.
    pub fn and(mut self, name: &str, value: &str) -> Call {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn without(mut self, name: &str) -> Call {
        self.headers.retain(|(n, _)| n != name);
        self
    }

    pub fn with(self, name: &str, value: &str) -> Call {
        self.without(name).and(name, value)
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Call {
        self.body = body.into();
        self
    }

    /// One of T3's own operations, by name.
    pub fn graphql(self, operation: &str, variables: serde_json::Value) -> Call {
        let query = operations::Operations::pinned().document(operation);
        self.body(
            serde_json::json!({
                "query": query, "operationName": operation, "variables": variables,
            })
            .to_string(),
        )
    }

    pub fn query(self, query: &str) -> Call {
        self.body(serde_json::json!({ "query": query }).to_string())
    }

    pub fn send(self) -> Reply {
        self.with_length().send_without_length()
    }

    pub fn with_length(self) -> Call {
        let length = self.body.len().to_string();
        self.with("content-length", &length)
    }

    /// Sends the headers and the body as they stand, for a body with its own framing.
    pub fn send_without_length(self) -> Reply {
        self.send_on(&mut connect(self.port))
    }

    /// Sends on a connection that is already open, and leaves it open.
    pub fn send_on(&self, stream: &mut TcpStream) -> Reply {
        let mut request = format!("{}\r\n", self.line);
        for (name, value) in &self.headers {
            request += &format!("{name}: {value}\r\n");
        }
        request += "\r\n";
        stream.write_all(request.as_bytes()).unwrap();
        // The door may answer, and hang up, before it reads a body it does not want.
        let _ = stream.write_all(&self.body);
        Reply::read(stream)
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: serde_json::Value,
}

impl Reply {
    fn read(stream: &mut TcpStream) -> Reply {
        let mut bytes = Vec::new();
        let end = loop {
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            let mut byte = [0u8; 1];
            match stream.read(&mut byte) {
                Ok(1) => bytes.push(byte[0]),
                other => panic!("no answer from the adapter: {other:?}"),
            }
        };
        let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1).unwrap();
        let headers: Vec<(String, String)> = lines
            .map(|line| line.split_once(": ").unwrap())
            .map(|(n, v)| (n.to_ascii_lowercase(), v.to_string()))
            .collect();
        let length = headers.iter().find(|(n, _)| n == "content-length").unwrap();
        let mut body = vec![0u8; length.1.parse().unwrap()];
        stream.read_exact(&mut body).unwrap();
        Reply {
            status: status.parse().unwrap(),
            body: serde_json::from_slice(&body).unwrap(),
            headers,
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The sentence T3 would show, when the answer is one error and no data.
    pub fn refusal(&self) -> &str {
        let errors = self.body["errors"].as_array().expect("errors");
        assert_eq!(errors.len(), 1, "{}", self.body);
        assert!(self.body["data"].is_null(), "{}", self.body);
        errors[0]["message"].as_str().unwrap()
    }
}
