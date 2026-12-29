//! What the door refuses, each asked over HTTP of the real server on a free port.

mod common;

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::{connect, Adapter, Call, FakeGonk, Reply};
use ikigai_t3_adapter::door::MAX_CONNECTIONS;
use ikigai_t3_adapter::key::LIFETIME;
use jiff::{SignedDuration, Timestamp};

const WRONG_KEY: &str =
    "The key is missing or wrong. Run `ikigai-t3-adapter key new` and paste the \
                         new key into T3's Linear key field.";
const NOT_FOR_PAGES: &str = "This adapter does not answer web pages, only T3 Code's server.";

fn adapter() -> Adapter {
    Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]))
}

fn served(reply: Reply) {
    assert_eq!(reply.status, 200);
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    assert_eq!(reply.body["data"]["teams"]["nodes"][0]["key"], "MYAPP");
}

fn refused(reply: Reply, status: u16, sentence: &str) {
    assert_eq!(
        (reply.status, reply.refusal()),
        (status, sentence),
        "{reply:?}"
    );
    let headers = reply.headers.iter();
    let cors: Vec<_> = headers
        .filter(|(n, _)| n.starts_with("access-control-"))
        .collect();
    assert!(cors.is_empty(), "{cors:?}");
}

#[test]
fn exactly_what_nodes_fetch_sends_is_served() {
    let adapter = adapter();
    served(adapter.call().send());
    let localhost = format!("localhost:{}", adapter.port);
    served(adapter.call().with("host", &localhost).send());
    let charset = "application/json; charset=utf-8";
    served(adapter.call().with("content-type", charset).send());
}

#[test]
fn another_host_name_is_421() {
    let adapter = adapter();
    let port = adapter.port;
    let sentence = format!("This adapter answers only as 127.0.0.1:{port} or localhost:{port}.");
    for host in [
        format!("evil.example:{port}"),
        format!("127.0.0.1.evil.example:{port}"),
        "127.0.0.1".to_string(),
        "localhost:1".to_string(),
        String::new(),
    ] {
        refused(adapter.call().with("host", &host).send(), 421, &sentence);
    }
    refused(adapter.call().without("host").send(), 421, &sentence);
    refused(
        adapter.call().and("host", "evil.example").send(),
        421,
        &sentence,
    );
    let line = "POST http://evil.example/graphql HTTP/1.1";
    refused(adapter.call().line(line).send(), 421, &sentence);
}

#[test]
fn a_web_page_is_403_even_with_the_key() {
    let adapter = adapter();
    let own = format!("http://127.0.0.1:{}", adapter.port);
    for (name, value) in [
        ("origin", "https://evil.example"),
        ("origin", "null"),
        ("origin", own.as_str()),
        ("sec-fetch-site", "cross-site"),
        ("sec-fetch-site", "none"),
        ("cookie", "a=b"),
    ] {
        refused(adapter.call().and(name, value).send(), 403, NOT_FOR_PAGES);
    }
}

#[test]
fn a_preflight_gets_405_and_no_permission() {
    let adapter = adapter();
    let post_only = "This adapter answers POST and no other method.";
    let call = adapter.call().body("");
    let reply = call.clone().line("OPTIONS /graphql HTTP/1.1").send();
    assert_eq!(reply.header("allow"), Some("POST"));
    refused(reply, 405, post_only);
    let get = "GET /graphql?query=%7Bviewer%7Bid%7D%7D HTTP/1.1";
    refused(call.clone().line(get).send(), 405, post_only);
    refused(call.line("PUT /graphql HTTP/1.1").send(), 405, post_only);
}

#[test]
fn only_json_at_one_path_is_read() {
    let adapter = adapter();
    let json_only = "This adapter reads application/json and no other content type.";
    for kind in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "application/jsonp",
        "text/plain; a=application/json",
        "",
    ] {
        let reply = adapter.call().with("content-type", kind).send();
        refused(reply, 415, json_only);
    }
    refused(
        adapter.call().without("content-type").send(),
        415,
        json_only,
    );
    refused(
        adapter.call().line("POST / HTTP/1.1").send(),
        404,
        "This adapter answers at /graphql and nowhere else.",
    );
}

#[test]
fn a_missing_or_wrong_key_is_401() {
    let adapter = adapter();
    let mut near = adapter.key.clone();
    near.pop();
    let bearer = format!("Bearer {}", adapter.key);
    let lower = adapter.key.to_lowercase();
    refused(
        adapter.call().without("authorization").send(),
        401,
        WRONG_KEY,
    );
    for wrong in ["", "x", &near, &bearer, &lower] {
        let reply = adapter.call().with("authorization", wrong).send();
        refused(reply, 401, WRONG_KEY);
    }
    let twice = adapter.call().and("authorization", &adapter.key).send();
    refused(twice, 401, WRONG_KEY);
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_new_key_works_at_once_and_the_old_one_stops() {
    let adapter = adapter();
    served(adapter.call().send());
    let new = adapter.keys.replace(Timestamp::now()).unwrap().key;
    refused(adapter.call().send(), 401, WRONG_KEY);
    served(adapter.call().with("authorization", &new).send());
}

#[test]
fn an_expired_key_is_200_with_a_sentence_and_no_data() {
    let made = Timestamp::now() - LIFETIME - SignedDuration::from_secs(1);
    let adapter = Adapter::start_with_key_made_at(FakeGonk::with(&[]), made);
    let reply = adapter.call().send();
    assert!(reply.body.get("data").is_none(), "{}", reply.body);
    let day = (made + LIFETIME).strftime("%Y-%m-%d");
    let sentence = format!(
        "This adapter's key expired on {day}. Run `ikigai-t3-adapter key new` and paste the new \
         key into T3's Linear key field."
    );
    refused(reply, 200, &sentence);
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
    // A wrong key learns nothing about the right one.
    refused(
        adapter.call().with("authorization", "x").send(),
        401,
        WRONG_KEY,
    );
}

#[test]
fn a_key_file_that_is_gone_is_not_called_a_wrong_key() {
    let adapter = adapter();
    std::fs::remove_file(adapter.keys.path()).unwrap();
    let sentence = "There is no key yet. Run `ikigai-t3-adapter key new`.";
    refused(adapter.call().send(), 503, sentence);
}

#[test]
fn a_key_file_that_cannot_be_read_just_now_does_not_send_anyone_to_replace_it() {
    let adapter = adapter();
    let path = adapter.keys.path();
    std::fs::remove_file(path).unwrap();
    std::fs::create_dir(path).unwrap();
    let reply = adapter.call().send();
    assert_eq!(reply.status, 503);
    let says = format!(
        "The key file {} could not be read just now: ",
        path.display()
    );
    assert!(reply.refusal().starts_with(&says), "{}", reply.refusal());
    assert!(reply
        .refusal()
        .ends_with(". Your key may still be good, so try again."));
}

/// Connections that say nothing need no key, so any program on the machine can open them.
#[test]
fn a_full_door_says_so_and_still_answers_who_is_inside() {
    let adapter = adapter();
    let good = adapter.call().with_length();
    let mut inside = connect(adapter.port);
    served(good.send_on(&mut inside));
    let silent = |count| -> Vec<TcpStream> { (0..count).map(|_| connect(adapter.port)).collect() };

    let filling = silent(MAX_CONNECTIONS - 1);
    let full = "This adapter has 64 connections open, the most it serves at once. Try again in a \
                moment.";
    let mut next = connect(adapter.port);
    let reply = good.send_on(&mut next);
    assert_eq!(reply.header("connection"), Some("close"));
    refused(reply, 503, full);
    assert_eq!(next.read(&mut [0]).unwrap(), 0, "and hangs up");
    served(good.send_on(&mut inside));

    // Many more: those past the ones being told are closed at once, and those being told soon are.
    // The newest is looked at first, and each is timed from when it was opened, because a busy
    // machine may need a while to open them all.
    let started = Instant::now();
    let mut more: Vec<_> = (0..300)
        .map(|_| (Instant::now(), connect(adapter.port)))
        .collect();
    let closed = |stream: &mut TcpStream| match stream.read(&mut [0]) {
        Ok(0) => true,
        Err(e) if e.kind() == ErrorKind::ConnectionReset => true,
        other => panic!("{other:?}"),
    };
    let at_once = |(opened, stream): &mut (Instant, TcpStream)| {
        closed(stream) && opened.elapsed() < Duration::from_millis(500)
    };
    assert!(more.iter_mut().rev().any(at_once));
    served(good.send_on(&mut inside));
    // Told in turn, a second for each 32, they would take nine.
    assert!(more.iter_mut().all(|(_, stream)| closed(stream)));
    assert!(started.elapsed() < Duration::from_secs(5));

    // When they leave, there is room.
    drop(filling);
    let left = Instant::now();
    while good.clone().send().status == 503 {
        assert!(left.elapsed() < Duration::from_secs(5));
    }
    served(good.send());
}

/// The second to send a request in is for all of it: headers and body do not get one each.
#[test]
fn a_full_door_waits_one_second_for_a_slow_request() {
    let adapter = adapter();
    let _filling: Vec<TcpStream> = (0..MAX_CONNECTIONS)
        .map(|_| connect(adapter.port))
        .collect();
    let started = Instant::now();
    let mut slow = connect(adapter.port);
    slow.write_all(b"POST /graphql HTTP/1.1\r\nhost: localhost\r\n")
        .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    slow.write_all(b"content-length: 9\r\n\r\nhalf").unwrap();
    let mut start = [0; 12];
    slow.read_exact(&mut start).unwrap();
    assert_eq!(&start, b"HTTP/1.1 503");
    let took = started.elapsed();
    assert!(took > Duration::from_millis(900), "{took:?}");
    assert!(took < Duration::from_millis(1650), "{took:?}");
}

#[test]
fn a_body_over_64_kib_is_413() {
    let adapter = adapter();
    let too_large = "The request is larger than 64 KiB, the most this adapter reads, so nothing \
                     in it was read or written. A comment must fit in that, with the rest of T3's \
                     request.";
    let padded = |length: usize| {
        let body = r#"{"query":"query T3Viewer{viewer{id}}","extensions":{"a":""#;
        let close = r#""}}"#;
        let pad = "x".repeat(length - body.len() - close.len());
        format!("{body}{pad}{close}")
    };
    let largest = adapter.call().body(padded(64 * 1024)).send();
    assert_eq!(largest.body["data"]["viewer"]["id"], "author:robin");
    let larger = padded(64 * 1024 + 1);
    let call = adapter.call().body(larger.clone());
    refused(call.clone().send(), 413, too_large);
    // The same body with no length declared.
    let chunked = format!("{:x}\r\n{larger}\r\n0\r\n\r\n", larger.len());
    let reply = call
        .and("transfer-encoding", "chunked")
        .body(chunked)
        .send_without_length();
    refused(reply, 413, too_large);
}

#[test]
fn the_checks_run_in_order_and_the_key_comes_before_the_body() {
    let adapter = adapter();
    let status = |call: Call| call.send().status;
    let all_wrong = adapter
        .call()
        .body(vec![b'x'; 70_000])
        .with("authorization", "x")
        .with("content-type", "text/plain")
        .and("origin", "https://evil.example")
        .with("host", "evil.example")
        .line("GET / HTTP/1.1");
    let host = format!("127.0.0.1:{}", adapter.port);
    assert_eq!(status(all_wrong.clone()), 421);
    let call = all_wrong.with("host", &host);
    assert_eq!(status(call.clone()), 403);
    let call = call.without("origin");
    assert_eq!(status(call.clone()), 405);
    let call = call.line("POST / HTTP/1.1");
    assert_eq!(status(call.clone()), 404);
    let call = call.line("POST /graphql HTTP/1.1");
    assert_eq!(status(call.clone()), 415);
    let call = call.with("content-type", "application/json");
    assert_eq!(status(call.clone()), 401);
    let call = call.with("authorization", &adapter.key);
    assert_eq!(status(call), 413);
}

#[test]
fn a_body_that_is_not_a_graphql_request_is_400() {
    let adapter = adapter();
    for body in [
        "",
        "{",
        "[]",
        "[\"{viewer{id}}\"]",
        "[{\"query\":\"{viewer{id}}\"}]",
        "\"x\"",
    ] {
        refused(
            adapter.call().body(body).send(),
            400,
            "The request is not a GraphQL request in JSON.",
        );
    }
}

#[test]
fn a_query_deeper_than_15_is_refused_in_a_sentence() {
    let adapter = adapter();
    let deep = format!("{}a{}", "{a".repeat(15) + "{", "}".repeat(16));
    refused(
        adapter.call().query(&deep).send(),
        200,
        "The query nests 16 levels deep, and this adapter answers at most 15.",
    );
}

#[test]
fn fragments_that_multiply_are_refused_before_they_are_followed() {
    let adapter = adapter();
    let mut query = "{viewer{...F0}}".to_string();
    for n in 0..28 {
        let next = format!("...F{} ", n + 1).repeat(8);
        query += &format!("fragment F{n} on User{{{next}}}");
    }
    query += "fragment F28 on User{id}";
    let started = Instant::now();
    refused(
        adapter.call().query(&query).send(),
        200,
        "The query asks for more than 2000 fields once its fragments are written out.",
    );
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn a_query_that_is_not_graphql_is_refused_in_one_plain_line() {
    refused(
        adapter().call().query("{viewer{id}\n  !").send(),
        200,
        "The query is not valid GraphQL at line 2, column 3.",
    );
}

#[test]
fn the_schema_is_not_for_browsing() {
    let reply = adapter()
        .call()
        .query("query T3Viewer{__schema{types{name}}}")
        .send();
    assert!(reply.body["data"]["__schema"].is_null(), "{}", reply.body);
}

#[test]
fn the_door_is_closed_on_every_other_address() {
    let adapter = adapter();
    // Connecting a UDP socket sends nothing. It only asks which address this machine would use.
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket
        .connect("192.0.2.1:9")
        .expect("this test needs a network address besides 127.0.0.1");
    let outside = socket.local_addr().unwrap().ip();
    assert!(!outside.is_loopback() && !outside.is_unspecified());
    assert!(TcpStream::connect(("127.0.0.1", adapter.port)).is_ok());
    assert!(TcpStream::connect((outside, adapter.port)).is_err());
}

/// A comment the door refuses reaches gonk not at all, and one it lets in is written once.
#[test]
fn a_comment_the_door_refuses_is_never_written() {
    let adapter = Adapter::start(FakeGonk::holding(vec![common::item(12, "Twelve")]));
    let comment = |text: &str| {
        let input = serde_json::json!({
            "input": { "issueId": "urn:iki:ledger:my-app:item:01test12", "body": text },
        });
        adapter.call().graphql("T3CommentCreate", input)
    };
    let port = adapter.port;
    let statuses = [
        comment("no key").without("authorization").send().status,
        comment("wrong key")
            .with("authorization", "x")
            .send()
            .status,
        comment("a page")
            .and("origin", "http://evil.example")
            .send()
            .status,
        comment("another host")
            .with("host", &format!("evil.example:{port}"))
            .send()
            .status,
        comment(&"x".repeat(64 * 1024)).send().status,
    ];
    assert_eq!(statuses, [401, 401, 403, 421, 413]);
    assert_eq!(adapter.gonk.written(), []);
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);

    let reply = comment("Let in.").send();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body["data"]["commentCreate"]["success"], true);
    assert_eq!(adapter.gonk.written().len(), 1);
}
