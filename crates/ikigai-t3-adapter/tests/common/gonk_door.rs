//! A QUIC door that stands in for gonk's: `ikigai-quic`'s own server, over the answers a test
//! writes. The real gonk is in `tests/real_gonk.rs`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ikigai_core::{
    Bindings, Body, Bytes, Capability, Description, Endpoint, EndpointSpace, Error, Grammar,
    Invocation, Iri, Kernel, MetaRenderer, ReprType, Representation, Verb,
};
use ikigai_quic::{Admission, Drain, Identity, Session};
use ikigai_t3_adapter::quic::CertificateFiles;

/// What the door says to every read.
#[derive(Clone)]
pub enum Answer {
    Text(String),
    /// One answer for each name, and "not found" for any other.
    Each(Vec<(&'static str, String)>),
    NotFound,
    Denied(String),
    /// Refuses the read of this name with this error, and answers the others as `Each` does.
    Refuses(&'static str, fn() -> Error, Vec<(&'static str, String)>),
    /// Says nothing for this long, then lists no ledger.
    Silence(Duration),
    /// Sends spaces, this many at a time with a pause between, for longer than anyone should wait:
    /// it ends after 20 seconds, so that a test that waits for it fails.
    Endless(usize, Duration),
}

impl Answer {
    pub fn ledgers(names: &[&str]) -> Answer {
        let rows: Vec<_> = names
            .iter()
            .map(|name| serde_json::json!({ "name": name, "open": 1, "a later field": [] }))
            .collect();
        Answer::Text(serde_json::json!({ "schema": 1, "ledgers": rows }).to_string())
    }
}

/// What the door says to a write, once it has recorded it.
#[derive(Clone)]
pub enum Write {
    Written,
    Refuses(fn() -> Error),
    /// Changes the item after its read and refuses its old digest.
    ChangeThenRefuse(Answer),
    /// Says nothing for this long, then that it is written.
    Silence(Duration),
}

pub struct GonkDoor {
    pub address: SocketAddr,
    pub answer: Arc<Mutex<Answer>>,
    pub write: Arc<Mutex<Write>>,
    /// Every write, in order: its name, after `delete ` for a Delete, then its arguments as
    /// `name=value`, sorted.
    pub writes: Arc<Mutex<Vec<Vec<String>>>>,
    pub asked: Arc<AtomicUsize>,
    /// The last read: its name, then its arguments as `name=value` in order.
    pub last: Arc<Mutex<Vec<String>>>,
    /// Connections opened.
    pub opened: Arc<AtomicUsize>,
    /// Bytes of an endless answer.
    pub sent: Arc<AtomicU64>,
    /// Whether `close`'s contract takes `if_claim_digest`, as ikigai-ledger 0.28.6's does.
    pub claim_guard: Arc<AtomicBool>,
    server: Identity,
    client: Identity,
    serving: Option<(Drain, JoinHandle<()>)>,
}

impl GonkDoor {
    /// Opens a door on a free port that admits one certificate.
    pub fn open(answer: Answer) -> GonkDoor {
        let mut door = GonkDoor {
            address: "127.0.0.1:0".parse().unwrap(),
            answer: Arc::new(Mutex::new(answer)),
            write: Arc::new(Mutex::new(Write::Written)),
            writes: Arc::default(),
            asked: Arc::default(),
            last: Arc::default(),
            opened: Arc::default(),
            sent: Arc::default(),
            claim_guard: Arc::default(),
            server: ikigai_quic::generate(),
            client: ikigai_quic::generate(),
            serving: None,
        };
        door.start();
        door
    }

    pub fn says(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    pub fn written(&self) -> Vec<Vec<String>> {
        self.writes.lock().unwrap().clone()
    }

    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// Serves at the address it had before, with the identity it had before.
    pub fn start(&mut self) {
        let started = Instant::now();
        let socket = loop {
            match ikigai_quic::bind(self.address) {
                Ok(socket) => break socket,
                Err(e) if started.elapsed() > Duration::from_secs(5) => panic!("{e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        self.address = socket.local_addr().unwrap();
        let everything = Everything {
            answer: Arc::clone(&self.answer),
            write: Arc::clone(&self.write),
            writes: Arc::clone(&self.writes),
            asked: Arc::clone(&self.asked),
            last: Arc::clone(&self.last),
            sent: Arc::clone(&self.sent),
        };
        let opened = Arc::clone(&self.opened);
        let space = EndpointSpace::new().bind(EveryName, everything);
        let kernel = Kernel::with_meta_renderer(
            Arc::new(space),
            Arc::new(Contract {
                claim_guard: Arc::clone(&self.claim_guard),
            }),
        );
        let drain = Drain::new();
        let (stop, server) = (drain.clone(), copy(&self.server));
        let admitted = [self.client.cert_pem.clone()];
        let (tell, told) = mpsc::channel();
        let serving = std::thread::spawn(move || {
            tell.send(()).unwrap();
            let session = move |_: &_| {
                opened.fetch_add(1, Ordering::SeqCst);
                Some(Session {
                    capability: Capability::root(),
                    file_segment: String::new(),
                    principal: None,
                })
            };
            let _ = ikigai_quic::serve_draining_on(
                Arc::new(kernel),
                socket,
                &server,
                Admission::Pinned(&admitted),
                Arc::new(session),
                Duration::from_secs(60),
                None,
                &stop,
            );
        });
        told.recv().unwrap();
        self.serving = Some((drain, serving));
    }

    pub fn stop(&mut self) {
        if let Some((drain, serving)) = self.serving.take() {
            drain.trigger(Duration::from_millis(200));
            serving.join().unwrap();
        }
    }

    /// Puts a door in this one's place, with its certificate, that lets everybody in and lets
    /// nobody ask anything.
    pub fn allow_no_call(&mut self) -> NoCall {
        self.stop();
        let mut tls = ikigai_quic::https_server_tls(&self.server).unwrap();
        // The newest first: a call in an older version has a limit of its own.
        tls.alpn_protocols = (7..=11)
            .rev()
            .map(|n| format!("ikigai/{n}").into())
            .collect();
        let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls).unwrap();
        let mut config = quinn::ServerConfig::with_crypto(Arc::new(tls));
        let mut transport = quinn::TransportConfig::default();
        transport.max_concurrent_bidi_streams(0u32.into());
        // Without this the connection counts as idle after a while, and that ends the wait.
        transport.keep_alive_interval(Some(Duration::from_millis(100)));
        config.transport_config(Arc::new(transport));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let _inside = runtime.enter();
        // The door that was stopped gives its socket back on a thread of its own, which may not
        // have run yet: try again, with a limit, as `start` does.
        let started = Instant::now();
        let endpoint = loop {
            match quinn::Endpoint::server(config.clone(), self.address) {
                Ok(endpoint) => break endpoint,
                Err(e) if started.elapsed() > Duration::from_secs(5) => panic!("{e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let opened = Arc::new(AtomicUsize::new(0));
        let (door, count) = (endpoint.clone(), Arc::clone(&opened));
        runtime.spawn(async move {
            let mut held = Vec::new();
            while let Some(connecting) = door.accept().await {
                held.push(connecting.await.unwrap());
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        drop(_inside);
        NoCall {
            opened,
            endpoint,
            runtime,
        }
    }

    /// Writes the folder `ikigai-gonk client add` would, and gives back where it is.
    pub fn enroll(&self, home: &Path) -> CertificateFiles {
        write_bundle(home, &self.client, &self.server.cert_pem)
    }

    /// The settings that lead to this door.
    pub fn settings(&self) -> String {
        format!("t3-adapter.gonk = \"{}\"\n", self.address)
    }
}

pub struct NoCall {
    opened: Arc<AtomicUsize>,
    endpoint: quinn::Endpoint,
    runtime: tokio::runtime::Runtime,
}

impl NoCall {
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

impl Drop for NoCall {
    fn drop(&mut self) {
        self.endpoint.close(0u32.into(), b"");
        self.runtime.block_on(self.endpoint.wait_idle());
    }
}

/// Every name's Meta, in the part of gonk's JSON contract the adapter reads: a gonk with comment
/// pages, whose reads take `comments` (ikigai-ledger 0.28.6). The older contract is the real
/// gonk's, in `tests/real_gonk.rs`. With `claim_guard`, writes also take `if_claim_digest`, as
/// `close` does from ikigai-ledger 0.28.6.
struct Contract {
    claim_guard: Arc<AtomicBool>,
}

impl MetaRenderer for Contract {
    fn render(&self, _: &Description, _: &ReprType) -> Result<Representation, Error> {
        let mut actions = vec![
            serde_json::json!({ "verb": "Source", "inputs": [{ "name": "as" }, { "name": "comments" }] }),
        ];
        if self.claim_guard.load(Ordering::SeqCst) {
            actions.push(serde_json::json!({
                "verb": "Sink",
                "inputs": [{ "name": "item" }, { "name": "if_digest" }, { "name": "if_claim_digest" }],
            }));
        }
        let contract = serde_json::json!({ "id": "door", "actions": actions });
        Ok(Representation::new(
            ReprType::new("application/json"),
            contract.to_string().into_bytes(),
        ))
    }
}

struct EveryName;

impl Grammar for EveryName {
    fn match_iri(&self, _: &Iri) -> Option<Bindings> {
        Some(Bindings::new())
    }

    fn pattern(&self) -> String {
        "urn:iki:ledger:".to_string()
    }
}

struct Everything {
    answer: Arc<Mutex<Answer>>,
    write: Arc<Mutex<Write>>,
    writes: Arc<Mutex<Vec<Vec<String>>>>,
    asked: Arc<AtomicUsize>,
    last: Arc<Mutex<Vec<String>>>,
    sent: Arc<AtomicU64>,
}

#[async_trait]
impl Endpoint for Everything {
    async fn invoke(&self, _: &Invocation<'_>) -> Result<Representation, Error> {
        unreachable!("the door asks for a body")
    }

    async fn invoke_body(&self, call: &Invocation<'_>) -> Result<Representation<Body>, Error> {
        if matches!(call.request.verb, Verb::Sink | Verb::Delete) {
            return self.sink(call).await;
        }
        self.asked.fetch_add(1, Ordering::SeqCst);
        assert_eq!(call.request.verb, Verb::Source);
        let name = call.request.target.as_str();
        let format = if name == "urn:iki:store:graph-select" {
            "application/sparql-results+json"
        } else {
            "application/json"
        };
        assert_eq!(call.inline_str("as").unwrap(), format);
        let args = call.request.args.keys();
        let mut said: Vec<String> = args
            .map(|arg| format!("{arg}={}", call.inline_str(arg).unwrap()))
            .collect();
        said.sort();
        said.insert(0, name.to_string());
        *self.last.lock().unwrap() = said;
        let nothing = || Error::NotFound(format!("nothing is named {name}"));
        let answer = self.answer.lock().unwrap().clone();
        let body = match answer {
            Answer::Text(text) => Body::from(text.into_bytes()),
            Answer::Each(answers) => {
                let mut answers = answers.into_iter();
                let (_, text) = answers.find(|(n, _)| *n == name).ok_or_else(nothing)?;
                Body::from(text.into_bytes())
            }
            Answer::Refuses(refused, error, _) if refused == name => return Err(error()),
            Answer::Refuses(_, _, answers) => {
                let mut answers = answers.into_iter();
                let (_, text) = answers.find(|(n, _)| *n == name).ok_or_else(nothing)?;
                Body::from(text.into_bytes())
            }
            Answer::NotFound => return Err(nothing()),
            Answer::Denied(why) => return Err(Error::Denied(why.into())),
            Answer::Silence(time) => {
                std::thread::sleep(time);
                Body::from(br#"{"schema":1,"ledgers":[]}"#.to_vec())
            }
            Answer::Endless(length, pause) => {
                let sent = Arc::clone(&self.sent);
                let end = std::time::Instant::now() + Duration::from_secs(20);
                Body::once(futures_util::stream::unfold((), move |()| {
                    let sent = Arc::clone(&sent);
                    async move {
                        if std::time::Instant::now() > end {
                            return None;
                        }
                        tokio::time::sleep(pause).await;
                        sent.fetch_add(length as u64, Ordering::SeqCst);
                        Some((Ok(Bytes::from(vec![b' '; length])), ()))
                    }
                }))
            }
        };
        Ok(Representation::from_body(
            ReprType::new("application/json"),
            body,
        ))
    }
}

impl Everything {
    /// Records a write, then answers it.
    async fn sink(&self, call: &Invocation<'_>) -> Result<Representation<Body>, Error> {
        let mut said: Vec<String> = call
            .request
            .args
            .keys()
            .map(|arg| format!("{arg}={}", call.inline_str(arg).unwrap()))
            .collect();
        said.sort();
        let target = call.request.target.as_str();
        said.insert(
            0,
            match call.request.verb {
                Verb::Delete => format!("delete {target}"),
                _ => target.to_string(),
            },
        );
        self.writes.lock().unwrap().push(said);
        let write = self.write.lock().unwrap().clone();
        match write {
            Write::Written => {}
            Write::Refuses(error) => return Err(error()),
            Write::ChangeThenRefuse(answer) => {
                *self.answer.lock().unwrap() = answer;
                return Err(Error::Conflict("expected digest changed".into()));
            }
            Write::Silence(time) => tokio::time::sleep(time).await,
        }
        Ok(Representation::from_body(
            ReprType::new("text/plain"),
            Body::from(b"commented on #12".to_vec()),
        ))
    }
}

fn copy(identity: &Identity) -> Identity {
    Identity {
        cert_pem: identity.cert_pem.clone(),
        key_pem: identity.key_pem.clone(),
    }
}

/// The folder of certificates where the adapter looks for it by default.
pub fn write_bundle(home: &Path, client: &Identity, server_cert: &str) -> CertificateFiles {
    let dir = home.join("t3-adapter").join("gonk");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("client.crt"), &client.cert_pem).unwrap();
    std::fs::write(dir.join("server.crt"), server_cert).unwrap();
    write_private(dir.join("client.key"), &client.key_pem);
    CertificateFiles {
        server: dir.join("server.crt"),
        dir,
    }
}

fn write_private(path: PathBuf, text: &str) {
    std::fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o600)).unwrap();
    }
}
