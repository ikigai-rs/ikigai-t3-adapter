//! The adapter against the real gonk: the released `ikigai-gonk`, in a scratch home, on free ports.
//!
//! It is ignored by default, because it needs that program. Run it by name:
//!
//! ```sh
//! cargo test --test real_gonk -- --ignored
//! ```
//!
//! It uses the `ikigai-gonk` on the `PATH`, or the one `REAL_GONK` names, and fails when there is
//! none. It opens no port a running gonk uses, and reads nothing of yours.

mod common;

use std::path::Path;

use common::generated::Generated;
use common::program::{run, text, Serving};
use common::real_gonk::{Client, Gonk};
use ikigai_core::{Error, Verb};
use serde_json::{json, Value};

fn configure(home: &Path, gonk: &Gonk, folder: &Path) {
    let settings = format!(
        "t3-adapter.port = 0\nt3-adapter.gonk = \"{}\"\nt3-adapter.cert-dir = \"{}\"\n",
        gonk.address,
        folder.display()
    );
    std::fs::write(home.join("config.toml"), settings).unwrap();
}

fn teams(adapter: &Serving<Gonk>) -> Value {
    let reply = adapter.call().send();
    assert_eq!(reply.status, 200);
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    reply.body["data"]["teams"]["nodes"].clone()
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn the_adapter_reads_what_it_is_granted_and_can_write_nothing() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write", "secret=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    writer.file("my-app", "The first item").unwrap();
    writer.file("secret", "Not for T3").unwrap();

    // The folder is used where `client add` left it.
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), &gonk, &folder);
    let check = run(home.path(), &["check"]);
    let said = text(&check.stderr);
    assert!(check.status.success(), "{said}");
    assert!(said.contains("T3 shows the ledger `my-app` as MYAPP.\n"));
    assert!(!said.contains("secret"), "{said}");

    // The granted ledger is a team, and the other is not.
    let mut adapter = Serving::configured(home.path(), gonk);
    let my_app = json!([{ "id": "my-app", "key": "MYAPP", "name": "my-app" }]);
    assert_eq!(teams(&adapter), my_app);

    // A ledger added to the grant is there at the next query, and one taken away is gone.
    let grant = |ledgers: &[&str]| adapter.gonk.add("t3-adapter", ledgers);
    grant(&["my-app=read", "secret=read"]);
    let secret = json!({ "id": "secret", "key": "SECRET", "name": "secret" });
    assert_eq!(teams(&adapter), json!([my_app[0], secret]));
    grant(&["my-app=read"]);
    assert_eq!(teams(&adapter), my_app);

    // The adapter's own certificate is refused a write, by gonk, where the writer's is not.
    let as_adapter = Client::with(&folder, adapter.gonk.address);
    let before = as_adapter.items("my-app");
    assert!(before.contains("The first item"), "{before}");
    for ledger in ["my-app", "secret", "new"] {
        let refused = as_adapter.file(ledger, "Written by the adapter");
        assert!(matches!(refused, Err(Error::Denied(_))), "{refused:?}");
    }
    assert_eq!(as_adapter.items("my-app"), before);
    writer.file("my-app", "The second item").unwrap();
    assert!(as_adapter.items("my-app").contains("The second item"));

    // Stopped, T3 is told so. Started again, the next query is answered by the same adapter.
    adapter.gonk.stop();
    let reply = adapter.call().send();
    assert_eq!(reply.status, 200);
    assert!(reply.refusal().starts_with("gonk "), "{}", reply.refusal());
    adapter.gonk.start();
    assert_eq!(teams(&adapter), my_app);
    // And once more, with no query in between to notice.
    adapter.gonk.stop();
    adapter.gonk.start();
    assert_eq!(teams(&adapter), my_app);
}

/// One of T3's queries, whose answer must be what T3 decodes.
fn data(adapter: &Serving<Gonk>, operation: &str, variables: Value) -> Value {
    let reply = adapter.call().graphql(operation, variables).send();
    assert_eq!(reply.status, 200);
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    let data = reply.body["data"].clone();
    Generated::pinned().check(operation, &data).unwrap();
    data
}

/// Every issue of a list, two at a time, by number.
fn list(adapter: &Serving<Gonk>, filter: Value, order: &str) -> Vec<u64> {
    let mut whole = json!({ "team": { "key": { "eq": "MYAPP" } } });
    for (field, value) in filter.as_object().unwrap() {
        whole[field] = value.clone();
    }
    let mut asked = json!({ "first": 2, "after": null, "orderBy": order, "filter": whole });
    let mut numbers = Vec::new();
    loop {
        let page = data(adapter, "T3Issues", asked.clone())["issues"].clone();
        let nodes = page["nodes"].as_array().unwrap();
        assert!(nodes.len() <= 2);
        numbers.extend(
            nodes
                .iter()
                .map(|issue| issue["number"].as_f64().unwrap() as u64),
        );
        if page["pageInfo"]["hasNextPage"] == false {
            return numbers;
        }
        asked["after"] = page["pageInfo"]["endCursor"].clone();
    }
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn team_labels_include_old_closed_items_and_stay_in_one_ledger() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write", "other=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read", "other=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    let file = |ledger: &str, labels: &str| {
        writer
            .issue(
                Verb::Sink,
                &format!("urn:iki:ledger:{ledger}:append"),
                &[("content", "An item"), ("labels", labels)],
            )
            .unwrap();
    };
    file("other", "unrelated");
    file("my-app", "archived,shared");
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:close",
            &[("item", "1"), ("reason", "done")],
        )
        .unwrap();
    for _ in 0..1001 {
        file("my-app", "recent,shared");
    }
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), &gonk, &folder);
    let adapter = Serving::configured(home.path(), gonk);
    let team = data(&adapter, "T3Team", json!({"key": "MYAPP"}));
    let labels = &team["teams"]["nodes"][0]["labels"];
    let names: Vec<_> = labels["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["name"])
        .collect();
    assert_eq!(names, ["archived", "recent", "shared"]);
    assert_eq!(labels["pageInfo"]["hasNextPage"], false);
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn t3_reads_the_items_of_a_ledger() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write", "secret=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    let write = |what: &str, args: &[(&str, &str)]| {
        let iri = format!("urn:iki:ledger:my-app:{what}");
        writer.issue(Verb::Sink, &iri, args).unwrap();
    };
    let body = "# Steps\n\n1. <b>Open</b> it, \"quoted\" \\ {braces} \u{1f600}\n2. [link](https://a.test/?b&c)";
    let file = |title: &str, labels: &str| {
        let mut args = vec![("content", title)];
        if !labels.is_empty() {
            args.push(("labels", labels));
        }
        write("append", &args);
    };
    file(&format!("Crash at noon\n\n{body}"), "bug,ui");
    file("Second\n\nIt CRASHES too, like 7.", "bug");
    for title in ["Third", "Fourth", "Fifth", "Sixth", "Seventh"] {
        file(title, "");
    }
    writer.file("secret", "Not for T3").unwrap();
    write("claim", &[("item", "2"), ("content", "robin")]);
    for (item, reason) in [
        ("3", "done"),
        ("4", "wontfix"),
        ("5", "duplicate"),
        ("6", "superseded"),
    ] {
        write(
            "close",
            &[("item", item), ("reason", reason), ("content", "Closed.")],
        );
    }
    let last = "the last \u{202e}\u{1f600}";
    for n in 1..=51 {
        let comment = format!("comment {n}");
        write("comment", &[("item", "1"), ("content", &comment)]);
    }
    write("comment", &[("item", "1"), ("content", last)]);

    let home = tempfile::tempdir().unwrap();
    configure(home.path(), &gonk, &folder);
    let adapter = Serving::configured(home.path(), gonk);

    // Lists of more than one page, in both orders. 1 was commented on last.
    let created = list(&adapter, json!({}), "createdAt");
    assert_eq!(created, [7, 6, 5, 4, 3, 2, 1]);
    let updated = list(&adapter, json!({}), "updatedAt");
    assert_eq!(updated, [1, 6, 5, 4, 3, 2, 7]);

    // Each filter, as gonk itself understands it.
    let closed = json!(["completed", "canceled", "duplicate"]);
    let labeled = |name: &str| json!({ "labels": { "some": { "name": { "eq": name } } } });
    let text = |text: &str| {
        json!([
            { "title": { "containsIgnoreCase": text } },
            { "description": { "containsIgnoreCase": text } },
        ])
    };
    let mut seven = text("7");
    let clause = json!({ "number": { "eq": 7 } });
    seven.as_array_mut().unwrap().push(clause);
    for (filter, numbers) in [
        (
            json!({ "state": { "type": { "nin": closed } } }),
            vec![7, 2, 1],
        ),
        (
            json!({ "state": { "type": { "in": closed } } }),
            vec![6, 5, 4, 3],
        ),
        (
            json!({ "assignee": { "displayName": { "eq": "robin" } } }),
            vec![2],
        ),
        (
            json!({ "assignee": { "displayName": { "eq": "sam" } } }),
            vec![],
        ),
        (json!({ "and": [labeled("bug")] }), vec![2, 1]),
        (json!({ "and": [labeled("bug"), labeled("ui")] }), vec![1]),
        (json!({ "or": text("crash") }), vec![2, 1]),
        (json!({ "or": seven }), vec![7, 2]),
    ] {
        assert_eq!(
            list(&adapter, filter.clone(), "createdAt"),
            numbers,
            "{filter}"
        );
    }

    // An issue, with its text and its comments as they were written.
    let issue = data(
        &adapter,
        "T3Issue",
        json!({ "id": "MYAPP-1", "comments": 50 }),
    )["issue"]
        .clone();
    assert_eq!(issue["title"], "Crash at noon");
    assert_eq!(issue["description"], body);
    assert_eq!(issue["labels"]["nodes"][1]["name"], "ui");
    let port = adapter.gonk.address.port();
    let url = format!("http://localhost:{port}/l/my-app/item/1");
    assert_eq!(issue["url"], url);
    let page = &issue["comments"];
    // Filed with a certificate and no author's name, so this is all that gonk says of who did.
    for user in [&issue["creator"], &page["nodes"][0]["user"]] {
        let name = user["displayName"].as_str().unwrap();
        let digits = name.strip_prefix("urn:iki:host:gonk:client:").unwrap();
        assert!(digits.len() == 64 && digits.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    // The newest 50, the oldest of them first.
    assert_eq!(page["nodes"].as_array().unwrap().len(), 50);
    assert_eq!(page["nodes"][0]["body"], "comment 3");
    assert_eq!(page["nodes"][49]["body"], last);
    let after = &page["pageInfo"]["endCursor"];
    let rest = json!({ "id": issue["id"], "first": 50, "after": after });
    let rest = data(&adapter, "T3Comments", rest)["issue"]["comments"].clone();
    assert_eq!(rest["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(rest["nodes"][0]["body"], "comment 1");
    assert_eq!(rest["nodes"][1]["body"], "comment 2");
    assert_eq!(rest["pageInfo"]["hasNextPage"], false);
    let id = &rest["nodes"][0]["id"];
    let comment = data(&adapter, "T3CommentReactions", json!({ "id": id }));
    assert_eq!(comment["comment"]["issue"]["id"], issue["id"]);

    // Every state this gonk can close an item in.
    for (number, state) in [
        (1, "gonk-open"),
        (2, "gonk-claimed"),
        (3, "gonk-done"),
        (4, "gonk-dropped"),
        (5, "gonk-duplicate"),
        (6, "gonk-dropped"),
    ] {
        let id = format!("MYAPP-{number}");
        let issue = data(&adapter, "T3Issue", json!({ "id": id, "comments": 1 }));
        assert_eq!(issue["issue"]["state"]["id"], state, "{number}");
    }

    let team = data(&adapter, "T3Team", json!({ "key": "MYAPP" }));
    let labels = &team["teams"]["nodes"][0]["labels"];
    let names: Vec<_> = labels["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["name"])
        .collect();
    assert_eq!(names, ["bug", "ui"]);
    assert_eq!(labels["pageInfo"]["hasNextPage"], false);

    // gonk's own word for an item that is not there is "not found" here too.
    for id in ["MYAPP-99", "SECRET-1", "urn:iki:ledger:my-app:item:nosuch"] {
        let absent = json!({ "id": id, "comments": 50 });
        let reply = adapter.call().graphql("T3Issue", absent).send();
        assert_eq!(
            reply.refusal(),
            format!("The issue `{id}` was not found in the ledgers T3 is shown.")
        );
    }
}

/// The README's grant for comments: the read, and the two scopes a comment needs.
const COMMENT_SCOPES: [&str; 2] = [
    "urn:cap:ledger:comment:my-app",
    "urn:cap:store:write:graph:urn:iki:ledger:graph:my-app",
];

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn t3_comments_with_the_comment_grant_and_can_do_nothing_else() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write"]);
    let folder = gonk.add("t3-adapter", &["my-app=read"]);
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    writer.file("my-app", "An item").unwrap();

    let home = tempfile::tempdir().unwrap();
    configure(home.path(), &gonk, &folder);
    let adapter = Serving::configured(home.path(), gonk);
    let as_adapter = || Client::with(&folder, adapter.gonk.address);
    let issue = data(
        &adapter,
        "T3Issue",
        json!({ "id": "MYAPP-1", "comments": 50 }),
    );
    let id = issue["issue"]["id"].clone();
    let comment = |body: &str| {
        let input = json!({ "input": { "issueId": id, "body": body } });
        let reply = adapter.call().graphql("T3CommentCreate", input).send();
        assert_eq!(reply.status, 200);
        reply
    };

    // With the read grant, which every certificate had until now: refused, and nothing changes.
    let before = as_adapter().items("my-app");
    let refused = comment("Read only.");
    assert_eq!(
        refused.refusal(),
        "This program was given read access to the ledger `my-app` and not the right to comment \
         in it, so nothing was written. The section \"Allow comments\" of ikigai-t3-adapter's \
         README says how to allow it."
    );
    assert_eq!(as_adapter().items("my-app"), before);

    // With the README's grant, the comment is written as it came, once, under the adapter's name.
    adapter
        .gonk
        .add_with("t3-adapter", &["my-app=read"], &COMMENT_SCOPES);
    let body = "# From T3\r\n---\n@robin \"quoted\" \\ \u{1f600}";
    let written = comment(body);
    assert!(written.body.get("errors").is_none(), "{}", written.body);
    assert_eq!(written.body["data"]["commentCreate"]["success"], true);
    Generated::pinned()
        .check("T3CommentCreate", &written.body["data"])
        .unwrap();
    let comments = data(
        &adapter,
        "T3Comments",
        json!({ "id": id, "first": 50, "after": null }),
    )["issue"]["comments"]["nodes"]
        .clone();
    let comments = comments.as_array().unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert_eq!(comments[0]["body"], body);
    let crt = std::fs::read_to_string(folder.join("client.crt")).unwrap();
    let fingerprint = ikigai_quic::fingerprint_of_pem(&crt).unwrap();
    assert_eq!(
        comments[0]["user"]["displayName"],
        format!("urn:iki:host:gonk:client:{fingerprint}")
    );
    let item = as_adapter().items("my-app");
    assert!(item.contains("An item"), "{item}");

    // The same certificate still cannot claim or close, there or through T3.
    let after = as_adapter().items("my-app");
    for (what, args) in [
        ("claim", vec![("item", "1"), ("content", "t3")]),
        (
            "close",
            vec![("item", "1"), ("reason", "done"), ("content", "Done.")],
        ),
    ] {
        let iri = format!("urn:iki:ledger:my-app:{what}");
        let refused = as_adapter().issue(Verb::Sink, &iri, &args);
        assert!(
            matches!(refused, Err(Error::Denied(_))),
            "{what}: {refused:?}"
        );
    }
    let filed = as_adapter().file("my-app", "Filed by the adapter");
    assert!(matches!(filed, Err(Error::Denied(_))), "{filed:?}");
    assert_eq!(as_adapter().items("my-app"), after);
    let update = json!({ "id": id, "input": { "stateId": "gonk-done" } });
    let reply = adapter.call().graphql("T3IssueUpdate", update).send();
    assert_eq!(
        reply.refusal(),
        "This program does not have the right to close or reopen items in `my-app`, so nothing was written; see Allow closing and reopening in the README."
    );
    assert_eq!(as_adapter().items("my-app"), after);
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn close_with_an_old_digest_releases_a_new_claim() {
    let mut gonk = Gonk::scratch();
    let owner_folder = gonk.add("writer", &["my-app=write"]);
    let adapter_folder = gonk.add_with(
        "closer",
        &["my-app=read"],
        &[
            "urn:cap:ledger:close:my-app",
            "urn:cap:store:write:graph:urn:iki:ledger:graph:my-app",
        ],
    );
    let close_only_folder = gonk.add_with(
        "close-only",
        &["my-app=read"],
        &["urn:cap:ledger:close:my-app"],
    );
    let graph_only_folder = gonk.add_with(
        "graph-only",
        &["my-app=read"],
        &["urn:cap:store:write:graph:urn:iki:ledger:graph:my-app"],
    );
    gonk.start();
    let writer = Client::with(&owner_folder, gonk.address);
    let closer = Client::with(&adapter_folder, gonk.address);
    writer.file("my-app", "A race").unwrap();
    let read = || -> Value {
        let result = closer
            .issue(
                Verb::Source,
                "urn:iki:ledger:my-app:item:1",
                &[("as", "application/json")],
            )
            .unwrap();
        serde_json::from_slice(&result.bytes).unwrap()
    };
    let before = read();
    let digest = before["item"]["digest"].as_str().unwrap();
    assert!(before["item"]["claim"].is_null());
    for folder in [&close_only_folder, &graph_only_folder] {
        let limited = Client::with(folder, gonk.address);
        let answer = limited.issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:close",
            &[("item", "1"), ("reason", "done"), ("if_digest", digest)],
        );
        assert!(
            matches!(answer, Err(Error::Denied(_))),
            "{folder:?}: {answer:?}"
        );
    }
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:claim",
            &[("item", "1"), ("content", "other")],
        )
        .unwrap();
    // A ledger with a claim guard should make the close below fail.
    let claimed = read();
    assert_eq!(claimed["item"]["claim"]["holder"], "other");
    assert_eq!(claimed["item"]["digest"], digest);
    closer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:close",
            &[("item", "1"), ("reason", "done"), ("if_digest", digest)],
        )
        .unwrap();
    let after = read();
    assert_eq!(after["item"]["status"], "closed");
    assert!(after["item"]["claim"].is_null());
    assert!(
        after["item"]["comments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|comment| comment["text"]
                .as_str()
                .is_some_and(|text| text.contains("other"))),
        "{after}"
    );

    // Neither scope on its own can reopen either.
    let closed_digest = after["item"]["digest"].as_str().unwrap();
    for folder in [&close_only_folder, &graph_only_folder] {
        let limited = Client::with(folder, gonk.address);
        let answer = limited.issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:reopen",
            &[("item", "1"), ("if_digest", closed_digest)],
        );
        assert!(
            matches!(answer, Err(Error::Denied(_))),
            "{folder:?}: {answer:?}"
        );
    }
    // The same proposed grant can reopen, but cannot file, edit, or claim.
    closer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:reopen",
            &[
                ("item", "1"),
                ("if_digest", after["item"]["digest"].as_str().unwrap()),
            ],
        )
        .unwrap();
    assert_eq!(read()["item"]["status"], "open");
    for (action, args) in [
        ("append", vec![("content", "Another item")]),
        ("item:1", vec![("content", "Changed")]),
        ("claim", vec![("item", "1"), ("content", "other")]),
    ] {
        let iri = format!("urn:iki:ledger:my-app:{action}");
        let answer = closer.issue(Verb::Sink, &iri, &args);
        assert!(
            matches!(answer, Err(Error::Denied(_))),
            "{action}: {answer:?}"
        );
    }
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn t3_closes_and_reopens_with_the_close_grant() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write"]);
    let folder = gonk.add_with(
        "t3-adapter",
        &["my-app=read"],
        &[
            "urn:cap:ledger:close:my-app",
            "urn:cap:store:write:graph:urn:iki:ledger:graph:my-app",
        ],
    );
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    writer.file("my-app", "An item").unwrap();
    let home = tempfile::tempdir().unwrap();
    configure(home.path(), &gonk, &folder);
    let adapter = Serving::configured(home.path(), gonk);
    let client = Client::with(&folder, adapter.gonk.address);
    let update = |state| {
        adapter
            .call()
            .graphql(
                "T3IssueUpdate",
                json!({"id": "MYAPP-1", "input": {"stateId": state}}),
            )
            .send()
    };
    let read = || -> Value {
        let result = client
            .issue(
                Verb::Source,
                "urn:iki:ledger:my-app:item:1",
                &[("as", "application/json")],
            )
            .unwrap();
        serde_json::from_slice(&result.bytes).unwrap()
    };
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:claim",
            &[("item", "1"), ("content", "another worker")],
        )
        .unwrap();
    let before = read();
    assert_eq!(update("gonk-done").refusal(), "This item is claimed by another worker, so nothing was written. Release the claim on gonk's page first.");
    assert_eq!(read()["item"], before["item"]);
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:comment",
            &[
                ("item", "1"),
                ("content", "Handed back"),
                ("handback", "true"),
            ],
        )
        .unwrap();
    writer
        .issue(
            Verb::Delete,
            "urn:iki:ledger:my-app:claim",
            &[("item", "1")],
        )
        .unwrap();
    let handed_back = read();
    assert_eq!(handed_back["item"]["awaiting"], "dispatcher");
    assert_eq!(
        update("gonk-done").refusal(),
        "This item awaits its dispatcher, so nothing was written. Close it on gonk's page."
    );
    assert_eq!(read()["item"], handed_back["item"]);
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:close",
            &[("item", "1"), ("reason", "done")],
        )
        .unwrap();
    writer
        .issue(Verb::Sink, "urn:iki:ledger:my-app:reopen", &[("item", "1")])
        .unwrap();
    for (state, reason) in [
        ("gonk-done", "done"),
        ("gonk-duplicate", "duplicate"),
        ("gonk-dropped", "wontfix"),
    ] {
        let reply = update(state);
        assert_eq!(
            reply.body["data"]["issueUpdate"]["success"], true,
            "{}",
            reply.body
        );
        assert_eq!(read()["item"]["closed_reason"], reason);
        let reply = update("gonk-open");
        assert_eq!(
            reply.body["data"]["issueUpdate"]["success"], true,
            "{}",
            reply.body
        );
        assert_eq!(read()["item"]["status"], "open");
    }
}

#[test]
#[ignore = "needs the released ikigai-gonk; run with `cargo test --test real_gonk -- --ignored`"]
fn a_changed_item_refuses_a_close_with_the_old_digest() {
    let mut gonk = Gonk::scratch();
    let writer = gonk.add("writer", &["my-app=write"]);
    let closer = gonk.add_with(
        "closer",
        &["my-app=read"],
        &[
            "urn:cap:ledger:close:my-app",
            "urn:cap:store:write:graph:urn:iki:ledger:graph:my-app",
        ],
    );
    gonk.start();
    let writer = Client::with(&writer, gonk.address);
    let closer = Client::with(&closer, gonk.address);
    writer.file("my-app", "Before").unwrap();
    let read = || -> Value {
        let answer = closer
            .issue(
                Verb::Source,
                "urn:iki:ledger:my-app:item:1",
                &[("as", "application/json")],
            )
            .unwrap();
        serde_json::from_slice(&answer.bytes).unwrap()
    };
    let before = read();
    let digest = before["item"]["digest"].as_str().unwrap();
    writer
        .issue(
            Verb::Sink,
            "urn:iki:ledger:my-app:item:1",
            &[("content", "After")],
        )
        .unwrap();
    assert_ne!(read()["item"]["digest"], digest);
    let answer = closer.issue(
        Verb::Sink,
        "urn:iki:ledger:my-app:close",
        &[("item", "1"), ("reason", "done"), ("if_digest", digest)],
    );
    assert!(matches!(answer, Err(Error::Conflict(_))), "{answer:?}");
    let after = read();
    assert_eq!(after["item"]["status"], "open");
    assert_eq!(after["item"]["title"], "After");
}
