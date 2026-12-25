//! A QUIC door that stands in for gonk's: `ikigai-quic`'s own server, over a list of ledgers the
//! test writes. The real gonk is in `tests/real_gonk.rs`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ikigai_core::{
    Capability, EndpointSpace, Error, Exact, FnEndpoint, Invocation, Kernel, ReprType,
    Representation, Verb,
};
use ikigai_quic::{Admission, Drain, Identity, Session};
use ikigai_t3_adapter::quic::CertificateFiles;

/// What the door says when it is asked for its ledgers.
#[derive(Clone)]
pub enum Answer {
    Text(String),
    Denied(String),
    /// Says nothing for this long, then lists no ledger.
    Silence(Duration),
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

pub struct GonkDoor {
    pub address: SocketAddr,
    pub answer: Arc<Mutex<Answer>>,
    pub asked: Arc<AtomicUsize>,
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
            asked: Arc::default(),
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
        let (answer, asked) = (Arc::clone(&self.answer), Arc::clone(&self.asked));
        let ledgers = FnEndpoint::new("ledgers", move |call: &Invocation<'_>| {
            asked.fetch_add(1, Ordering::SeqCst);
            assert_eq!(call.request.verb, Verb::Source);
            assert_eq!(call.inline_str("as").unwrap(), "application/json");
            let answer = answer.lock().unwrap().clone();
            let text = match answer {
                Answer::Text(text) => text,
                Answer::Denied(why) => return Err(Error::Denied(why.into())),
                Answer::Silence(time) => {
                    std::thread::sleep(time);
                    r#"{"schema":1,"ledgers":[]}"#.to_string()
                }
            };
            let json = ReprType::new("application/json");
            Ok(Representation::new(json, text.into_bytes()))
        });
        let kernel = Kernel::new(Arc::new(
            EndpointSpace::new().bind(Exact::new("urn:iki:ledger:ledgers"), ledgers),
        ));
        let drain = Drain::new();
        let (stop, server) = (drain.clone(), copy(&self.server));
        let admitted = [self.client.cert_pem.clone()];
        let (tell, told) = mpsc::channel();
        let serving = std::thread::spawn(move || {
            tell.send(()).unwrap();
            let session = |_: &_| {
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

    /// Writes the folder `ikigai-gonk client add` would, and gives back where it is.
    pub fn enroll(&self, home: &Path) -> CertificateFiles {
        write_bundle(home, &self.client, &self.server.cert_pem)
    }

    /// The settings that lead to this door.
    pub fn settings(&self) -> String {
        format!("t3-adapter.gonk = \"{}\"\n", self.address)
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
