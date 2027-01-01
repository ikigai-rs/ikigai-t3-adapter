//! The connection to gonk: QUIC, with a client certificate that gonk enrolled for this program.
//!
//! gonk decides what the certificate may read and whether it may comment or change state. This
//! program never uses the owner's socket, which would carry the owner's whole authority.

use std::fmt::Display;
use std::io::{ErrorKind, Read};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ikigai_core::{ArgRef, Capability, Error, Iri, Request, Verb};
use ikigai_quic::{Identity, QuicResolver};
use serde::Deserialize;
use tokio::sync::Semaphore;

use crate::gonk::{
    may_have_been_written, state_change, Action, Comments, GonkError, GonkState, Inventory, Items,
    State, Unwritten,
};
use crate::items::{Ask, Comment, CommentPage, Item, Page, Sort, Status, MAX_NUMBER};
use crate::reads::MAX_READS;
use crate::text::brief;

/// How long a claim lasts when `t3-adapter.claim-lease` is not set: 7 days, in gonk's words.
pub const DEFAULT_LEASE: &str = "604800s";

/// How long one read of gonk may take, connecting and the wait for a place included. T3 v0.1.17 sets no limit of its own
/// on a call (`LinearApi.ts`, lines 245 to 263), so the first to give up there is Node's `fetch`,
/// after 300 seconds without an answer.
pub const READ_LIMIT: Duration = Duration::from_secs(10);

/// The largest answer read. The longest list is of 500 items without their text, about 1 KiB each
/// and more for one with many links. An item comes with all of its text and comments.
pub const MAX_ANSWER: usize = 2 * 1024 * 1024;

/// How many comments come with an item: those of T3's largest page and more, so that its next
/// page is often read from them too.
const FIRST_COMMENTS: usize = 100;

/// The most comments gonk gives on one page.
const MAX_COMMENTS: usize = 250;

/// How many bytes of comments gonk puts on one page: half of [`MAX_ANSWER`], so that the item, the
/// page's envelope and gonk's own count, which is of the comments as its JSON writes them, fit.
/// Only a page of one comment larger than this passes it.
const COMMENT_BYTES: usize = MAX_ANSWER / 2;

/// How `ikigai-quic` says that the server's certificate is not the pinned one. It has no kind of
/// its own; if the words change, the sentence is the general one.
const ANOTHER_GONK: &str = "server certificate does not match the pinned certificate";

/// The version of gonk's JSON this program reads. gonk adds fields without changing it.
const SCHEMA: u32 = 1;

/// Where the certificates are. The folder is laid out as `ikigai-gonk client add` writes it.
#[derive(Debug, Clone)]
pub struct CertificateFiles {
    /// Holds `client.crt` and `client.key`.
    pub dir: PathBuf,
    /// The certificate gonk must present.
    pub server: PathBuf,
}

/// This program's certificate and private key, and gonk's certificate.
pub struct Certificate {
    identity: Identity,
    server: String,
    /// What gonk knows this program by: the SHA-256 of its certificate.
    pub fingerprint: String,
}

impl Certificate {
    /// The IRI gonk records for what this certificate does.
    pub fn principal(&self) -> String {
        format!("{PRINCIPAL}{}", self.fingerprint)
    }
}

/// What every certificate's IRI in gonk begins with.
pub const PRINCIPAL: &str = "urn:iki:host:gonk:client:";

impl CertificateFiles {
    pub fn client(&self) -> PathBuf {
        self.dir.join("client.crt")
    }

    /// Reads the three files and checks that they can be used together.
    pub fn load(&self) -> Result<Certificate, String> {
        let cert_pem = self.read(&self.client(), false)?;
        let key_pem = self.read(&self.dir.join("client.key"), true)?;
        let server = self.read(&self.server, false)?;
        let unusable = |e: std::io::Error| {
            format!(
                "The certificate in {} cannot be used with gonk's in {}: {e}.",
                self.dir.display(),
                self.server.display()
            )
        };
        let fingerprint = ikigai_quic::fingerprint_of_pem(&cert_pem).map_err(unusable)?;
        let identity = Identity { cert_pem, key_pem };
        // Built only to see that it can be: a key that is not the certificate's fails here, and
        // not later as a gonk that could not be reached.
        ikigai_quic::pinned_https_client_tls_presenting(&server, &identity).map_err(unusable)?;
        Ok(Certificate {
            identity,
            server,
            fingerprint,
        })
    }

    fn read(&self, path: &Path, private: bool) -> Result<String, String> {
        let shown = path.display();
        let failed = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => format!(
                "There is no {shown}, which this program needs to sign in to gonk. On gonk's \
                 machine, run `ikigai-gonk client add t3-adapter --ledger <ledger>=read` and \
                 restart gonk. Then copy the folder it made to {}.",
                self.dir.display()
            ),
            _ => format!("{shown} could not be read: {e}."),
        };
        let mut file = std::fs::File::open(path).map_err(failed)?;
        if private && others_can_open(&file).map_err(failed)? {
            return Err(format!(
                "Other people on this machine can open the private key {shown}. Make it yours \
                 alone with `chmod 600`."
            ));
        }
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(failed)?;
        Ok(text)
    }
}

/// Asked of the open file, so it is the file that is read.
#[cfg(unix)]
fn others_can_open(file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    Ok(file.metadata()?.permissions().mode() & 0o077 != 0)
}

/// Elsewhere the folder's own access list governs.
#[cfg(not(unix))]
fn others_can_open(_: &std::fs::File) -> std::io::Result<bool> {
    Ok(false)
}

/// gonk over QUIC, on a new connection for each read.
///
/// gonk gives an open connection no more than it had when it was opened, so a ledger added to the
/// grant would not show on one that was kept. A new one also finds a gonk that was restarted, and
/// certificates that were replaced.
#[derive(Clone)]
pub struct QuicGonk {
    address: SocketAddr,
    files: CertificateFiles,
    limit: Duration,
    /// How long a claim lasts, in gonk's words, such as `604800s`.
    lease: String,
    /// One for each connection that may be open.
    places: Arc<Semaphore>,
}

impl QuicGonk {
    pub fn new(address: SocketAddr, files: CertificateFiles) -> QuicGonk {
        QuicGonk::with_limit(address, files, READ_LIMIT)
    }

    /// [`new`](Self::new) with another [`READ_LIMIT`], for a test that cannot wait that long.
    pub fn with_limit(address: SocketAddr, files: CertificateFiles, limit: Duration) -> QuicGonk {
        QuicGonk {
            address,
            files,
            limit,
            lease: DEFAULT_LEASE.to_string(),
            places: Arc::new(Semaphore::new(MAX_READS)),
        }
    }

    /// Claims last this long, in gonk's words, such as `604800s`.
    pub fn with_lease(mut self, lease: impl Into<String>) -> QuicGonk {
        self.lease = lease.into();
        self
    }

    /// The one write `action` makes. A close and a reopen are guarded by the digest read; a close
    /// also by the claim digest read when `guards_claim`, which is a gonk whose close takes it
    /// (ikigai-ledger 0.28.6). A claim and a release are guarded by gonk's own check of the
    /// holder, which `from` makes on a release. Nothing here sends `takeover` or `early`.
    fn state_request(
        &self,
        ledger: &str,
        item: &str,
        read: &Item,
        action: &Action,
        guards_claim: bool,
    ) -> Result<Request, GonkError> {
        let (verb, endpoint) = match action {
            Action::Close(_) => (Verb::Sink, "close"),
            Action::Reopen => (Verb::Sink, "reopen"),
            Action::Claim { .. } => (Verb::Sink, "claim"),
            Action::Release { .. } => (Verb::Delete, "claim"),
        };
        let iri = Iri::parse(format!("urn:iki:ledger:{ledger}:{endpoint}"))
            .map_err(|e| self.answered(&e))?;
        let arg = |value: &str| ArgRef::Inline(value.as_bytes().to_vec());
        let request = Request::new(verb, iri).with_arg("item", arg(item));
        Ok(match action {
            Action::Close(reason) if guards_claim => request
                .with_arg("if_digest", arg(digest_of(read)?))
                .with_arg("if_claim_digest", arg(claim_digest_of(read)?))
                .with_arg("reason", arg(reason)),
            Action::Close(reason) => request
                .with_arg("if_digest", arg(digest_of(read)?))
                .with_arg("reason", arg(reason)),
            Action::Reopen => request.with_arg("if_digest", arg(digest_of(read)?)),
            Action::Claim { holder } => request
                .with_arg("content", arg(holder))
                .with_arg("lease", arg(&self.lease)),
            Action::Release { from } => request.with_arg("from", arg(from)),
        })
    }

    /// Reads one resource as JSON.
    ///
    /// `ikigai-quic` can limit each wait for a part of the answer, but not the whole, and not the
    /// wait for gonk to allow a call at all. So the read has a thread of its own, and the limit is
    /// how long that is waited for. The thread keeps its place until its connection is closed, so
    /// reads that never end cannot pile up.
    fn source(&self, iri: String, args: Vec<Arg>, doing: Doing) -> Result<Answered, GonkError> {
        self.connected(move |gonk, connection, until| {
            gonk.ask(connection, &iri, args, until, doing)
        })
    }

    /// Does `work` over one connection of its own, in one place and within one [`READ_LIMIT`].
    fn connected<T: Send + 'static>(
        &self,
        work: impl FnOnce(&QuicGonk, &QuicResolver, Instant) -> Result<T, GonkError> + Send + 'static,
    ) -> Result<T, GonkError> {
        let until = Instant::now() + self.limit;
        let place = loop {
            match Arc::clone(&self.places).try_acquire_owned() {
                Ok(place) => break place,
                Err(_) if Instant::now() >= until => return Err(self.silent()),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let (tell, told) = mpsc::channel();
        let gonk = self.clone();
        std::thread::spawn(move || {
            let _place = place;
            match gonk.connect() {
                // Told before the connection is dropped, because closing it takes about 80 ms.
                Ok(connection) => {
                    let connection = connection.with_call_timeout(Some(left(until)));
                    let _ = tell.send(work(&gonk, &connection, until));
                }
                Err(why) => {
                    let _ = tell.send(Err(why));
                }
            }
        });
        told.recv_timeout(left(until)).unwrap_or_else(|e| match e {
            RecvTimeoutError::Timeout => Err(self.silent()),
            RecvTimeoutError::Disconnected => Err(GonkError::new("Reading from gonk failed.")),
        })
    }

    /// Sends one comment, once. Nothing here sends it again, and `ikigai-quic` does not replay a
    /// streamed call.
    ///
    /// Like a read, it has a thread of its own and [`READ_LIMIT`] to end. Whether the comment was
    /// sent is kept beside the thread: a comment is sent only while somebody waits for it, and one
    /// that was sent is never said to be unwritten unless gonk said so.
    fn write(&self, ledger: &str, item: &str, text: &str) -> Result<(), Unwritten> {
        let until = Instant::now() + self.limit;
        let place = loop {
            match Arc::clone(&self.places).try_acquire_owned() {
                Ok(place) => break place,
                Err(_) if Instant::now() >= until => return Err(Unwritten::NotSent(self.silent())),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let iri = Iri::parse(format!("urn:iki:ledger:{ledger}:comment"))
            .map_err(|e| Unwritten::NotSent(self.answered(&e)))?;
        // `item` and `content`, and no other argument, whatever the text says.
        let request = Request::new(Verb::Sink, iri)
            .with_arg("item", ArgRef::Inline(item.as_bytes().to_vec()))
            .with_arg("content", ArgRef::Inline(text.as_bytes().to_vec()));
        let sent = Arc::new(Mutex::new(Sent::No));
        let (tell, told) = mpsc::channel();
        let (gonk, ledger, shared) = (self.clone(), ledger.to_string(), Arc::clone(&sent));
        std::thread::spawn(move || {
            let _place = place;
            let connection = match gonk.connect() {
                Ok(connection) => connection.with_call_timeout(Some(left(until))),
                Err(why) => return drop(tell.send(Err(Unwritten::NotSent(why)))),
            };
            {
                let mut sent = shared.lock().unwrap_or_else(PoisonError::into_inner);
                if *sent == Sent::GaveUp || Instant::now() >= until {
                    *sent = Sent::GaveUp;
                    return drop(tell.send(Err(Unwritten::NotSent(gonk.silent()))));
                }
                *sent = Sent::Yes;
            }
            let answer =
                connection.issue_streamed(request, &Capability::root(), &Default::default(), None);
            // An answer that began is gonk's word that the comment is written. Its text is not
            // needed, and dropping it tells gonk to stop sending it.
            let _ = tell.send(answer.map(drop).map_err(|e| gonk.unwritten(&e, &ledger)));
        });
        let gave_up = || {
            let mut sent = sent.lock().unwrap_or_else(PoisonError::into_inner);
            if *sent == Sent::Yes {
                return Unwritten::Unknown(GonkError::new(may_have_been_written(&format!(
                    "gonk at {} did not answer",
                    self.address
                ))));
            }
            *sent = Sent::GaveUp;
            Unwritten::NotSent(self.silent())
        };
        match told.recv_timeout(left(until)) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Err(gave_up()),
        }
    }

    /// gonk's refusal of a comment that was sent, by its kind. Only an answer of gonk's that the
    /// call was refused is called unwritten. A lost connection, a call that ran out of time, and
    /// an error gonk does not type may each have come after the write.
    fn unwritten(&self, e: &Error, ledger: &str) -> Unwritten {
        let words = Some(e.to_string());
        let refused = |said: String| {
            Unwritten::Refused(GonkError {
                said,
                gonk: words.clone(),
            })
        };
        match e {
            Error::Denied(_) => refused(format!(
                "This program was given read access to the ledger `{ledger}` and not the right to \
                 comment in it, so nothing was written. The section \"Allow comments\" of \
                 ikigai-t3-adapter's README says how to allow it."
            )),
            Error::NotFound(_) | Error::Gone(_) => refused(
                "gonk has no such issue now, so nothing was written. Load the issue again."
                    .to_string(),
            ),
            Error::RetryAfter { .. } => refused(format!(
                "gonk is too busy to take a comment now, so nothing was written. Try again in {}.",
                match e.retry_after_millis() {
                    Some(ms) if ms > 1000 => format!("{} seconds", ms.div_ceil(1000)),
                    Some(_) => "a second".to_string(),
                    None => "a moment".to_string(),
                }
            )),
            Error::MissingArgument(_)
            | Error::InvalidArgument { .. }
            | Error::Conflict(_)
            | Error::Unresolved(_)
            | Error::Unsupported { .. }
            | Error::DepthExceeded { .. }
            | Error::Refused(_) => refused(format!(
                "gonk at {} refused the comment, so nothing was written. The log where \
                 `ikigai-t3-adapter serve` runs has gonk's reason.",
                self.address
            )),
            Error::Timeout(_) => Unwritten::Unknown(GonkError {
                said: may_have_been_written(&format!("gonk at {} did not answer", self.address)),
                gonk: words,
            }),
            Error::Unavailable(_) | Error::GaveUp { .. } => Unwritten::Unknown(GonkError {
                said: may_have_been_written(&format!(
                    "The connection to gonk at {} was lost",
                    self.address
                )),
                gonk: words,
            }),
            // Such as an error in making the answer, which comes after the write.
            _ => Unwritten::Unknown(GonkError {
                said: may_have_been_written(&format!(
                    "gonk at {} answered with an error",
                    self.address
                )),
                gonk: words,
            }),
        }
    }

    fn state_unwritten(&self, e: &Error, ledger: &str, action: &Action) -> Unwritten {
        let words = Some(e.to_string());
        let claiming = matches!(action, Action::Claim { .. } | Action::Release { .. });
        let changed = "The claim changed hands or ended, so nothing was written. Load the issue again to see who holds it.";
        let said = match e {
            // Without the close grant, gonk refuses to release another certificate's claim as a
            // denial and not as a conflict. The grant is not what is wrong.
            Error::Denied(why) if claiming && why.to_string().contains("is held by") => changed.to_string(),
            Error::Denied(_) if claiming => format!("This program does not have the right to claim or release items in `{ledger}`, so nothing was written; see Allow claiming and releasing in the README."),
            Error::Denied(_) => format!("This program does not have the right to close or reopen items in `{ledger}`, so nothing was written; see Allow closing and reopening in the README."),
            Error::Conflict(message) if claiming && message.contains("ready condition") => "This item is not ready to be claimed, so nothing was written. Its page on gonk says what it waits for.".to_string(),
            Error::Conflict(message) if claiming && message.contains("is offered to") => "This item is offered to somebody waiting for it, so nothing was written. Its page on gonk says until when.".to_string(),
            Error::Conflict(message) if claiming && message.contains("closed") => "This item was closed, so nothing was written. Load the issue again.".to_string(),
            Error::Conflict(_) if claiming => changed.to_string(),
            Error::Conflict(message) if message.contains("expected claim digest") => claim_changed(message),
            Error::Conflict(message) if message.contains("expected digest") => "The item changed, so nothing was written; load the issue again.".to_string(),
            Error::Conflict(message) if message.contains("close condition") => "The item's close condition did not hold, so nothing was written; check it on gonk's page.".to_string(),
            Error::Conflict(_) => "gonk refused the state change, so nothing was written. Check the adapter's log for its reason.".to_string(),
            Error::NotFound(_) | Error::Gone(_) => "gonk has no such issue now, so nothing was written. Load the issue again.".to_string(),
            Error::MissingArgument(_) | Error::InvalidArgument { .. } | Error::Unresolved(_) | Error::Unsupported { .. } | Error::DepthExceeded { .. } | Error::Refused(_) | Error::RetryAfter { .. } => "gonk refused the state change, so nothing was written. Check the adapter's log for its reason.".to_string(),
            _ => return Unwritten::Unknown(GonkError { said: "The state change was sent and may have been written. Load the issue again before trying again.".to_string(), gonk: words }),
        };
        Unwritten::Refused(GonkError { said, gonk: words })
    }

    /// Reads a resource over an established connection.
    fn ask(
        &self,
        connection: &QuicResolver,
        iri: &str,
        args: Vec<Arg>,
        until: Instant,
        doing: Doing,
    ) -> Result<Answered, GonkError> {
        self.ask_or(connection, Verb::Source, iri, args, until, doing, |_| false)?
            .map_err(|e| self.failed(&e, doing))
    }

    /// [`ask`](Self::ask), which gives back gonk's own refusal when `kept` holds for it.
    #[allow(clippy::too_many_arguments)]
    fn ask_or(
        &self,
        connection: &QuicResolver,
        verb: Verb,
        iri: &str,
        args: Vec<Arg>,
        until: Instant,
        doing: Doing,
        kept: fn(&Error) -> bool,
    ) -> Result<Result<Answered, Error>, GonkError> {
        let iri = Iri::parse(iri).map_err(|e| self.answered(&e))?;
        let format = match doing {
            Doing::Labels => "application/sparql-results+json",
            _ => "application/json",
        };
        let mut request =
            Request::new(verb, iri).with_arg("as", ArgRef::Inline(format.as_bytes().to_vec()));
        for (name, value) in args {
            request = request.with_arg(name, ArgRef::Inline(value.into_bytes()));
        }
        // Asking with every authority is asking with what gonk granted the certificate: gonk
        // answers under the narrower of the two.
        let answer =
            connection.issue_streamed(request, &Capability::root(), &Default::default(), None);
        let mut answer = match answer {
            Ok(answer) => answer,
            Err(Error::NotFound(_)) => return Ok(Ok(Answered::Nothing)),
            Err(e) if kept(&e) => return Ok(Err(e)),
            Err(e) => return Err(self.failed(&e, doing)),
        };
        let mut bytes = Vec::new();
        let mut part = vec![0; 64 * 1024];
        loop {
            match answer.read(&mut part) {
                Ok(0) => return Ok(Ok(Answered::Json(bytes))),
                Ok(length) => bytes.extend_from_slice(&part[..length]),
                Err(e) if e.kind() == ErrorKind::TimedOut => return Err(self.silent()),
                Err(e) => return Err(self.lost(&e, doing)),
            }
            if bytes.len() > MAX_ANSWER && doing == Doing::Comments {
                // A page always holds one comment whole, and is otherwise at most COMMENT_BYTES.
                return Err(GonkError::new(format!(
                    "A comment of this issue is larger than {} KiB, the most this adapter reads, \
                     so T3 cannot show it or the comments before it. Read them on gonk's page.",
                    MAX_ANSWER / 1024
                )));
            }
            if bytes.len() > MAX_ANSWER {
                // Dropping the answer tells gonk to stop sending it.
                return Err(GonkError::new(format!(
                    "gonk's answer is larger than {} KiB, the most this adapter reads.",
                    MAX_ANSWER / 1024
                )));
            }
            if Instant::now() >= until {
                // Nobody waits any more, so an answer that drips in gives its place back.
                return Err(self.silent());
            }
        }
    }

    /// `ikigai-quic` gives up connecting after 5 seconds.
    fn connect(&self) -> Result<QuicResolver, GonkError> {
        let with = self.files.load().map_err(GonkError::new)?;
        self.connect_certificate(&with)
    }

    fn connect_certificate(&self, with: &Certificate) -> Result<QuicResolver, GonkError> {
        ikigai_quic::connect_with(self.address, &with.identity, &with.server, self.limit).map_err(
            |e| match e.kind() {
                ErrorKind::TimedOut => self.silent(),
                ErrorKind::PermissionDenied => self.refused(&e),
                _ if e.to_string().contains(ANOTHER_GONK) => self.changed(),
                _ => self.unreachable(&e),
            },
        )
    }

    /// gonk's refusal of a read, by its kind and never by its words. The words go to the log.
    ///
    /// Nothing here is tried again: a read that ran past gonk's budget costs gonk the same the
    /// second time, and the others are for a person, or T3's next query, to try.
    fn failed(&self, e: &Error, doing: Doing) -> GonkError {
        let said = match e {
            // Most often the wait of this program's own call, which says nothing of gonk's.
            Error::Timeout(_) => return self.silent(),
            Error::OverBudget { .. } => format!(
                "gonk took too long to {}. It may be busy: try again in a moment{}.",
                doing.verb(),
                doing.narrower()
            ),
            Error::RetryAfter { .. } => format!(
                "gonk is too busy to {} now. Try again in {}.",
                doing.verb(),
                match e.retry_after_millis() {
                    Some(ms) if ms > 1000 => format!("{} seconds", ms.div_ceil(1000)),
                    Some(_) => "a second".to_string(),
                    None => "a moment".to_string(),
                }
            ),
            Error::Denied(_) => format!(
                "gonk at {} does not let this adapter {}. On gonk's machine, `ikigai-gonk client \
                 list` names the grant of this certificate, and `gonk/grants.json` in gonk's \
                 config home has the ledgers of each grant.",
                self.address,
                doing.verb()
            ),
            // Most often the connection, such as one gonk closed because it does not know the
            // certificate.
            Error::Unavailable(_) | Error::GaveUp { .. } => self.unreachable(e).said,
            _ => format!(
                "gonk at {} could not {}. The log where `ikigai-t3-adapter serve` runs has gonk's \
                 reason.",
                self.address,
                doing.verb()
            ),
        };
        GonkError {
            said,
            gonk: Some(e.to_string()),
        }
    }

    /// The answer stopped coming before its end.
    fn lost(&self, e: &std::io::Error, doing: Doing) -> GonkError {
        GonkError {
            said: format!(
                "The connection to gonk at {} was lost before gonk could {}. Try again in a \
                 moment.",
                self.address,
                doing.verb()
            ),
            gonk: Some(e.to_string()),
        }
    }

    fn silent(&self) -> GonkError {
        GonkError::new(format!(
            "gonk did not answer at {}. Check that it is running there, then try again.",
            self.address
        ))
    }

    fn unreachable(&self, e: &dyn Display) -> GonkError {
        GonkError::new(format!(
            "gonk could not be reached at {}: {}. Check that it is running there, and that it was \
             restarted after `ikigai-gonk client add`.",
            self.address,
            reason(e)
        ))
    }

    fn changed(&self) -> GonkError {
        GonkError::new(format!(
            "What answers at {} is not the gonk this adapter knows: its certificate is not the one \
             in {}. If gonk got a new certificate, copy its `server.crt` there again.",
            self.address,
            self.files.server.display()
        ))
    }

    fn refused(&self, e: &dyn Display) -> GonkError {
        GonkError::new(format!(
            "gonk at {} refused this adapter: {}. On gonk's machine, `ikigai-gonk client list` \
             names the grant of this certificate, and `gonk/grants.json` in gonk's config home has \
             the ledgers of each grant.",
            self.address,
            reason(e)
        ))
    }

    fn answered(&self, e: &dyn Display) -> GonkError {
        GonkError::new(format!(
            "gonk at {} answered with an error: {}.",
            self.address,
            reason(e)
        ))
    }
}

/// What a read is for, in the words of the sentence that says it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    Ledgers,
    Labels,
    Items,
    Item,
    Comments,
}

impl Doing {
    fn verb(self) -> &'static str {
        match self {
            Doing::Ledgers => "list its ledgers",
            Doing::Labels => "list the labels",
            Doing::Items => "list these items",
            Doing::Item => "read this issue",
            Doing::Comments => "read this issue's comments",
        }
    }

    /// Only a list is narrowed by a filter in T3.
    fn narrower(self) -> &'static str {
        match self {
            Doing::Items => ", or choose a narrower filter",
            Doing::Ledgers | Doing::Labels | Doing::Item | Doing::Comments => "",
        }
    }
}

/// Whether a comment has gone to gonk, as far as the thread that sends it knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    No,
    Yes,
    /// Nobody waits any more, so it is not sent.
    GaveUp,
}

/// An argument of a read, by its name in gonk.
type Arg = (&'static str, String);

enum Answered {
    Json(Vec<u8>),
    /// gonk has nothing by that name.
    Nothing,
}

fn left(until: Instant) -> Duration {
    until.saturating_duration_since(Instant::now())
}

/// Somebody else's sentence, to stand inside one of ours.
fn reason(e: &dyn Display) -> String {
    brief(e.to_string().trim_end_matches('.'))
}

/// gonk's list of ledgers, as much of it as this program uses. `ikigai_ledger::json` has the whole
/// type; it is not used for the reason `codes::is_ledger_name` gives.
#[derive(Deserialize)]
struct LedgersDocument {
    ledgers: Vec<Ledger>,
}

#[derive(Deserialize)]
struct Ledger {
    name: String,
}

#[derive(Deserialize)]
struct ItemsDocument {
    ledger: String,
    total: usize,
    offset: usize,
    items: Vec<Item>,
    unreadable: Vec<Unreadable>,
}

#[derive(Deserialize)]
struct Unreadable {
    iri: String,
}

#[derive(Deserialize)]
struct ItemDocument {
    ledger: String,
    item: Item,
}

/// A resource's contract, its Meta in JSON, as much of it as says which inputs a read takes.
#[derive(Deserialize)]
struct Contract {
    actions: Vec<ContractAction>,
}

#[derive(Deserialize)]
struct ContractAction {
    verb: String,
    #[serde(default)]
    inputs: Vec<ContractInput>,
}

#[derive(Deserialize)]
struct ContractInput {
    name: String,
}

/// One page of an item's comments (ikigai-ledger 0.28.6, `comment`'s Source).
#[derive(Deserialize)]
struct CommentPageDocument {
    ledger: String,
    item: String,
    total: usize,
    /// The newest first.
    comments: Vec<Comment>,
    next: Option<String>,
}

/// Every document of gonk's says its version, and that is read before the rest.
#[derive(Deserialize)]
struct Version {
    schema: u32,
}

/// Reads gonk's JSON. `what` names it in the sentence when it is not what this program knows.
fn document<T: for<'a> Deserialize<'a>>(what: &str, json: &[u8]) -> Result<T, GonkError> {
    let broken = |e: serde_json::Error| unreadable(what, &reason(&e));
    let Version { schema } = serde_json::from_slice(json).map_err(broken)?;
    if schema != SCHEMA {
        return Err(unreadable(what, &format!("it is in format {schema}")));
    }
    serde_json::from_slice(json).map_err(broken)
}

fn unreadable(what: &str, why: &str) -> GonkError {
    GonkError::new(format!(
        "{what} cannot be read: {why}. This version of ikigai-t3-adapter may be too old for that \
         gonk."
    ))
}

impl Inventory for QuicGonk {
    fn names(&self) -> Result<Vec<String>, GonkError> {
        let what = "gonk's list of ledgers";
        let Answered::Json(json) = self.source(
            "urn:iki:ledger:ledgers".to_string(),
            Vec::new(),
            Doing::Ledgers,
        )?
        else {
            return Err(unreadable(what, "gonk has none"));
        };
        let list: LedgersDocument = document(what, &json)?;
        Ok(list.ledgers.into_iter().map(|ledger| ledger.name).collect())
    }
}

impl Items for QuicGonk {
    fn labels(&self, ledger: &str, limit: usize) -> Result<Vec<String>, GonkError> {
        // A ledger read grant already includes its graph. Pass that graph separately:
        // no ledger name or text from T3 is part of the query.
        if !crate::codes::is_ledger_name(ledger) {
            return Err(unreadable("gonk's list of labels", "invalid ledger name"));
        }
        let query = format!(
            "PREFIX l: <https://ikigai-rs.dev/ns/ledger#> \
             SELECT DISTINCT ?label WHERE {{ ?item a l:Item ; l:label ?label . }} \
             ORDER BY ?label LIMIT {limit}"
        );
        let args = vec![
            ("graph", format!("urn:iki:ledger:graph:{ledger}")),
            ("query", query),
        ];
        let what = format!("gonk's list of labels in `{ledger}`");
        let Answered::Json(json) =
            self.source("urn:iki:store:graph-select".into(), args, Doing::Labels)?
        else {
            return Err(unreadable(&what, "the graph query was not found"));
        };
        // SPARQL Results JSON has no ledger document schema number.
        let doc: serde_json::Value =
            serde_json::from_slice(&json).map_err(|e| unreadable(&what, &reason(&e)))?;
        let rows = doc["results"]["bindings"]
            .as_array()
            .filter(|rows| {
                rows.len() <= limit && doc["head"]["vars"] == serde_json::json!(["label"])
            })
            .ok_or_else(|| unreadable(&what, "expected label bindings"))?;
        rows.iter()
            .map(|row| {
                let label = &row["label"];
                label["value"]
                    .as_str()
                    .filter(|_| label["type"] == "literal")
                    .map(str::to_owned)
                    .ok_or_else(|| unreadable(&what, "expected a label literal"))
            })
            .collect()
    }

    fn page(&self, ask: &Ask) -> Result<Page, GonkError> {
        let what = format!("gonk's list of the items in `{}`", ask.ledger);
        let iri = format!("urn:iki:ledger:{}:items", ask.ledger);
        let Answered::Json(json) = self.source(iri, arguments(ask), Doing::Items)? else {
            return Err(unreadable(&what, "gonk has none"));
        };
        let list: ItemsDocument = document(&what, &json)?;
        let (rows, reaches) = (list.items.len(), list.total.saturating_sub(ask.offset));
        if list.ledger != ask.ledger || list.offset != ask.offset || rows > ask.limit {
            return Err(unreadable(&what, "it is not the page that was asked for"));
        }
        // gonk counts the items it cannot read in the total, and says which they are.
        if rows < reaches.min(ask.limit) && list.unreadable.is_empty() {
            return Err(unreadable(&what, "it has fewer items than it says"));
        }
        for item in &list.items {
            belongs(item, &ask.ledger).map_err(|why| unreadable(&what, why))?;
        }
        Ok(Page {
            items: list.items.into_iter().map(Arc::new).collect(),
            total: list.total,
            unreadable: list.unreadable.into_iter().map(|bad| bad.iri).collect(),
        })
    }

    fn item(&self, ledger: &str, id: &str) -> Result<Option<Item>, GonkError> {
        let iri = format!("urn:iki:ledger:{ledger}:item:{id}");
        let ledger = ledger.to_owned();
        self.connected(move |gonk, connection, until| {
            gonk.read_item(connection, &ledger, &iri, until)
        })
    }

    fn comments(
        &self,
        ledger: &str,
        item: &str,
        before: &str,
        limit: usize,
    ) -> Result<CommentPage, GonkError> {
        let (ledger, item, before) = (ledger.to_owned(), item.to_owned(), before.to_owned());
        self.connected(move |gonk, connection, until| {
            gonk.comment_page(connection, &ledger, &item, Some(before), limit, until)
        })
    }
}

impl QuicGonk {
    /// The item without its comments, then the newest page of them, over one connection. A gonk
    /// older than comment pages (ikigai-ledger 0.28.6) refuses `comments` by name, and is asked
    /// again for the whole item, as before.
    fn read_item(
        &self,
        connection: &QuicResolver,
        ledger: &str,
        iri: &str,
        until: Instant,
    ) -> Result<Option<Item>, GonkError> {
        let what = format!("gonk's item in `{ledger}`");
        let answer = if self.pages_comments(connection, iri, until) {
            let without = vec![("comments", "none".to_string())];
            let source = Verb::Source;
            let answer = self.ask_or(
                connection,
                source,
                iri,
                without,
                until,
                Doing::Item,
                refuses_comments,
            )?;
            match answer {
                Ok(answer) => answer,
                Err(_) => self.ask(connection, iri, Vec::new(), until, Doing::Item)?,
            }
        } else {
            self.ask(connection, iri, Vec::new(), until, Doing::Item)?
        };
        let Answered::Json(json) = answer else {
            return Ok(None);
        };
        let answer: ItemDocument = document(&what, &json)?;
        if answer.ledger != ledger {
            return Err(unreadable(&what, "it is of another ledger"));
        }
        let mut item = answer.item;
        belongs(&item, ledger).map_err(|why| unreadable(&what, why))?;
        if item.omits("comments") {
            let page =
                self.comment_page(connection, ledger, &item.iri, None, FIRST_COMMENTS, until)?;
            item.omitted.retain(|part| part != "comments");
            item.comments = page.comments;
            item.comments_total = Some(page.total);
            item.older = page.next;
        }
        Ok(Some(item))
    }

    /// The item read immediately before a state change, without its comments where gonk can leave
    /// them out (ikigai-ledger 0.28.6), so that an item with many comments can still be closed,
    /// reopened, claimed or released. An older gonk is asked for the whole item, as before.
    fn read_to_write(
        &self,
        connection: &QuicResolver,
        iri: &str,
        until: Instant,
    ) -> Result<Answered, GonkError> {
        if self.pages_comments(connection, iri, until) {
            let without = vec![("comments", "none".to_string())];
            let answer = self.ask_or(
                connection,
                Verb::Source,
                iri,
                without,
                until,
                Doing::Item,
                refuses_comments,
            )?;
            if let Ok(answer) = answer {
                return Ok(answer);
            }
        }
        self.ask(connection, iri, Vec::new(), until, Doing::Item)
    }

    /// Whether `close`'s contract (its Meta) takes `if_claim_digest` (ikigai-ledger 0.28.6).
    /// Anything but a contract that names it is an older gonk, whose close is sent as before.
    fn closes_with_claim_digest(
        &self,
        connection: &QuicResolver,
        ledger: &str,
        until: Instant,
    ) -> bool {
        let iri = format!("urn:iki:ledger:{ledger}:close");
        let meta = self.ask_or(
            connection,
            Verb::Meta,
            &iri,
            Vec::new(),
            until,
            Doing::Item,
            |_| true,
        );
        let Ok(Ok(Answered::Json(json))) = meta else {
            return false;
        };
        let Ok(contract) = serde_json::from_slice::<Contract>(&json) else {
            return false;
        };
        contract.actions.iter().any(|action| {
            action.verb == "Sink"
                && action
                    .inputs
                    .iter()
                    .any(|input| input.name == "if_claim_digest")
        })
    }

    /// Whether the item's contract (its Meta) takes `comments` on a read, asked once for this
    /// connection. Every item of a gonk has the same contract, so this asks it of the release.
    /// Anything but a contract that names it is an older gonk, which is then asked for the whole
    /// item, as before.
    fn pages_comments(&self, connection: &QuicResolver, iri: &str, until: Instant) -> bool {
        let meta = self.ask_or(
            connection,
            Verb::Meta,
            iri,
            Vec::new(),
            until,
            Doing::Item,
            |_| true,
        );
        let Ok(Ok(Answered::Json(json))) = meta else {
            return false;
        };
        let Ok(contract) = serde_json::from_slice::<Contract>(&json) else {
            return false;
        };
        contract.actions.iter().any(|action| {
            action.verb == "Source" && action.inputs.iter().any(|input| input.name == "comments")
        })
    }

    /// One page of an item's comments, newest first in gonk's answer and oldest first here.
    fn comment_page(
        &self,
        connection: &QuicResolver,
        ledger: &str,
        item: &str,
        before: Option<String>,
        limit: usize,
        until: Instant,
    ) -> Result<CommentPage, GonkError> {
        let what = format!("gonk's comments in `{ledger}`");
        let mut args = vec![
            ("item", item.to_string()),
            ("limit", limit.clamp(1, MAX_COMMENTS).to_string()),
            ("max-bytes", COMMENT_BYTES.to_string()),
        ];
        if let Some(before) = before {
            args.push(("before", before));
        }
        let source = format!("urn:iki:ledger:{ledger}:comment");
        let Answered::Json(json) = self.ask(connection, &source, args, until, Doing::Comments)?
        else {
            return Err(GonkError::new(
                "gonk has no such issue now. Load the issue again.",
            ));
        };
        let page: CommentPageDocument = document(&what, &json)?;
        if page.ledger != ledger || page.item != item {
            return Err(unreadable(&what, "they are of another item"));
        }
        if page.comments.len() > limit.max(1) || page.comments.len() > page.total {
            return Err(unreadable(&what, "it is not the page that was asked for"));
        }
        let mut comments = page.comments;
        comments.reverse();
        Ok(CommentPage {
            comments,
            total: page.total,
            next: page.next,
        })
    }
}

/// gonk's refusal of a close whose claim digest no longer held (ikigai-ledger 0.28.6), as one
/// sentence: who claimed the item, and that nothing was closed. gonk says who holds it as
/// "is now held by NAME at epoch N" or "is now held by NAME, so nothing was written".
pub fn claim_changed(message: &str) -> String {
    let holder = message.split_once(" is now held by ").map(|(_, rest)| {
        let end = [" at epoch ", ", so nothing was written"]
            .iter()
            .filter_map(|mark| rest.find(mark))
            .min()
            .unwrap_or(rest.len());
        &rest[..end]
    });
    match holder {
        Some(holder) if !holder.trim().is_empty() => format!(
            "{} claimed this item just now, so nothing was closed.",
            crate::text::brief(holder)
        ),
        _ if message.contains("awaits its dispatcher") => {
            "This item was handed back to its dispatcher just now, so nothing was closed."
                .to_string()
        }
        _ => "Who holds this item changed just now, so nothing was closed. Load the issue again."
            .to_string(),
    }
}

/// How an older gonk refuses `comments=none` on an item: by the argument's name.
fn refuses_comments(e: &Error) -> bool {
    matches!(e, Error::InvalidArgument { name, .. } if name == "comments")
}

impl Comments for QuicGonk {
    fn comment(&self, ledger: &str, item: &str, text: &str) -> Result<(), Unwritten> {
        self.write(ledger, item, text)
    }
}

impl GonkState for QuicGonk {
    fn set_state(
        &self,
        ledger: &str,
        item: &str,
        state: State,
        viewer: &str,
    ) -> Result<(), Unwritten> {
        let until = Instant::now() + self.limit;
        let place = loop {
            match Arc::clone(&self.places).try_acquire_owned() {
                Ok(place) => break place,
                Err(_) if Instant::now() >= until => return Err(Unwritten::NotSent(self.silent())),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let sent = Arc::new(Mutex::new(Sent::No));
        let shared = Arc::clone(&sent);
        let (tell, told) = mpsc::channel();
        let (gonk, ledger, item, viewer) = (
            self.clone(),
            ledger.to_owned(),
            item.to_owned(),
            viewer.to_owned(),
        );
        std::thread::spawn(move || {
            let _place = place;
            let perform = || -> Result<(), Unwritten> {
                let cert = gonk
                    .files
                    .load()
                    .map_err(|e| Unwritten::NotSent(GonkError::new(e)))?;
                let principal = cert.principal();
                let connection = gonk
                    .connect_certificate(&cert)
                    .map_err(Unwritten::NotSent)?
                    .with_call_timeout(Some(left(until)));
                let result = gonk
                    .read_to_write(&connection, &item, until)
                    .map_err(Unwritten::NotSent)?;
                let Answered::Json(json) = result else {
                    return Err(Unwritten::Refused(GonkError::new(
                        "gonk has no such issue now, so nothing was written. Load the issue again.",
                    )));
                };
                let doc: ItemDocument =
                    document("gonk's item", &json).map_err(Unwritten::NotSent)?;
                if doc.ledger != ledger || doc.item.iri != item {
                    return Err(Unwritten::NotSent(unreadable(
                        "gonk's item",
                        "it is not the item asked for",
                    )));
                }
                let action = state_change(&doc.item, state, &viewer, &principal)
                    .map_err(Unwritten::Refused)?;
                let Some(action) = action else {
                    return Ok(());
                };
                let guards_claim = matches!(action, Action::Close(_))
                    && gonk.closes_with_claim_digest(&connection, &ledger, until);
                let request = gonk
                    .state_request(&ledger, &item, &doc.item, &action, guards_claim)
                    .map_err(Unwritten::NotSent)?;
                {
                    let mut sent = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if *sent == Sent::GaveUp || Instant::now() >= until {
                        return Err(Unwritten::NotSent(gonk.silent()));
                    }
                    *sent = Sent::Yes;
                }
                connection
                    .issue_streamed(request, &Capability::root(), &Default::default(), None)
                    .map(drop)
                    .map_err(|e| gonk.state_unwritten(&e, &ledger, &action))
            };
            let _ = tell.send(perform());
        });
        match told.recv_timeout(left(until)) {
            Ok(answer) => answer,
            Err(_) => {
                let mut sent = sent.lock().unwrap_or_else(PoisonError::into_inner);
                if *sent == Sent::Yes {
                    Err(Unwritten::Unknown(GonkError::new("The state change was sent and may have been written. Load the issue again before trying again.")))
                } else {
                    *sent = Sent::GaveUp;
                    Err(Unwritten::NotSent(self.silent()))
                }
            }
        }
    }
}

/// The digest a close or a reopen is guarded by.
fn digest_of(item: &Item) -> Result<&str, GonkError> {
    item.digest
        .as_deref()
        .ok_or_else(|| unreadable("gonk's item", "it has no digest"))
}

/// The claim digest a close is guarded by, on a gonk whose close takes one.
fn claim_digest_of(item: &Item) -> Result<&str, GonkError> {
    item.claim_digest
        .as_deref()
        .ok_or_else(|| unreadable("gonk's item", "it has no claim digest"))
}

/// `items` in gonk's own terms (ikigai-ledger 0.28.1, `endpoints.rs`, `filter_inputs`). The text of
/// an item and who wrote each part are never asked for.
fn arguments(ask: &Ask) -> Vec<Arg> {
    let mut arguments = vec![
        (
            "status",
            match ask.status {
                Some(Status::Open) => "open",
                Some(Status::Closed) => "closed",
                None => "all",
            }
            .to_string(),
        ),
        (
            "sort",
            match ask.sort {
                Sort::Created => "-created",
                Sort::Modified => "-modified",
            }
            .to_string(),
        ),
        ("limit", ask.limit.to_string()),
        ("offset", ask.offset.to_string()),
        ("omit", "body,attribution".to_string()),
        ("comments", "none".to_string()),
    ];
    if let Some(holder) = &ask.holder {
        arguments.push(("holder", holder.clone()));
    }
    if !ask.labels.is_empty() {
        arguments.push(("labels", ask.labels.join(",")));
    }
    if let Some(text) = &ask.text {
        arguments.push(("text", text.clone()));
        arguments.push(("match", "title,body".to_string()));
    }
    arguments
}

/// Whether an item is one of this ledger's, with a number an issue key can have.
fn belongs(item: &Item, ledger: &str) -> Result<(), &'static str> {
    let id = item
        .iri
        .strip_prefix("urn:iki:ledger:")
        .and_then(|rest| rest.strip_prefix(ledger))
        .and_then(|rest| rest.strip_prefix(":item:"));
    if id.is_none_or(str::is_empty) {
        return Err("it has an item of another ledger");
    }
    if !(1..=MAX_NUMBER).contains(&item.number) {
        return Err("it has an item with an impossible number");
    }
    Ok(())
}
