//! What the labels of a large ledger cost to read. gonk has no list of labels, so the adapter reads
//! the items that changed last and collects theirs. This measures it; it checks no limit.
//!
//! ```sh
//! cargo test --release --test cost -- --ignored --nocapture
//! ```
//!
//! It needs the released `ikigai-gonk`, as `real_gonk.rs` does.

mod common;

use std::time::{Duration, Instant};

use common::program::Serving;
use common::real_gonk::{Client, Gonk};
use ikigai_core::Verb;
use serde_json::{json, Value};

const ITEMS: usize = 5_000;
const TIMES: usize = 25;

#[test]
#[ignore = "files 5,000 items in a real gonk; run it by name, in release"]
fn the_labels_of_five_thousand_items() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    let began = Instant::now();
    for n in 1..=ITEMS {
        let content = format!("Item {n}\n\n{}", "Some words about it. ".repeat(20));
        let labels = format!("bug,area:{},repo:{}", n % 40, n % 100);
        let args = [("content", content.as_str()), ("labels", labels.as_str())];
        let append = "urn:iki:ledger:my-app:append";
        writer.issue(Verb::Sink, append, &args).unwrap();
    }
    println!("filed {ITEMS} items in {:?}", began.elapsed());

    let home = tempfile::tempdir().unwrap();
    let settings = format!(
        "t3-adapter.port = 0\nt3-adapter.gonk = \"{}\"\nt3-adapter.cert-dir = \"{}\"\n",
        gonk.address,
        folder.display()
    );
    std::fs::write(home.path().join("config.toml"), settings).unwrap();
    let adapter = Serving::configured(home.path(), gonk);
    let list = |filter: Value| {
        let mut whole = json!({ "team": { "key": { "eq": "MYAPP" } } });
        for (field, value) in filter.as_object().unwrap() {
            whole[field] = value.clone();
        }
        json!({ "first": 50, "orderBy": "updatedAt", "filter": whole })
    };
    let search = json!({ "or": [
        { "title": { "containsIgnoreCase": "4321" } },
        { "description": { "containsIgnoreCase": "4321" } },
        { "number": { "eq": 4321 } },
    ] });
    for (what, operation, variables) in [
        ("the ledgers alone", "T3Viewer", json!({})),
        ("the labels", "T3Team", json!({ "key": "MYAPP" })),
        ("a page of 50", "T3Issues", list(json!({}))),
        ("a search for a number", "T3Issues", list(search)),
        (
            "an issue",
            "T3Issue",
            json!({ "id": "MYAPP-4321", "comments": 50 }),
        ),
    ] {
        let mut took: Vec<Duration> = (0..TIMES)
            .map(|n| {
                // gonk remembers an answer until something it read is written.
                let title = format!("Another {what} {n}");
                writer.file("my-app", &title).unwrap();
                let began = Instant::now();
                let reply = adapter.call().graphql(operation, variables.clone()).send();
                let took = began.elapsed();
                assert!(reply.body.get("errors").is_none(), "{}", reply.body);
                took
            })
            .collect();
        took.sort();
        println!(
            "{what} ({operation}), {TIMES} times: median {:?}, slowest {:?}",
            took[TIMES / 2],
            took[TIMES - 1]
        );
    }
}
