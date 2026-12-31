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
use ikigai_t3_adapter::gonk::{GonkError, Team, Unwritten};
use ikigai_t3_adapter::operations::{MUTATIONS, QUERIES};
use ikigai_t3_adapter::reads::MAX_READS;
use serde_json::{json, Value};

const ONLY_COMMENTS: &str = "Through T3, a gonk ledger takes comments and supported state changes only. Make this change on gonk's own page.";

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
fn every_pinned_operation_validates_and_no_other_mutation_reaches_gonk() {
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    let pinned = Operations::pinned();
    let mut mutations = 0;
    for name in pinned.names() {
        let reply = adapter.call().graphql(name, variables(name)).send();
        assert_eq!(reply.status, 200, "{name}");
        if name == "T3CommentCreate" {
            mutations += 1;
            let not_found = "The issue `x` was not found in the ledgers T3 is shown, so nothing \
                             was written.";
            assert_eq!(reply.refusal(), not_found);
        } else if pinned.is_mutation(name) {
            mutations += 1;
            assert_eq!(reply.refusal(), ONLY_COMMENTS, "{name}");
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

    // The other four never reach gonk, not even to read. A gonk of their own, so that a late read
    // of a query above is not counted against them.
    let adapter = Adapter::start(FakeGonk::with(&[("my-app", "MYAPP")]));
    for name in MUTATIONS.iter().filter(|name| **name != "T3CommentCreate") {
        adapter.call().graphql(name, variables(name)).send();
    }
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
    assert_eq!(adapter.gonk.written(), []);
}

/// The id this adapter gives the twelfth item of `my-app`.
const TWELVE: &str = "urn:iki:ledger:my-app:item:01test12";

fn comment(adapter: &Adapter, issue: Value, body: Value) -> common::Reply {
    let input = json!({ "input": { "issueId": issue, "body": body } });
    let reply = adapter.call().graphql("T3CommentCreate", input).send();
    assert_eq!(reply.status, 200);
    reply
}

fn twelve() -> Adapter {
    let mut twelve = common::item(12, "Twelve");
    twelve.comments = common::comments(2);
    let mut secret = common::item(1, "Secret");
    secret.iri = "urn:iki:ledger:secret:item:01test1".to_string();
    Adapter::start(FakeGonk::holding(vec![twelve, secret]))
}

#[test]
fn a_comment_is_written_once_and_exactly_as_it_came() {
    let adapter = twelve();
    let texts = [
        "Plain.",
        "# Not a heading here\r\n---\n@robin said \"no\" \\ {x} `y`\n\n- a\r\n",
        "caf\u{e9} \u{1f600} \u{202e}reversed\u{202c} \u{0}nul \u{1b}[2J",
        "  leading and trailing spaces  ",
        "handback=true rejects=true asks=true epoch=1 author=urn:x",
    ];
    for (n, text) in texts.iter().enumerate() {
        let reply = comment(&adapter, json!(TWELVE), json!(text));
        assert!(reply.body.get("errors").is_none(), "{}", reply.body);
        assert_eq!(
            reply.body["data"],
            json!({ "commentCreate": { "success": true } })
        );
        Generated::pinned()
            .check("T3CommentCreate", &reply.body["data"])
            .unwrap();
        let written = adapter.gonk.written();
        assert_eq!(written.len(), n + 1);
        let last = &written[n];
        assert_eq!((&*last.0, &*last.1, &*last.2), ("my-app", TWELVE, *text));
    }
    // By its key too, which is what T3 shows.
    let reply = comment(&adapter, json!("MYAPP-12"), json!("By key."));
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    assert_eq!(adapter.gonk.written().len(), texts.len() + 1);
    assert_eq!(adapter.gonk.written()[texts.len()].1, TWELVE);
}

#[test]
fn a_comment_that_cannot_be_written_is_refused_before_anything_is_sent() {
    let adapter = twelve();
    let not_found = |id: &str| {
        format!(
            "The issue `{id}` was not found in the ledgers T3 is shown, so nothing was written."
        )
    };
    let empty =
        "A comment cannot be empty or only spaces, so nothing was written. Write some text \
                 first.";
    let comment_id = format!("{TWELVE}#urn:iki:ledger:my-app:comment:01test1");
    let cases = [
        (json!(TWELVE), json!(""), empty.to_string()),
        (json!(TWELVE), json!("   "), empty.to_string()),
        (
            json!(TWELVE),
            json!(" \r\n\t\u{3000}\u{a0}"),
            empty.to_string(),
        ),
        (json!(TWELVE), Value::Null, empty.to_string()),
        (
            Value::Null,
            json!("Text."),
            "A comment needs the `issueId` of its issue, so nothing was written.".to_string(),
        ),
        (
            json!("urn:iki:ledger:my-app:item:nosuch"),
            json!("Text."),
            not_found("urn:iki:ledger:my-app:item:nosuch"),
        ),
        (json!(comment_id), json!("Text."), not_found(&comment_id)),
        // In gonk, and in a ledger T3 is not shown.
        (
            json!("urn:iki:ledger:secret:item:01test1"),
            json!("Text."),
            not_found("urn:iki:ledger:secret:item:01test1"),
        ),
        (json!("SECRET-1"), json!("Text."), not_found("SECRET-1")),
        (json!("MYAPP-99"), json!("Text."), not_found("MYAPP-99")),
    ];
    for (issue, body, says) in cases {
        let reply = comment(&adapter, issue.clone(), body);
        assert_eq!(reply.refusal(), says, "{issue}");
    }
    assert_eq!(adapter.gonk.written(), []);

    // A read of gonk that fails sends nothing either.
    let mut gonk = FakeGonk::with(&[("my-app", "MYAPP")]);
    gonk.fails = Some(GonkError::new("gonk is not running."));
    let adapter = Adapter::start(gonk);
    let reply = comment(&adapter, json!(TWELVE), json!("Text."));
    assert_eq!(
        reply.refusal(),
        "gonk is not running. The comment was not sent, so nothing was written."
    );
    assert_eq!(adapter.gonk.written(), []);
}

#[test]
fn one_request_writes_one_comment_at_most() {
    let adapter = twelve();
    let twice = format!(
        "mutation T3CommentCreate{{a:commentCreate(input:{{issueId:\"{TWELVE}\",body:\"one\"}})\
         {{success}} b:commentCreate(input:{{issueId:\"{TWELVE}\",body:\"two\"}}){{success}}}}"
    );
    let reply = adapter.call().query(&twice).send();
    assert_eq!(
        reply.refusal(),
        "One request writes one comment at most, so the second in this request was not sent."
    );
    assert_eq!(adapter.gonk.written().len(), 1);
    assert_eq!(adapter.gonk.written()[0].2, "one");
}

#[test]
fn what_gonk_says_of_a_comment_reaches_t3_and_it_is_never_sent_again() {
    let adapter = twelve();
    let unknown = "The connection to gonk at 127.0.0.1:1 was lost after the comment was sent, so \
                   it may have been written. Load the issue again to see whether it was, before \
                   you write it a second time.";
    let refused = "This program was given read access to the ledger `my-app` and not the right to \
                   comment in it, so nothing was written.";
    for (answer, says) in [
        (
            Unwritten::Unknown(GonkError::new(unknown)),
            unknown.to_string(),
        ),
        (
            Unwritten::Refused(GonkError::new(refused)),
            refused.to_string(),
        ),
        (
            Unwritten::NotSent(GonkError::new("gonk could not be reached.")),
            "gonk could not be reached. The comment was not sent, so nothing was written."
                .to_string(),
        ),
    ] {
        *adapter.gonk.comment_answer.lock().unwrap() = Some(answer);
        let before = adapter.gonk.written().len();
        let reply = comment(&adapter, json!(TWELVE), json!("Once."));
        assert_eq!(reply.refusal(), says);
        assert_eq!(adapter.gonk.written().len(), before + 1);
    }
}

#[test]
fn a_comment_gonk_does_not_answer_in_time_may_have_been_written() {
    let mut gonk = FakeGonk::holding(vec![common::item(12, "Twelve")]);
    gonk.patience = Duration::from_secs(1);
    let adapter = Adapter::start(gonk);
    // The reads are quick, and the write is not.
    let slow = std::sync::Arc::clone(&adapter.gonk);
    *slow.comment_answer.lock().unwrap() = None;
    let reply = {
        // The fake's reads and writes share `takes`, so the write is slowed by holding the lock
        // it records under.
        let held = slow.writes.lock().unwrap();
        let call = adapter.call();
        let input = json!({ "input": { "issueId": TWELVE, "body": "Slow." } });
        let sending = std::thread::spawn(move || call.graphql("T3CommentCreate", input).send());
        std::thread::sleep(Duration::from_millis(1500));
        drop(held);
        sending.join().unwrap()
    };
    assert_eq!(
        reply.refusal(),
        "gonk did not answer within 1 seconds after the comment was sent, so it may have been \
         written. Load the issue again to see whether it was, before you write it a second time."
    );
    // The held write records on the fake's own thread once the lock is let go, which may be after
    // the reply arrived: wait for it, with a limit, and then make sure it was the only one.
    let deadline = Instant::now() + Duration::from_secs(5);
    while adapter.gonk.written().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(adapter.gonk.written().len(), 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(adapter.gonk.written().len(), 1);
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
    // Reads nobody waits for any more still count, so they cannot pile up. Those that had a place
    // may not have started when T3 was told: wait for them, with a limit.
    let reads = || adapter.gonk.asked.load(Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    while reads() < MAX_READS && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(reads(), MAX_READS);
}

#[test]
fn state_only_update_closes_an_open_item() {
    let adapter = twelve();
    let reply = adapter
        .call()
        .graphql(
            "T3IssueUpdate",
            json!({
                "id": "MYAPP-12", "input": { "stateId": "gonk-done" }
            }),
        )
        .send();
    assert_eq!(
        reply.body["data"]["issueUpdate"]["success"], true,
        "{:?}",
        reply.body
    );
}

fn assign(adapter: &Adapter, person: Value) -> common::Reply {
    adapter
        .call()
        .graphql(
            "T3IssueUpdate",
            json!({ "id": "MYAPP-12", "input": { "assigneeId": person } }),
        )
        .send()
}

fn done(reply: common::Reply) {
    assert_eq!(
        reply.body["data"]["issueUpdate"]["success"], true,
        "{:?}",
        reply.body
    );
}

#[test]
fn claims_renews_and_releases_from_the_menu_and_from_the_state() {
    let adapter = twelve();
    let writes = |adapter: &Adapter| -> Vec<String> {
        adapter.gonk.written().into_iter().map(|w| w.2).collect()
    };
    // Choosing nobody on a free item, and "Open" on one, write nothing.
    done(assign(&adapter, Value::Null));
    done(state(&adapter, "gonk-open"));
    assert!(adapter.gonk.written().is_empty());
    // The menu claims, and claiming again renews.
    done(assign(&adapter, json!("author:robin")));
    done(assign(&adapter, json!("author:robin")));
    assert_eq!(writes(&adapter), ["claim as robin", "claim as robin"]);
    let claim = adapter.gonk.items.lock().unwrap()[0].claim.clone().unwrap();
    assert_eq!(claim.holder, "robin");
    // Choosing nobody releases it, from the principal that was read.
    done(assign(&adapter, Value::Null));
    let ours = format!("release from {}", common::PRINCIPAL);
    assert_eq!(writes(&adapter)[2], ours);
    // The state does the same.
    done(state(&adapter, "gonk-claimed"));
    done(state(&adapter, "gonk-claimed"));
    done(state(&adapter, "gonk-open"));
    assert_eq!(
        writes(&adapter)[3..],
        ["claim as robin", "claim as robin", ours.as_str()]
    );
    // A claim gonk recorded with no principal, under the viewer's name, is the viewer's too.
    adapter.gonk.items.lock().unwrap()[0].claim = common::claimed_by("robin");
    done(state(&adapter, "gonk-open"));
    assert_eq!(writes(&adapter)[6], "release from robin");
    // A claim this certificate took under another name is renewed under that name.
    let mut older = common::claimed_by("t3-adapter").unwrap();
    older.principal = Some(common::PRINCIPAL.to_string());
    adapter.gonk.items.lock().unwrap()[0].claim = Some(older);
    done(state(&adapter, "gonk-claimed"));
    assert_eq!(writes(&adapter)[7], "claim as t3-adapter");
    done(assign(&adapter, Value::Null));
    assert_eq!(writes(&adapter)[8], ours);
    // The issue shows the viewer as its assignee, and "assigned to me" finds it.
    done(assign(&adapter, json!("author:robin")));
    let mine = json!({
        "first": 50, "after": null, "orderBy": "updatedAt",
        "filter": {
            "team": { "key": { "eq": "MYAPP" } },
            "assignee": { "displayName": { "eq": "robin" } },
        },
    });
    let reply = adapter.call().graphql("T3Issues", mine).send();
    let nodes = &reply.body["data"]["issues"]["nodes"];
    assert_eq!(nodes[0]["identifier"], "MYAPP-12", "{}", reply.body);
    assert_eq!(
        nodes[0]["assignee"]["displayName"], "robin",
        "{}",
        reply.body
    );
}

#[test]
fn another_persons_claim_is_never_taken_or_released() {
    let theirs = |principal: Option<&str>, holder: &str| {
        let adapter = twelve();
        let mut claim = common::claimed_by(holder).unwrap();
        claim.principal = principal.map(str::to_string);
        adapter.gonk.items.lock().unwrap()[0].claim = Some(claim);
        adapter
    };
    let other =
        "urn:iki:host:gonk:client:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    for adapter in [
        theirs(None, "sam"),
        theirs(Some(other), "sam"),
        // The viewer's name, taken by another certificate, is not the viewer's claim.
        theirs(Some(other), "robin"),
    ] {
        let holder = adapter.gonk.items.lock().unwrap()[0]
            .claim
            .clone()
            .unwrap()
            .holder;
        // Under the viewer's own name, the sentence says which certificate.
        let who = match holder.as_str() {
            "robin" => "robin from another certificate, client fedcba987654",
            other => other,
        };
        let refused = format!(
            "This item is claimed by {who}, so nothing was written. Only they can release it, \
             on gonk's page."
        );
        assert_eq!(assign(&adapter, json!("author:robin")).refusal(), refused);
        assert_eq!(state(&adapter, "gonk-claimed").refusal(), refused);
        assert_eq!(assign(&adapter, Value::Null).refusal(), refused);
        assert_eq!(state(&adapter, "gonk-open").refusal(), refused);
        // gonk's write was never reached.
        assert!(adapter.gonk.written().is_empty());
        let item = adapter.gonk.items.lock().unwrap()[0].clone();
        assert_eq!(item.claim.unwrap().holder, holder);
    }
}

#[test]
fn a_claim_is_refused_where_a_close_would_be() {
    let adapter = twelve();
    adapter.gonk.items.lock().unwrap()[0].awaiting = Some("dispatcher".to_string());
    assert_eq!(
        assign(&adapter, json!("author:robin")).refusal(),
        "This item awaits its dispatcher, so nothing was written. Claim it on gonk's page."
    );
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        items[0].awaiting = None;
        items[0].status = ikigai_t3_adapter::items::Status::Closed;
        items[0].closed_reason = Some("done".into());
    }
    assert_eq!(
        state(&adapter, "gonk-claimed").refusal(),
        "A closed item cannot be claimed, so nothing was written. Reopen it first."
    );
    // Somebody else cannot be assigned, because only the viewer is offered.
    assert_eq!(
        assign(&adapter, json!("author:sam")).refusal(),
        "Only robin can be assigned, which claims the item on gonk, so nothing was written."
    );
    assert!(adapter.gonk.written().is_empty());
}

fn state(adapter: &Adapter, target: &str) -> common::Reply {
    adapter
        .call()
        .graphql(
            "T3IssueUpdate",
            json!({ "id": "MYAPP-12", "input": { "stateId": target } }),
        )
        .send()
}

#[test]
fn closes_each_reason_and_reopens() {
    for (target, reason) in [
        ("gonk-done", "done"),
        ("gonk-duplicate", "duplicate"),
        ("gonk-dropped", "wontfix"),
    ] {
        let adapter = twelve();
        assert_eq!(
            state(&adapter, target).body["data"]["issueUpdate"]["success"],
            true
        );
        assert_eq!(adapter.gonk.written()[0].2, reason);
        assert_eq!(
            state(&adapter, "gonk-open").body["data"]["issueUpdate"]["success"],
            true
        );
        assert_eq!(adapter.gonk.written()[1].2, "reopen");
    }
    let adapter = twelve();
    assert_eq!(
        state(&adapter, "gonk-open").body["data"]["issueUpdate"]["success"],
        true
    );
    assert!(adapter.gonk.written().is_empty());
}

#[test]
fn refuses_states_that_cannot_be_changed_without_writing() {
    let adapter = twelve();
    adapter.gonk.items.lock().unwrap()[0].claim = common::claimed_by("sam");
    assert_eq!(state(&adapter, "gonk-done").refusal(), "This item is claimed by sam, so nothing was written. Release the claim on gonk's page first.");
    assert!(adapter.gonk.written().is_empty());
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        items[0].claim = None;
        items[0].awaiting = Some("dispatcher".to_string());
    }
    assert_eq!(
        state(&adapter, "gonk-done").refusal(),
        "This item awaits its dispatcher, so nothing was written. Close it on gonk's page."
    );
    assert!(adapter.gonk.written().is_empty());
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        items[0].awaiting = None;
        items[0].status = ikigai_t3_adapter::items::Status::Closed;
        items[0].closed_reason = Some("done".into());
    }
    assert_eq!(
        state(&adapter, "gonk-duplicate").refusal(),
        "Reopen the item first, so nothing was written."
    );
    assert!(adapter.gonk.written().is_empty());
}

#[test]
fn another_update_field_refuses_the_whole_request() {
    let adapter = twelve();
    for input in [
        json!({"title": "new"}),
        json!({"title": null, "stateId": "gonk-done"}),
        json!({"description": "x", "stateId": "gonk-done"}),
        json!({"labelIds": [], "stateId": "gonk-done"}),
        json!({"assigneeId": null, "stateId": "gonk-done"}),
        json!({"assigneeId": null, "stateId": null}),
        json!({"assigneeId": "author:robin", "stateId": null}),
    ] {
        let reply = adapter
            .call()
            .graphql("T3IssueUpdate", json!({"id": "MYAPP-12", "input": input}))
            .send();
        assert_eq!(reply.refusal(), ONLY_COMMENTS);
    }
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
    assert!(adapter.gonk.written().is_empty());
}

#[test]
fn only_the_certificate_principal_or_legacy_viewer_is_our_claim() {
    let adapter = twelve();
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        items[0].claim = common::claimed_by("robin");
    }
    assert_eq!(
        state(&adapter, "gonk-done").body["data"]["issueUpdate"]["success"],
        true
    );
    assert_eq!(adapter.gonk.written().len(), 1);
    let adapter = twelve();
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        let mut claim = common::claimed_by("someone").unwrap();
        claim.principal = Some(common::PRINCIPAL.into());
        items[0].claim = Some(claim);
    }
    assert_eq!(
        state(&adapter, "gonk-done").body["data"]["issueUpdate"]["success"],
        true
    );
    let adapter = twelve();
    {
        let mut items = adapter.gonk.items.lock().unwrap();
        let mut claim = common::claimed_by("robin").unwrap();
        claim.principal = Some("urn:iki:host:gonk:client:other".into());
        items[0].claim = Some(claim);
    }
    assert_eq!(state(&adapter, "gonk-done").refusal(), "This item is claimed by robin from another certificate, urn:iki:host:gonk:client:other, so nothing was written. Release the claim on gonk's page first.");
    assert!(adapter.gonk.written().is_empty());
}

#[test]
fn state_change_missing_or_unreadable_item_is_not_sent() {
    let adapter = twelve();
    let reply = adapter
        .call()
        .graphql(
            "T3IssueUpdate",
            json!({"id": "MYAPP-99", "input": {"stateId": "gonk-done"}}),
        )
        .send();
    assert_eq!(
        reply.refusal(),
        "The issue `MYAPP-99` was not found in the ledgers T3 is shown, so nothing was written."
    );
    assert!(adapter.gonk.written().is_empty());
    let mut gonk = FakeGonk::holding(vec![common::item(12, "Twelve")]);
    gonk.fails = Some(GonkError::new("gonk is not running."));
    let adapter = Adapter::start(gonk);
    assert_eq!(
        state(&adapter, "gonk-done").refusal(),
        "gonk is not running. The state change was not sent, so nothing was written."
    );
    assert!(adapter.gonk.written().is_empty());
}

#[test]
fn one_request_makes_at_most_one_state_write() {
    let adapter = twelve();
    let query = format!("mutation T3IssueUpdate {{ a:issueUpdate(id:\"{TWELVE}\",input:{{stateId:\"gonk-done\"}}){{success}} b:issueUpdate(id:\"{TWELVE}\",input:{{stateId:\"gonk-done\"}}){{success}} }}");
    let reply = adapter.call().query(&query).send();
    assert_eq!(
        reply.refusal(),
        "One request writes at most once, so nothing more was written."
    );
    assert_eq!(adapter.gonk.written().len(), 1);
}

#[test]
fn a_state_write_that_times_out_may_have_been_written() {
    let mut gonk = FakeGonk::holding(vec![common::item(12, "Twelve")]);
    gonk.patience = Duration::from_secs(1);
    let adapter = Adapter::start(gonk);
    let held = adapter.gonk.writes.lock().unwrap();
    let call = adapter.call();
    let sending = std::thread::spawn(move || {
        call.graphql(
            "T3IssueUpdate",
            json!({"id":"MYAPP-12", "input":{"stateId":"gonk-done"}}),
        )
        .send()
    });
    std::thread::sleep(Duration::from_millis(1500));
    drop(held);
    let reply = sending.join().unwrap();
    assert_eq!(
        reply.refusal(),
        "The state change may have been written. Load the issue again before trying again."
    );
    let deadline = Instant::now() + Duration::from_secs(1);
    while adapter.gonk.written().is_empty() && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert_eq!(adapter.gonk.written().len(), 1);
}

#[test]
fn deferred_state_refusals_and_other_transitions() {
    let adapter = twelve();
    adapter.gonk.items.lock().unwrap()[0].deferred = true;
    assert_eq!(
        state(&adapter, "gonk-deferred").refusal(),
        "Defer this item in gonk, so nothing was written."
    );
    assert_eq!(
        state(&adapter, "gonk-open").refusal(),
        "Resume this item in gonk, so nothing was written."
    );
    assert!(adapter.gonk.written().is_empty());
    for target in [
        "gonk-claimed",
        "gonk-done",
        "gonk-duplicate",
        "gonk-dropped",
    ] {
        let adapter = twelve();
        adapter.gonk.items.lock().unwrap()[0].deferred = true;
        done(state(&adapter, target));
        assert_eq!(adapter.gonk.written().len(), 1, "{target}");
    }
}
