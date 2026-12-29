//! The local door: HTTP on 127.0.0.1, for T3's server and nothing else.
//!
//! Every process on the machine can reach a loopback port, and so can a web page through the
//! browser. A request therefore passes these checks in order, and the first that fails answers:
//! the host name, signs of a browser, the method, the path, the content type, the key, the size,
//! and the document's bounds. The body is not read until the key is good.
//!
//! Every refusal has the shape of a GraphQL error, because T3 shows that message to the person.
//! T3 shows 401 and 403 as "Linear rejected the API key" whatever the message says, so anything a
//! person must read to recover is not one of those.

use std::convert::Infallible;
use std::io::{self, ErrorKind, Write};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_graphql::parser::types::DocumentOperations;
use async_graphql::Request as GraphQlRequest;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::http::request::Parts;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use jiff::Timestamp;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

use crate::document;
use crate::drift;
use crate::key::{day, KeyFile, Verdict};
use crate::operations;
use crate::reads::{too_large, MAX_REPLY};
use crate::schema::{answer, AdapterSchema};
use crate::text::log;

/// The one path that answers.
pub const PATH: &str = "/graphql";

/// The largest body read.
pub const MAX_BODY: usize = 64 * 1024;

/// How long a request may take to arrive.
const PATIENCE: Duration = Duration::from_secs(10);

/// The most connections served at once. macOS gives a program 256 open files unless told
/// otherwise, and each connection is one. This leaves most of them for the key file and gonk, so
/// connections that say nothing cannot stop a request that is already here. T3's server needs one
/// for each request it makes at the same time.
pub const MAX_CONNECTIONS: usize = 64;

/// The most further connections being told that the door is full. One past these is closed without
/// an answer.
pub const MAX_TURNED_AWAY: usize = 32;

/// How long a connection being turned away has to send its request, headers and body together.
const TURNING_AWAY: Duration = Duration::from_secs(1);

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// An open listener on this machine's loopback address.
pub struct Door {
    listener: TcpListener,
    port: u16,
}

impl Door {
    /// Opens the door on 127.0.0.1. It takes a port and no address, so there is no way to ask for
    /// another one. Port 0 takes any free port.
    pub async fn open(port: u16) -> Result<Door, String> {
        let refused = |e: std::io::Error| format!("127.0.0.1:{port} could not be opened: {e}.");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(refused)?;
        let port = listener.local_addr().map_err(refused)?.port();
        Ok(Door { listener, port })
    }

    /// The address to give T3 as `T3CODE_LINEAR_API_URL`.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}{PATH}", self.port)
    }

    /// Answers requests until the process ends.
    pub async fn serve(self, schema: AdapterSchema, keys: KeyFile) {
        let desk = Arc::new(Desk {
            port: self.port,
            schema,
            keys,
        });
        let served = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let turned_away = Arc::new(Semaphore::new(MAX_TURNED_AWAY));
        let mut trouble = Spell::default();
        loop {
            let stream = match self.listener.accept().await {
                Ok((stream, _)) => stream,
                Err(e) => {
                    // Out of open files, most likely: wait for some to close.
                    if trouble.starts(Instant::now()) {
                        log(&format!(
                            "A connection could not be accepted: {e}. This is said once, until a \
                             minute passes without it."
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            if let Ok(place) = Arc::clone(&served).try_acquire_owned() {
                let desk = Arc::clone(&desk);
                tokio::spawn(async move {
                    desk.serve(stream).await;
                    drop(place);
                });
            } else if let Ok(place) = Arc::clone(&turned_away).try_acquire_owned() {
                tokio::spawn(async move {
                    turn_away(stream).await;
                    drop(place);
                });
            }
        }
    }
}

/// Something that keeps failing, so that it is logged once and not each time.
#[derive(Default)]
struct Spell {
    last: Option<Instant>,
}

impl Spell {
    /// Notes a failure, and says whether it is the first for a minute.
    fn starts(&mut self, now: Instant) -> bool {
        let last = self.last.replace(now);
        last.is_none_or(|last| now.duration_since(last) >= Duration::from_secs(60))
    }
}

/// Answers one request with the reason there is no place for it, and hangs up. The request is read
/// first, because a client may not read an answer that comes before it has asked.
async fn turn_away(stream: TcpStream) {
    let until = tokio::time::Instant::now() + TURNING_AWAY;
    let service = service_fn(|request: Request<Incoming>| async move {
        // Its body too: closing on what was not read resets the connection, and the client may lose
        // the answer.
        let body = Limited::new(request.into_body(), MAX_BODY).collect();
        let _ = tokio::time::timeout_at(until, body).await;
        Ok::<_, Infallible>(refuse(Refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "This adapter has {MAX_CONNECTIONS} connections open, the most it serves at once. \
                 Try again in a moment."
            ),
        )))
    });
    let _ = http1::Builder::new()
        .keep_alive(false)
        .timer(TokioTimer::new())
        .header_read_timeout(TURNING_AWAY)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// A request turned away: a status, and a sentence for a person.
struct Refusal(StatusCode, String);

/// What a connection needs to answer a request.
struct Desk {
    port: u16,
    schema: AdapterSchema,
    keys: KeyFile,
}

impl Desk {
    async fn serve(self: Arc<Self>, stream: TcpStream) {
        let service = service_fn(|request| {
            let desk = Arc::clone(&self);
            async move { Ok::<_, Infallible>(desk.reply(request).await) }
        });
        // An error here is a client that went away or did not speak HTTP.
        let _ = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(PATIENCE)
            .serve_connection(TokioIo::new(stream), service)
            .await;
    }

    async fn reply(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        match self.admit(request).await {
            Ok(request) => {
                let mut answer = answer(&self.schema, request).await;
                // The library keeps the root fields that worked and leaves the failed one out.
                // Every field T3 asks for is needed, so half an answer would only fail to decode
                // there, and hide the sentence that says why.
                if !answer.errors.is_empty() {
                    answer.data = async_graphql::Value::Null;
                }
                let mut body = Written::default();
                match serde_json::to_writer(&mut body, &answer) {
                    Ok(()) => json(StatusCode::OK, body.0),
                    Err(e) if e.is_io() => refuse(Refusal(StatusCode::OK, too_large())),
                    Err(_) => refuse(Refusal(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "The answer could not be written as JSON.".to_string(),
                    )),
                }
            }
            Err(refusal) => refuse(refusal),
        }
    }

    async fn admit(&self, request: Request<Incoming>) -> Result<GraphQlRequest, Refusal> {
        let (head, body) = request.into_parts();
        self.check_host(&head)?;
        check_not_a_browser(&head.headers)?;
        check_call(&head)?;
        self.check_key(&head.headers)?;
        let body = read(body).await?;
        // An object first: serde also reads a struct from a list, which no GraphQL client sends.
        let mut request = serde_json::from_slice::<serde_json::Map<_, _>>(&body)
            .and_then(|object| serde_json::from_value::<GraphQlRequest>(object.into()))
            .map_err(|_| {
                Refusal(
                    StatusCode::BAD_REQUEST,
                    "The request is not a GraphQL request in JSON.".to_string(),
                )
            })?;
        let document = document::parse(&request.query, &request.variables)
            .and_then(|document| operations::check(&document).map(|()| document))
            .inspect(drift::notice)
            .map_err(|why| Refusal(StatusCode::OK, why))?;
        // The log names the operation a read of gonk was for, and a request with one operation
        // need not name it outside the document.
        if let (None, DocumentOperations::Multiple(operations)) =
            (&request.operation_name, &document.operations)
        {
            if operations.len() == 1 {
                request.operation_name = operations.keys().next().map(|name| name.to_string());
            }
        }
        request.set_parsed_query(document);
        Ok(request)
    }

    /// Defeats DNS rebinding, where a web page's own name is made to resolve to 127.0.0.1.
    fn check_host(&self, head: &Parts) -> Result<(), Refusal> {
        let ours = |name: &str| {
            [
                format!("127.0.0.1:{}", self.port),
                format!("localhost:{}", self.port),
            ]
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
        };
        let host = only(&head.headers, header::HOST).and_then(|v| v.to_str().ok());
        // A request line may name a host too, and it would win over the header.
        let target = head.uri.authority().map(|a| a.as_str());
        if host.is_some_and(ours) && target.is_none_or(ours) {
            return Ok(());
        }
        Err(Refusal(
            StatusCode::MISDIRECTED_REQUEST,
            format!(
                "This adapter answers only as 127.0.0.1:{0} or localhost:{0}.",
                self.port
            ),
        ))
    }

    fn check_key(&self, headers: &HeaderMap) -> Result<(), Refusal> {
        let wrong = || {
            Refusal(
                StatusCode::UNAUTHORIZED,
                "The key is missing or wrong. Run `ikigai-t3-adapter key new` and paste the new \
                 key into T3's Linear key field."
                    .to_string(),
            )
        };
        // T3 sends the key bare, with no `Bearer`.
        let presented = only(headers, header::AUTHORIZATION).ok_or_else(wrong)?;
        // One short local file, so it is read on this worker.
        match self.keys.check(presented.as_bytes(), Timestamp::now()) {
            Ok(Verdict::Good) => Ok(()),
            Ok(Verdict::Wrong) => Err(wrong()),
            Ok(Verdict::Expired(at)) => Err(Refusal(
                StatusCode::OK,
                format!(
                    "This adapter's key expired on {}. Run `ikigai-t3-adapter key new` and paste \
                     the new key into T3's Linear key field.",
                    day(at)
                ),
            )),
            Err(why) => Err(Refusal(StatusCode::SERVICE_UNAVAILABLE, why)),
        }
    }
}

/// A browser sends `Sec-Fetch-Site` with every request and `Origin` with every cross-origin POST.
/// `Sec-Fetch-Mode` alone is no sign of one: Node's `fetch`, which T3's server uses, sends it.
fn check_not_a_browser(headers: &HeaderMap) -> Result<(), Refusal> {
    let signs = [header::ORIGIN, SEC_FETCH_SITE, header::COOKIE];
    if signs.iter().any(|sign| headers.contains_key(sign)) {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "This adapter does not answer web pages, only T3 Code's server.".to_string(),
        ));
    }
    Ok(())
}

fn check_call(head: &Parts) -> Result<(), Refusal> {
    if head.method != Method::POST {
        return Err(Refusal(
            StatusCode::METHOD_NOT_ALLOWED,
            "This adapter answers POST and no other method.".to_string(),
        ));
    }
    if head.uri.path() != PATH {
        return Err(Refusal(
            StatusCode::NOT_FOUND,
            format!("This adapter answers at {PATH} and nowhere else."),
        ));
    }
    let is_json = only(&head.headers, header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<mime::Mime>().ok())
        .is_some_and(|m| m.essence_str() == mime::APPLICATION_JSON.essence_str());
    if !is_json {
        return Err(Refusal(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "This adapter reads application/json and no other content type.".to_string(),
        ));
    }
    Ok(())
}

/// A header's value when it was sent exactly once.
fn only(headers: &HeaderMap, name: HeaderName) -> Option<&HeaderValue> {
    let mut values = headers.get_all(name).iter();
    values.next().filter(|_| values.next().is_none())
}

async fn read(body: Incoming) -> Result<Bytes, Refusal> {
    let too_large = || {
        Refusal(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "The request is larger than {} KiB, the most this adapter reads, so nothing in it \
                 was read or written. A comment must fit in that, with the rest of T3's request.",
                MAX_BODY / 1024
            ),
        )
    };
    if body.size_hint().lower() > MAX_BODY as u64 {
        return Err(too_large());
    }
    let collected = tokio::time::timeout(PATIENCE, Limited::new(body, MAX_BODY).collect()).await;
    match collected {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(e)) if e.is::<LengthLimitError>() => Err(too_large()),
        Ok(Err(_)) => Err(Refusal(
            StatusCode::BAD_REQUEST,
            "The request ended before all of it arrived.".to_string(),
        )),
        Err(_) => Err(Refusal(
            StatusCode::REQUEST_TIMEOUT,
            format!(
                "The request took longer than {} seconds to arrive.",
                PATIENCE.as_secs()
            ),
        )),
    }
}

fn refuse(Refusal(status, sentence): Refusal) -> Response<Full<Bytes>> {
    let body = serde_json::json!({ "errors": [{ "message": sentence }] });
    let mut response = json(status, body.to_string().into_bytes());
    if status == StatusCode::METHOD_NOT_ALLOWED {
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
    }
    response
}

/// An answer as it is written, which fails at the byte that is too many.
#[derive(Default)]
struct Written(Vec<u8>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len() + bytes.len() > MAX_REPLY {
            return Err(ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// No answer ever carries an `Access-Control-*` header, so a browser's preflight fails.
fn json(status: StatusCode, body: Vec<u8>) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_that_repeats_is_one_spell_until_a_quiet_minute() {
        let mut spell = Spell::default();
        let start = Instant::now();
        let told: Vec<bool> = [0, 1, 40, 80, 139, 199, 200]
            .map(|second| spell.starts(start + Duration::from_secs(second)))
            .to_vec();
        assert_eq!(told, [true, false, false, false, false, true, false]);
    }
}
