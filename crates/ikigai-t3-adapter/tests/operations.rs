//! T3's 12 operations against the adapter's schema, over HTTP, as T3 sends them.
//!
//! A document or a variable that does not validate is answered with the library's own message, so
//! the exact sentences below also prove that all 12 validate.

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use async_graphql::Variables;
use common::generated::Generated;
use common::operations::Operations;
use common::{Adapter, FakeGonk};
use ikigai_t3_adapter::document;
use ikigai_t3_adapter::gonk::{GonkError, Team};
use ikigai_t3_adapter::operations::{MUTATIONS, QUERIES};
use ikigai_t3_adapter::reads::MAX_READS;
use serde_json::{json, Value};

const READ_ONLY: &str =
    "gonk ledgers are read-only through T3. Make this change on gonk's own page.";

/// Variables as T3's `LinearIssueTracker.ts` builds them, with every field it can send.
fn variables(operation: &str) -> Value {
    match operation {
        "T3Viewer" => json!({}),
        "T3Issues" => json!({
            "first": 50,
            "after": null,
            "orderBy": "updatedAt",
            "filter": {
                "team": { "key": { "eq": "MYAPP" } },
                "assignee": { "displayName": { "eq": "robin" } },
                "creator": { "displayName": { "eq": "robin" } },
                "subscribers": { "some": { "displayName": { "eq": "robin" } } },
                "state": { "type": { "nin": ["completed", "canceled", "duplicate"] } },
                "and": [
                    { "assignee": { "displayName": { "eq": "robin" } } },
                    { "labels": { "some": { "name": { "eq": "bug" } } } },
                ],
                "or": [
                    { "title": { "containsIgnoreCase": "12" } },
                    { "description": { "containsIgnoreCase": "12" } },
                    { "number": { "eq": 12 } },
                ],
            },
        }),
        "T3Issue" => json!({ "id": "MYAPP-12", "comments": 50 }),
        "T3Comments" => json!({ "id": "MYAPP-12", "first": 50, "after": "cursor" }),
        "T3Team" => json!({ "key": "MYAPP" }),
        "T3IssueReactions" | "T3CommentReactions" | "T3ReactionDelete" => json!({ "id": "x" }),
        "T3IssueCreate" => json!({ "input": {
            "teamId": "my-app", "title": "t", "description": "d",
            "labelIds": ["label:bug"], "assigneeId": "author:robin",
        } }),
        "T3IssueUpdate" => json!({ "id": "MYAPP-12", "input": {
            "title": "t", "description": "d", "labelIds": [], "assigneeId": null,
            "stateId": "gonk-done",
        } }),
        "T3CommentCreate" => json!({ "input": { "issueId": "x", "body": "b" } }),
        "T3ReactionCreate" => {
            json!({ "input": { "issueId": null, "commentId": "x", "emoji": "e" } })
        }
        other => panic!("{other} has no variables here"),
    }
}

#[test]
fn every_pinned_operation_validates_and_no_mutation_reaches_gonk() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    let pinned = Operations::pinned();
    let mut mutations = 0;
    for name in pinned.names() {
        let reply = adapter.call().graphql(name, variables(name)).send();
        assert_eq!(reply.status, 200, "{name}");
        if pinned.is_mutation(name) {
            mutations += 1;
            assert_eq!(reply.refusal(), READ_ONLY, "{name}");
        } else if reply.body.get("errors").is_some() {
            // The library's own refusals name a type or a variable, and none of these do.
            let known = [
                "was not found in the ledgers T3 is shown.",
                "gonk's list of items has no author filter.",
            ];
            let refusal = reply.refusal();
            assert!(
                known.iter().any(|k| refusal.ends_with(k)),
                "{name}: {refusal}"
            );
        }
        assert_eq!(QUERIES.contains(&name), !pinned.is_mutation(name));
        assert_eq!(MUTATIONS.contains(&name), pinned.is_mutation(name));
    }
    assert_eq!(mutations, 5);
    assert_eq!(pinned.names().len(), QUERIES.len() + MUTATIONS.len());

    let asked = adapter.gonk.asked.load(Ordering::SeqCst);
    for name in MUTATIONS {
        adapter.call().graphql(name, variables(name)).send();
    }
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), asked);
}

#[test]
fn an_operation_t3_does_not_send_is_refused() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    let not_sent = |what: &str| {
        format!(
            "T3 sent the {what}, which T3 Code v0.1.17 and v0.1.18 do not send, so this adapter \
             does not answer it. If T3 was updated, update this adapter too."
        )
    };
    let no_name = "T3 Code v0.1.17 and v0.1.18 name every operation they send, and this one has \
                   no name, so this adapter does not answer it.";
    let pinned = Operations::pinned();
    let viewer = pinned.document("T3Viewer");
    for (query, says) in [
        // Valid, every one of them, and not T3's.
        (
            "query Mine{viewer{id}}".to_string(),
            not_sent("query `Mine`"),
        ),
        (
            "query t3viewer{viewer{id}}".to_string(),
            not_sent("query `t3viewer`"),
        ),
        ("{viewer{id}}".to_string(), no_name.to_string()),
        (
            "mutation T3Viewer{reactionDelete(id:\"x\"){success}}".to_string(),
            not_sent("mutation `T3Viewer`"),
        ),
        (
            "subscription T3Viewer{a}".to_string(),
            not_sent("subscription `T3Viewer`"),
        ),
        // T3 sends one at a time, and the other one is not a way in.
        (
            format!("{viewer} query Other{{viewer{{id}}}}"),
            not_sent("query `Other`"),
        ),
        // The words are in the text, and not where they count.
        (
            "query Mine{T3Viewer:viewer{id}} # query T3Viewer".to_string(),
            not_sent("query `Mine`"),
        ),
    ] {
        let reply = adapter.call().query(&query).send();
        assert_eq!(
            (reply.status, reply.refusal()),
            (200, says.as_str()),
            "{query}"
        );
    }
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);

    // One of T3's names over other fields is answered, inside the same bounds.
    let reply = adapter.call().query("query T3Viewer{viewer{id}}").send();
    assert_eq!(reply.body["data"]["viewer"]["id"], "author:robin");
}

/// The bounds on a document leave T3's own queries room. `document.rs` states these numbers.
#[test]
fn t3s_largest_query_is_far_inside_the_bounds() {
    let operations = Operations::pinned();
    let (mut brackets, mut depth, mut selections) = (0, 0, 0);
    let (mut value_depth, mut values) = (0, 0);
    for name in operations.names() {
        let text = operations.document(name);
        let sent = Variables::from_json(variables(name));
        let size = document::measure(&document::parse(&text, &sent).unwrap(), &sent).unwrap();
        brackets = brackets.max(text.matches(['{', '[', '(']).count());
        depth = depth.max(size.depth);
        selections = selections.max(size.selections);
        value_depth = value_depth.max(size.value_depth);
        values = values.max(size.values);
    }
    assert_eq!((brackets, depth, selections), (49, 6, 164));
    assert_eq!((value_depth, values), (6, 43));
}

/// A known operation whose document does not validate is refused with the library's reason, after
/// a sentence naming the supported releases. Nothing reaches gonk.
#[test]
fn a_known_operation_that_does_not_validate_is_refused_naming_the_releases() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    let changed = Operations::pinned().document("T3Viewer").replacen(
        "viewer {",
        "viewer {\n    favoriteColor",
        1,
    );
    assert!(changed.contains("favoriteColor"));
    let reply = adapter.call().query(&changed).send();
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.refusal(),
        "This adapter, for T3 Code v0.1.17 and v0.1.18, cannot answer this query: Unknown field \
         \"favoriteColor\" on type \"User\"."
    );
    assert!(reply.body.get("data").is_none_or(Value::is_null));
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_filter_the_adapter_does_not_know_is_refused_by_name() {
    let adapter = Adapter::start(FakeGonk::with(&[]));
    let mut unknown = variables("T3Issues");
    unknown["filter"]["priority"] = json!({ "eq": 1 });
    let reply = adapter.call().graphql("T3Issues", unknown).send();
    assert_eq!(reply.status, 200);
    assert!(reply.refusal().contains("priority"), "{}", reply.refusal());
}

#[test]
fn the_viewers_answer_is_what_t3_decodes() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP"), ("default", "DEF")]));
    let reply = adapter.call().send();
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body,
        json!({ "data": {
            "viewer": {
                "id": "author:robin", "name": "robin", "displayName": "robin",
                "email": "", "avatarUrl": null,
            },
            "organization": { "urlKey": "gonk" },
            "teams": { "nodes": [
                { "id": "default", "key": "DEF", "name": "default" },
                { "id": "my-app", "key": "MYAPP", "name": "my-app" },
            ] },
        } })
    );
    let generated = Generated::pinned();
    generated.check("T3Viewer", &reply.body["data"]).unwrap();

    // The check itself refuses an answer T3 could not decode.
    let spoiled = |change: fn(&mut Value), says: &str| {
        let mut data = reply.body["data"].clone();
        change(&mut data);
        let refused = generated.check("T3Viewer", &data).unwrap_err();
        assert!(refused.contains(says), "{refused}");
    };
    spoiled(
        |d| d["viewer"]["email"] = Value::Null,
        "viewer.email is null",
    );
    spoiled(
        |d| d["viewer"]["avatarUrl"] = json!(1),
        "viewer.avatarUrl is 1",
    );
    spoiled(
        |d| d["teams"]["nodes"][1]["key"] = json!(7),
        "teams.nodes[1].key is 7",
    );
    spoiled(
        |d| d["teams"]["nodes"] = json!({}),
        "teams.nodes is {}, not a list",
    );
    spoiled(
        |d| drop(d["organization"].as_object_mut().unwrap().remove("urlKey")),
        "organization.urlKey is missing",
    );
    spoiled(
        |d| d["viewer"]["extra"] = json!(1),
        "viewer.extra was not asked for",
    );
}

#[test]
fn past_250_ledgers_t3_gets_the_first_250_by_code() {
    let names: Vec<String> = (0..260).rev().map(|n| format!("l{n:03}")).collect();
    let teams: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), n.as_str())).collect();
    let adapter = Adapter::start(FakeGonk::with(&teams));
    let reply = adapter.call().send();
    let nodes = reply.body["data"]["teams"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), 250);
    assert_eq!(nodes[0]["name"], "l000");
    assert_eq!(nodes[249]["name"], "l249");
}

#[test]
fn a_gonk_that_cannot_answer_is_reported_in_its_own_words() {
    let mut gonk = FakeGonk::with(&[]);
    gonk.teams = Err::<Vec<Team>, _>(GonkError::new("gonk is not running.".to_string()));
    let reply = Adapter::start(gonk).call().send();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.refusal(), "gonk is not running.");
}

#[test]
fn a_page_size_linear_would_refuse_is_refused() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    for first in [-1, 0, 251] {
        let query = format!("query T3Viewer{{teams(first:{first}){{nodes{{key}}}}}}");
        let reply = adapter.call().query(&query).send();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.refusal(), "`first` must be from 1 to 250.");
    }
}

#[test]
fn a_request_that_names_teams_many_times_reads_gonk_once() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    let aliases: String = (0..40)
        .map(|n| format!("a{n}:teams(first:5){{nodes{{key}}}} "))
        .collect();
    let reply = adapter
        .call()
        .query(&format!("query T3Viewer{{{aliases}}}"))
        .send();
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    assert_eq!(reply.body["data"]["a0"]["nodes"][0]["key"], "MYAPP");
    assert_eq!(reply.body["data"]["a39"]["nodes"][0]["key"], "MYAPP");
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 1);
    // And the next request reads it again.
    adapter.call().send();
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 2);
}

#[test]
fn a_slow_gonk_keeps_few_threads_and_no_other_answer_waiting() {
    let mut gonk = FakeGonk::with(&[("my-app", "MYAPP")]);
    gonk.takes = Duration::from_millis(400);
    let adapter = Adapter::start(gonk);
    let calls: Vec<_> = (0..12)
        .map(|_| {
            let call = adapter.call();
            std::thread::spawn(move || call.send())
        })
        .collect();
    while adapter.gonk.reading.load(Ordering::SeqCst) < MAX_READS {
        std::thread::yield_now();
    }
    let asked = Instant::now();
    let reply = adapter.call().query("query T3Viewer{viewer{id}}").send();
    assert_eq!(reply.body["data"]["viewer"]["id"], "author:robin");
    assert!(asked.elapsed() < Duration::from_millis(300));
    for call in calls {
        let reply = call.join().unwrap();
        assert_eq!(reply.body["data"]["teams"]["nodes"][0]["key"], "MYAPP");
    }
    assert_eq!(adapter.gonk.most.load(Ordering::SeqCst), MAX_READS);
}

#[test]
fn t3_is_told_in_time_when_a_read_does_not_end() {
    let mut gonk = FakeGonk::with(&[("my-app", "MYAPP")]);
    gonk.takes = Duration::from_secs(4);
    gonk.patience = Duration::from_secs(1);
    let adapter = Adapter::start(gonk);
    let asked = Instant::now();
    // More than can read at once: those that wait for a place are told too.
    let calls: Vec<_> = (0..=MAX_READS)
        .map(|_| {
            let call = adapter.call();
            std::thread::spawn(move || call.send())
        })
        .collect();
    for call in calls {
        let reply = call.join().unwrap();
        assert_eq!(reply.status, 200);
        let sentence = "gonk did not answer within 1 seconds. Try again in a moment.";
        assert_eq!(reply.refusal(), sentence);
    }
    assert!(asked.elapsed() < Duration::from_secs(3));
    // Reads nobody waits for any more still count, so they cannot pile up.
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), MAX_READS);
}
