//! The connection to gonk: QUIC, with a client certificate that gonk enrolled for this program.
//!
//! gonk decides what the certificate may read. This program never uses the owner's socket, which
//! would carry the owner's whole authority, and it asks for nothing but reads.

use std::fmt::Display;
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ikigai_core::{ArgRef, Capability, Error, Iri, Representation, Request, Verb};
use ikigai_quic::{Identity, QuicResolver};
use serde::Deserialize;

use crate::gonk::{GonkError, Inventory};
use crate::text::brief;

/// How long one read of gonk may take, connecting included. T3 v0.1.17 sets no limit of its own
/// on a call (`LinearApi.ts`, lines 245 to 263), so the first to give up there is Node's `fetch`,
/// after 300 seconds without an answer.
pub const READ_LIMIT: Duration = Duration::from_secs(10);

/// The part of [`READ_LIMIT`] a connection kept from an earlier read gets before a new one is
/// tried.
const KEPT_SHARE: u32 = 4;

/// The largest answer read. A ledger takes about 200 bytes of it, and T3 shows 250.
pub const MAX_ANSWER: usize = 1024 * 1024;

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

/// gonk over QUIC. It connects at the first read and keeps the connection, which finds a restarted
/// gonk by itself. After a failure the next read starts over, certificates included, so a new
/// certificate needs no restart here.
pub struct QuicGonk {
    address: SocketAddr,
    files: CertificateFiles,
    limit: Duration,
    connection: Mutex<Option<Arc<QuicResolver>>>,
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
            connection: Mutex::default(),
        }
    }

    /// Reads one resource as JSON. This is the only place a request to gonk is made, and it is a
    /// read.
    fn source(&self, iri: &str) -> Result<Vec<u8>, GonkError> {
        let until = Instant::now() + self.limit;
        let iri = Iri::parse(iri).map_err(|e| self.answered(&e))?;
        let request = Request::new(Verb::Source, iri)
            .with_arg("as", ArgRef::Inline(b"application/json".to_vec()));
        let kept = self.kept().clone();
        if let Some(kept) = kept {
            // A gonk that was killed and started again never closed this connection, and the new
            // one does not know it. So silence here is worth one more try on a new connection.
            let answer = self.ask(&kept, request.clone(), self.limit / KEPT_SHARE);
            if !matches!(answer, Err(Error::Timeout(_) | Error::Unavailable(_))) {
                return self.read(answer);
            }
        }
        let new = self.connect()?;
        let left = until.saturating_duration_since(Instant::now());
        self.read(self.ask(&new, request, left))
    }

    /// Asks once, and drops a connection that failed.
    fn ask(
        &self,
        connection: &Arc<QuicResolver>,
        request: Request,
        limit: Duration,
    ) -> Result<Representation, Error> {
        // Asking with every authority is asking with what gonk granted the certificate: gonk
        // answers under the narrower of the two.
        let answer = connection.issue_as_within(request, &Capability::root(), limit);
        if answer.is_err() {
            self.forget(connection);
        }
        answer.map(|(answer, _)| answer)
    }

    fn read(&self, answer: Result<Representation, Error>) -> Result<Vec<u8>, GonkError> {
        match answer {
            Ok(answer) if answer.bytes.len() > MAX_ANSWER => Err(GonkError(format!(
                "gonk's answer is larger than {} KiB, the most this adapter reads.",
                MAX_ANSWER / 1024
            ))),
            Ok(answer) => Ok(answer.bytes),
            Err(e) => Err(self.failed(&e)),
        }
    }

    /// A new connection, which is kept. No lock is held meanwhile, so that a gonk that does not
    /// answer keeps each read waiting once and not in turn.
    fn connect(&self) -> Result<Arc<QuicResolver>, GonkError> {
        let with = self.files.load().map_err(GonkError)?;
        let made =
            ikigai_quic::connect_with(self.address, &with.identity, &with.server, self.limit)
                .map_err(|e| match e.kind() {
                    std::io::ErrorKind::TimedOut => self.silent(),
                    std::io::ErrorKind::PermissionDenied => self.refused(&e),
                    _ => self.unreachable(&e),
                })?;
        let made = Arc::new(made);
        *self.kept() = Some(Arc::clone(&made));
        Ok(made)
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Arc<QuicResolver>>> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Drops a connection that failed, unless another read has replaced it.
    fn forget(&self, failed: &Arc<QuicResolver>) {
        let mut kept = self.kept();
        if kept.as_ref().is_some_and(|kept| Arc::ptr_eq(kept, failed)) {
            *kept = None;
        }
    }

    fn failed(&self, e: &Error) -> GonkError {
        match e {
            Error::Timeout(_) => self.silent(),
            Error::Denied(_) => self.refused(e),
            Error::Unavailable(_) => self.unreachable(e),
            _ => self.answered(e),
        }
    }

    fn silent(&self) -> GonkError {
        GonkError(format!(
            "gonk did not answer at {}. Check that it is running there, then try again.",
            self.address
        ))
    }

    fn unreachable(&self, e: &dyn Display) -> GonkError {
        GonkError(format!(
            "gonk could not be reached at {}: {}. Check that it is running there, and that it was \
             restarted after `ikigai-gonk client add`.",
            self.address,
            reason(e)
        ))
    }

    fn refused(&self, e: &dyn Display) -> GonkError {
        GonkError(format!(
            "gonk at {} refused this adapter: {}. On gonk's machine, `ikigai-gonk client list` \
             shows what its certificate may read.",
            self.address,
            reason(e)
        ))
    }

    fn answered(&self, e: &dyn Display) -> GonkError {
        GonkError(format!(
            "gonk at {} answered with an error: {}.",
            self.address,
            reason(e)
        ))
    }
}

/// Somebody else's sentence, to stand inside one of ours.
fn reason(e: &dyn Display) -> String {
    brief(e.to_string().trim_end_matches('.'))
}

/// gonk's list of ledgers, as much of it as this program uses. `ikigai_ledger::json` has the whole
/// type; it is not used for the reason `codes::is_ledger_name` gives.
#[derive(Deserialize)]
struct LedgersDocument {
    schema: u32,
    ledgers: Vec<Ledger>,
}

#[derive(Deserialize)]
struct Ledger {
    name: String,
}

impl Inventory for QuicGonk {
    fn names(&self) -> Result<Vec<String>, GonkError> {
        let answer = self.source("urn:iki:ledger:ledgers")?;
        let unreadable = |why: String| {
            GonkError(format!(
                "gonk's list of ledgers cannot be read: {why}. This version of ikigai-t3-adapter \
                 may be too old for that gonk."
            ))
        };
        let list: LedgersDocument =
            serde_json::from_slice(&answer).map_err(|e| unreadable(reason(&e)))?;
        if list.schema != SCHEMA {
            return Err(unreadable(format!("it is in format {}", list.schema)));
        }
        Ok(list.ledgers.into_iter().map(|ledger| ledger.name).collect())
    }
}
