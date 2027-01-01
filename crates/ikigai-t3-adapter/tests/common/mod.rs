//! A running adapter, and an HTTP client that sends exactly the bytes a test names.
#![allow(dead_code)] // Each test file uses the part it needs.

pub mod generated;
pub mod gonk_door;
pub mod operations;
pub mod program;
pub mod real_gonk;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use ikigai_t3_adapter::door::Door;
use ikigai_t3_adapter::gonk::{
    Action, Comments, Gonk, GonkError, GonkState, Items, State, Team, Unwritten,
};
use ikigai_t3_adapter::items::{Ask, Claim, Comment, CommentPage, Item, Page, Sort, Status};
use ikigai_t3_adapter::key::KeyFile;
use ikigai_t3_adapter::quic::READ_LIMIT;
use ikigai_t3_adapter::reads::PATIENCE;
use ikigai_t3_adapter::schema::{self, Site};
use ikigai_t3_adapter::PINNED_T3;
use jiff::Timestamp;

/// What gonk calls the fake's own certificate.
pub const PRINCIPAL: &str =
    "urn:iki:host:gonk:client:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A file copied from the supported T3 release.
pub fn pinned(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/t3")
        .join(PINNED_T3)
        .join(file)
}

/// A gonk that answers from memory, as `tests/real_gonk.rs` shows the real one does, and counts how
/// often it was asked.
pub struct FakeGonk {
    pub teams: Result<Vec<Team>, GonkError>,
    /// The items of every ledger. A test may change them while the adapter runs.
    pub items: Mutex<Vec<Item>>,
    /// Items gonk says it cannot read.
    pub unreadable: Vec<String>,
    /// What every read but the one of the ledgers fails with.
    pub fails: Option<GonkError>,
    /// The reads of items, in order.
    pub reads: Mutex<Vec<Asked>>,
    pub asked: AtomicUsize,
    /// How long each read blocks.
    pub takes: Duration,
    /// How long the schema waits for a read.
    pub patience: Duration,
    /// Reads going on now, and the most there were at once.
    pub reading: AtomicUsize,
    pub most: AtomicUsize,
    /// Every comment written, as `(ledger, item, text)`, in order. A test that counts writes counts
    /// these: nothing else in the trait writes.
    pub writes: Mutex<Vec<(String, String, String)>>,
    /// Like a gonk with comment pages: an item comes with this many of its newest comments, and
    /// the older ones are read a page at a time. `None` gives every comment, as an older gonk.
    pub comment_pages: Option<usize>,
    /// How a comment is answered, once it is recorded. `None` is written.
    pub comment_answer: Mutex<Option<Unwritten>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    Page(Ask),
    Item(String, String),
    /// The ledger, and the comment the page ends before.
    Comments(String, String),
}

/// An open item in `my-app`, filed as many seconds into 2026 as its number, and never changed.
pub fn item(number: u64, title: &str) -> Item {
    let time = Timestamp::from_second(1_767_225_600 + number as i64).unwrap();
    Item {
        number,
        iri: format!("urn:iki:ledger:my-app:item:01test{number}"),
        title: title.to_string(),
        body: format!("The body of {title}."),
        status: Status::Open,
        deferred: false,
        closed_reason: None,
        closed_at: None,
        digest: Some("test-digest".to_string()),
        claim_digest: None,
        awaiting: None,
        labels: Vec::new(),
        author: Some("robin".to_string()),
        claim: None,
        created: time.to_string(),
        modified: time.to_string(),
        comments: Vec::new(),
        omitted: Vec::new(),
        comments_total: None,
        older: None,
    }
}

/// That many comments, a second apart.
pub fn comments(count: usize) -> Vec<Comment> {
    let comment = |n: usize| Comment {
        id: format!("urn:iki:ledger:my-app:comment:01test{n}"),
        author: Some("sam".to_string()),
        time: Timestamp::from_second(1_767_300_000 + n as i64)
            .unwrap()
            .to_string(),
        text: format!("comment {n}"),
    };
    (1..=count).map(comment).collect()
}

pub fn claimed_by(name: &str) -> Option<Claim> {
    Some(Claim {
        holder: name.to_string(),
        principal: None,
    })
}

impl FakeGonk {
    /// One ledger, `my-app` with the code `MYAPP`, that holds these items.
    pub fn holding(items: Vec<Item>) -> FakeGonk {
        let mut gonk = FakeGonk::with(&[("my-app", "MYAPP")]);
        gonk.items = Mutex::new(items);
        gonk
    }

    /// The pages it was asked for since this was last called.
    pub fn pages(&self) -> Vec<Ask> {
        let reads = std::mem::take(&mut *self.reads.lock().unwrap());
        let page = |read| match read {
            Asked::Page(ask) => Some(ask),
            Asked::Item(..) | Asked::Comments(..) => None,
        };
        reads.into_iter().filter_map(page).collect()
    }

    fn read<T>(&self, answer: impl FnOnce() -> T) -> T {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let reading = self.reading.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(reading, Ordering::SeqCst);
        std::thread::sleep(self.takes);
        self.reading.fetch_sub(1, Ordering::SeqCst);
        answer()
    }

    pub fn with(teams: &[(&str, &str)]) -> FakeGonk {
        FakeGonk {
            teams: Ok(teams
                .iter()
                .map(|(ledger, code)| Team {
                    ledger: ledger.to_string(),
                    code: code.to_string(),
                })
                .collect()),
            items: Mutex::default(),
            unreadable: Vec::new(),
            fails: None,
            reads: Mutex::default(),
            asked: AtomicUsize::new(0),
            takes: Duration::ZERO,
            patience: PATIENCE,
            reading: AtomicUsize::new(0),
            most: AtomicUsize::new(0),
            writes: Mutex::default(),
            comment_answer: Mutex::default(),
            comment_pages: None,
        }
    }
}

impl Gonk for FakeGonk {
    fn teams(&self) -> Result<Vec<Team>, GonkError> {
        self.read(|| self.teams.clone())
    }
}

impl Items for FakeGonk {
    fn labels(&self, ledger: &str, limit: usize) -> Result<Vec<String>, GonkError> {
        self.read(|| self.fails.clone().map_or(Ok(()), Err))?;
        let prefix = format!("urn:iki:ledger:{ledger}:item:");
        let items = self.items.lock().unwrap();
        let names: std::collections::BTreeSet<_> = items
            .iter()
            .filter(|item| item.iri.starts_with(&prefix))
            .flat_map(|item| &item.labels)
            .collect();
        Ok(names.into_iter().take(limit).cloned().collect())
    }

    fn page(&self, ask: &Ask) -> Result<Page, GonkError> {
        self.reads.lock().unwrap().push(Asked::Page(ask.clone()));
        self.read(|| self.fails.clone().map_or(Ok(()), Err))?;
        let holds = |item: &Item| {
            let text = ask.text.as_ref().map(|text| text.to_lowercase());
            let has = |part: &str| {
                text.as_ref()
                    .is_none_or(|text| part.to_lowercase().contains(text))
            };
            let holder = item.claim.as_ref().map(|claim| &claim.holder);
            item.iri.contains(&format!(":{}:", ask.ledger))
                && ask.status.is_none_or(|status| status == item.status)
                && ask.holder.as_ref().is_none_or(|name| Some(name) == holder)
                && ask.labels.iter().all(|label| item.labels.contains(label))
                && (has(&item.title) || has(&item.body))
        };
        let items = self.items.lock().unwrap();
        let mut found: Vec<Item> = items.iter().filter(|item| holds(item)).cloned().collect();
        found.sort_by_key(|item| {
            let time = match ask.sort {
                Sort::Created => item.created.clone(),
                Sort::Modified => item.modified.clone(),
            };
            std::cmp::Reverse((time, item.number))
        });
        let total = found.len() + self.unreadable.len();
        let page = found.into_iter().skip(ask.offset).take(ask.limit);
        let row = |item: Item| {
            Arc::new(Item {
                body: String::new(),
                comments: Vec::new(),
                omitted: ["attribution", "body", "comments"]
                    .map(String::from)
                    .to_vec(),
                ..item
            })
        };
        Ok(Page {
            items: page.map(row).collect(),
            total,
            unreadable: self.unreadable.clone(),
        })
    }

    fn item(&self, ledger: &str, id: &str) -> Result<Option<Item>, GonkError> {
        let read = Asked::Item(ledger.to_string(), id.to_string());
        self.reads.lock().unwrap().push(read);
        self.read(|| self.fails.clone().map_or(Ok(()), Err))?;
        let iri = format!("urn:iki:ledger:{ledger}:item:{id}");
        let ours = format!("urn:iki:ledger:{ledger}:");
        let items = self.items.lock().unwrap();
        let mut items = items.iter().filter(|item| item.iri.starts_with(&ours));
        let found = items.find(|item| item.iri == iri || item.number.to_string() == id);
        let Some(mut item) = found.cloned() else {
            return Ok(None);
        };
        if let Some(first) = self.comment_pages {
            let total = item.comments.len();
            let older = total.saturating_sub(first);
            item.older = item
                .comments
                .get(older)
                .filter(|_| older > 0)
                .map(|c| c.id.clone());
            item.comments.drain(..older);
            item.comments_total = Some(total);
        }
        Ok(Some(item))
    }

    fn comments(
        &self,
        ledger: &str,
        item: &str,
        before: &str,
        limit: usize,
    ) -> Result<CommentPage, GonkError> {
        let read = Asked::Comments(ledger.to_string(), before.to_string());
        self.reads.lock().unwrap().push(read);
        self.read(|| self.fails.clone().map_or(Ok(()), Err))?;
        let items = self.items.lock().unwrap();
        let item = items.iter().find(|i| i.iri == item).unwrap();
        let end = item.comments.iter().position(|c| c.id == before).unwrap();
        let older = end.saturating_sub(limit);
        Ok(CommentPage {
            comments: item.comments[older..end].to_vec(),
            total: item.comments.len(),
            next: item
                .comments
                .get(older)
                .filter(|_| older > 0)
                .map(|c| c.id.clone()),
        })
    }
}

impl GonkState for FakeGonk {
    fn set_state(
        &self,
        ledger: &str,
        item: &str,
        state: State,
        viewer: &str,
    ) -> Result<(), Unwritten> {
        self.reads
            .lock()
            .unwrap()
            .push(Asked::Item(ledger.to_string(), item.to_string()));
        self.read(|| self.fails.clone().map_or(Ok(()), Err))
            .map_err(Unwritten::NotSent)?;
        let mut items = self.items.lock().unwrap();
        let found = items.iter_mut().find(|i| i.iri == item).ok_or_else(|| {
            Unwritten::Refused(GonkError::new(
                "gonk has no such issue now, so nothing was written. Load the issue again.",
            ))
        })?;
        let action = ikigai_t3_adapter::gonk::state_change(found, state, viewer, PRINCIPAL)
            .map_err(Unwritten::Refused)?;
        if let Some(action) = action {
            self.writes
                .lock()
                .unwrap()
                .push((ledger.to_string(), item.to_string(), action.name()));
            match action {
                Action::Reopen => {
                    found.status = Status::Open;
                    found.closed_reason = None;
                }
                Action::Close(reason) => {
                    found.status = Status::Closed;
                    found.closed_reason = Some(reason.to_string());
                    found.claim = None;
                }
                Action::Claim { holder } => {
                    found.claim = Some(Claim {
                        holder,
                        principal: Some(PRINCIPAL.to_string()),
                    });
                }
                Action::Release { .. } => found.claim = None,
            }
        }
        Ok(())
    }
}

impl Comments for FakeGonk {
    fn comment(&self, ledger: &str, item: &str, text: &str) -> Result<(), Unwritten> {
        let write = (ledger.to_string(), item.to_string(), text.to_string());
        self.writes.lock().unwrap().push(write);
        match self.comment_answer.lock().unwrap().clone() {
            None => Ok(()),
            Some(why) => Err(why),
        }
    }
}

impl FakeGonk {
    /// The comments written so far.
    pub fn written(&self) -> Vec<(String, String, String)> {
        self.writes.lock().unwrap().clone()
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
        let site = Site {
            viewer: "robin".to_string(),
            page: "http://gonk.test".to_string(),
            principal: PRINCIPAL.to_string(),
        };
        let schema = schema::schema_with_patience(gonk.clone(), site, gonk.patience);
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
