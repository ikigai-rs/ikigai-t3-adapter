//! Issue lists, issues, comments and labels, over HTTP, from the queries T3 sends. Every answer that
//! is not a refusal is checked against the types T3 decodes it with.

mod common;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::generated::Generated;
use common::{claimed_by, comments, item, Adapter, Asked, FakeGonk};
use ikigai_t3_adapter::gonk::{GonkError, Team};
use ikigai_t3_adapter::items::{Ask, Item, Sort, Status};
use ikigai_t3_adapter::reads::{MAX_READS_PER_REQUEST, MAX_REPLY};
use serde_json::{json, Value};

const CLOSED: [&str; 3] = ["completed", "canceled", "duplicate"];
const NO_CURSOR: &str =
    "This list cannot be continued: the cursor is not one this adapter gave for \
                         it. Load the list again.";

impl Adapter {
    /// The data of one of T3's queries, which must be what T3 decodes.
    fn data(&self, operation: &str, variables: Value) -> Value {
        let reply = self.call().graphql(operation, variables).send();
        assert_eq!(reply.status, 200);
        assert!(reply.body.get("errors").is_none(), "{}", reply.body);
        let data = reply.body["data"].clone();
        Generated::pinned().check(operation, &data).unwrap();
        data
    }

    fn refused(&self, operation: &str, variables: Value) -> String {
        let reply = self.call().graphql(operation, variables).send();
        assert_eq!(reply.status, 200);
        reply.refusal().to_string()
    }

    fn list(&self, filter: Value) -> Vec<String> {
        keys(&self.data("T3Issues", listing(filter))["issues"])
    }

    /// Follows `list` from its first page to its last, and gives the length of each and all keys.
    fn pages(
        &self,
        operation: &str,
        mut variables: Value,
        list: &[&str],
    ) -> (Vec<usize>, Vec<Value>) {
        let (mut lengths, mut all) = (Vec::new(), Vec::new());
        loop {
            let data = self.data(operation, variables.clone());
            let page = list.iter().fold(&data, |at, field| &at[field]);
            let nodes = page["nodes"].as_array().unwrap();
            lengths.push(nodes.len());
            all.extend(nodes.iter().cloned());
            if page["pageInfo"]["hasNextPage"] == false {
                assert!(page["pageInfo"]["endCursor"].is_null());
                return (lengths, all);
            }
            variables["after"] = page["pageInfo"]["endCursor"].clone();
        }
    }
}

/// A list as T3 asks for one, in `my-app` and with what `filter` adds.
fn listing(filter: Value) -> Value {
    let mut whole = json!({ "team": { "key": { "eq": "MYAPP" } } });
    for (field, value) in filter.as_object().unwrap() {
        whole[field] = value.clone();
    }
    json!({ "first": 50, "after": null, "orderBy": "updatedAt", "filter": whole })
}

fn keys(list: &Value) -> Vec<String> {
    let nodes = list["nodes"].as_array().unwrap();
    let key = |issue: &Value| issue["identifier"].as_str().unwrap().to_string();
    nodes.iter().map(key).collect()
}

fn text(query: &str) -> Value {
    json!([
        { "title": { "containsIgnoreCase": query } },
        { "description": { "containsIgnoreCase": query } },
    ])
}

/// T3's search when the query is a number, `#number` or a key of this ledger.
fn number(query: &str, number: u64) -> Value {
    let mut clauses = text(query);
    let clause = json!({ "number": { "eq": number } });
    clauses.as_array_mut().unwrap().push(clause);
    clauses
}

fn person(name: &str) -> Value {
    json!({ "displayName": { "eq": name } })
}

fn labeled(name: &str) -> Value {
    json!({ "labels": { "some": { "name": { "eq": name } } } })
}

/// What gonk is asked for when nothing is filtered.
fn everything() -> Ask {
    Ask {
        ledger: "my-app".to_string(),
        status: None,
        holder: None,
        labels: Vec::new(),
        text: None,
        sort: Sort::Modified,
        limit: 50,
        offset: 0,
    }
}

fn one_of_each() -> Vec<Item> {
    let closed = |number, title: &str, reason: Option<&str>| Item {
        status: Status::Closed,
        closed_reason: reason.map(str::to_string),
        ..item(number, title)
    };
    vec![
        item(1, "Open"),
        Item {
            claim: claimed_by("robin"),
            ..item(2, "Claimed")
        },
        // A claim that was kept does not make a closed item a started one.
        Item {
            claim: claimed_by("robin"),
            ..closed(3, "Done", Some("done"))
        },
        closed(4, "Will not be done", Some("wontfix")),
        closed(5, "Closed for no reason", None),
        closed(6, "Closed for the ledger's own reason", Some("superseded")),
        closed(7, "The same as 1", Some("duplicate")),
    ]
}

#[test]
fn each_workflow_state_is_the_one_the_item_is_in() {
    let adapter = Adapter::start(FakeGonk::holding(one_of_each()));
    let data = adapter.data("T3Issues", listing(json!({})));
    let states: Vec<_> = data["issues"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            assert!(issue["completedAt"].is_null() && issue["canceledAt"].is_null());
            let state = &issue["state"];
            (
                issue["number"].as_f64().unwrap(),
                state["id"].as_str().unwrap(),
                state["name"].as_str().unwrap(),
                state["type"].as_str().unwrap(),
            )
        })
        .collect();
    let dropped = |number| (number, "gonk-dropped", "Closed without work", "canceled");
    assert_eq!(
        states,
        [
            (7.0, "gonk-duplicate", "Duplicate", "duplicate"),
            dropped(6.0),
            dropped(5.0),
            dropped(4.0),
            (3.0, "gonk-done", "Done", "completed"),
            (2.0, "gonk-claimed", "Claimed", "started"),
            (1.0, "gonk-open", "Open", "unstarted"),
        ]
    );
}

/// Each row of the table in the design's section 5 that gonk can answer.
#[test]
fn each_filter_t3_sends_is_what_gonk_is_asked_for() {
    let adapter = Adapter::start(FakeGonk::holding(Vec::new()));
    let by = |change: fn(&mut Ask)| {
        let mut ask = everything();
        change(&mut ask);
        ask
    };
    for (filter, ask) in [
        (json!({}), everything()),
        (
            json!({ "state": { "type": { "nin": CLOSED } } }),
            by(|a| a.status = Some(Status::Open)),
        ),
        (
            json!({ "state": { "type": { "in": CLOSED } } }),
            by(|a| a.status = Some(Status::Closed)),
        ),
        (
            json!({ "assignee": person("robin") }),
            by(|a| a.holder = Some("robin".into())),
        ),
        // "Assigned to me", and the same person picked in the assignee filter.
        (
            json!({ "assignee": person("robin"), "and": [{ "assignee": person("robin") }] }),
            by(|a| a.holder = Some("robin".into())),
        ),
        (
            json!({ "and": [labeled("ui"), labeled("bug"), labeled("ui")] }),
            by(|a| a.labels = vec!["bug".into(), "ui".into()]),
        ),
        (
            json!({ "or": text("Crash") }),
            by(|a| a.text = Some("Crash".into())),
        ),
        (
            json!({
                "state": { "type": { "nin": CLOSED } },
                "and": [labeled("bug"), { "assignee": person("sam") }],
                "or": text(" a, b "),
            }),
            by(|a| {
                a.status = Some(Status::Open);
                a.holder = Some("sam".into());
                a.labels = vec!["bug".into()];
                a.text = Some(" a, b ".into());
            }),
        ),
    ] {
        adapter.data("T3Issues", listing(filter.clone()));
        assert_eq!(adapter.gonk.pages(), [ask], "{filter}");
    }

    let mut by_created = listing(json!({}));
    by_created["orderBy"] = json!("createdAt");
    by_created["first"] = json!(250);
    adapter.data("T3Issues", by_created);
    let ask = by(|a| (a.sort, a.limit) = (Sort::Created, 250));
    assert_eq!(adapter.gonk.pages(), [ask]);
}

#[test]
fn a_list_holds_what_its_filter_says() {
    let mut items = one_of_each();
    items[1].labels = vec!["bug".into(), "ui".into()];
    items[3].labels = vec!["bug".into()];
    items[4].body = "It CRASHES at noon.".into();
    let adapter = Adapter::start(FakeGonk::holding(items));
    let open = json!({ "state": { "type": { "nin": CLOSED } } });
    assert_eq!(adapter.list(open), ["MYAPP-2", "MYAPP-1"]);
    let shut = json!({ "state": { "type": { "in": CLOSED } } });
    assert_eq!(adapter.list(shut).len(), 5);
    let robins = json!({ "assignee": person("robin") });
    assert_eq!(adapter.list(robins), ["MYAPP-3", "MYAPP-2"]);
    let both = json!({ "and": [labeled("bug"), labeled("ui")] });
    assert_eq!(adapter.list(both), ["MYAPP-2"]);
    assert_eq!(adapter.list(json!({ "or": text("crash") })), ["MYAPP-5"]);

    // An item has one claim, so nothing is claimed by two people. That is an answer, and the ledger
    // is still checked.
    let two = |one: &str, other: &str| json!({ "assignee": person(one), "and": [{ "assignee": person(other) }] });
    assert!(adapter.list(two("robin", "sam")).is_empty());
    assert!(adapter.list(two("sam", "robin")).is_empty());
    assert_eq!(adapter.list(two("robin", "robin")), ["MYAPP-3", "MYAPP-2"]);
    let mut elsewhere = listing(two("robin", "sam"));
    elsewhere["filter"]["team"]["key"]["eq"] = json!("NONE");
    assert!(adapter.refused("T3Issues", elsewhere).contains("`NONE`"));
}

#[test]
fn a_filter_gonk_cannot_be_asked_for_is_refused_with_its_sentence() {
    let adapter = Adapter::start(FakeGonk::holding(one_of_each()));
    let one_ledger = "An issue list is of one ledger, named by `team.key.eq`.";
    let states =
        "gonk items are open or closed, so the only state filters are `in` and `nin` with \
                  completed, canceled and duplicate.";
    let holder = "An assignee is filtered by `displayName.eq` and nothing else.";
    let label = "Labels are filtered by `some.name.eq` and nothing else.";
    let search = "The only search is the one T3 sends: `or` of one text in `title` and in \
                  `description`, with or without one `number`.";
    let null = "This adapter reads no `null` in a filter.";
    let author = "The gonk adapter cannot filter by author: gonk's list of items has no author \
                  filter.";
    let mentioned = "The gonk adapter cannot filter by who was mentioned: gonk items have no \
                     subscribers.";
    let named = |name: &str| {
        format!(
            "gonk cannot be asked for what `{name}` has claimed, because it does not read that as \
             a name."
        )
    };
    let no_label = |name: &str| format!("gonk cannot be asked for the label `{name}`.");
    let team = |key: Value| json!({ "team": { "key": key } });
    let kind = |kind: Value| json!({ "state": { "type": kind } });
    let clause = |clause: Value| {
        let mut or = text("a");
        or.as_array_mut().unwrap().push(clause);
        json!({ "or": or })
    };
    let cases = [
        // The two T3 itself can send: "authored by me" and "mentioning me".
        (json!({ "creator": person("robin") }), author.to_string()),
        (
            json!({ "subscribers": { "some": person("robin") } }),
            mentioned.to_string(),
        ),
        (
            json!({ "and": [{ "creator": person("robin") }] }),
            author.to_string(),
        ),
        // And what only another program would.
        (team(json!({})), one_ledger.to_string()),
        (team(json!({ "eq": "" })), one_ledger.to_string()),
        (team(json!({ "in": ["MYAPP"] })), one_ledger.to_string()),
        (
            team(json!({ "eq": "MYAPP", "nin": ["B"] })),
            one_ledger.to_string(),
        ),
        (json!({ "team": {} }), one_ledger.to_string()),
        (
            json!({ "and": [team(json!({ "eq": "OTHER" }))] }),
            one_ledger.to_string(),
        ),
        (json!({ "state": {} }), states.to_string()),
        (kind(json!({ "eq": "completed" })), states.to_string()),
        (kind(json!({ "in": ["completed"] })), states.to_string()),
        (kind(json!({ "in": [] })), states.to_string()),
        (
            kind(json!({ "in": ["completed", "canceled", "duplicate", "started"] })),
            states.to_string(),
        ),
        (
            kind(json!({ "in": CLOSED, "nin": CLOSED })),
            states.to_string(),
        ),
        (
            json!({
                "state": { "type": { "in": CLOSED } },
                "and": [kind(json!({ "nin": CLOSED }))],
            }),
            states.to_string(),
        ),
        (json!({ "assignee": {} }), holder.to_string()),
        (
            json!({ "assignee": { "displayName": { "containsIgnoreCase": "r" } } }),
            holder.to_string(),
        ),
        (json!({ "assignee": person("any") }), named("any")),
        (json!({ "assignee": person("none") }), named("none")),
        (json!({ "assignee": person("") }), named("")),
        (json!({ "labels": {} }), label.to_string()),
        (
            json!({ "labels": { "some": { "name": { "in": ["bug"] } } } }),
            label.to_string(),
        ),
        (
            json!({ "labels": { "some": { "name": { "eq": "bug" }, "team": { "null": true } } } }),
            label.to_string(),
        ),
        (labeled(""), no_label("")),
        (labeled("bug,ui"), no_label("bug,ui")),
        (labeled(" bug"), no_label(" bug")),
        (labeled("a\u{1b}[2J,"), no_label("a\\u{1b}[2J,")),
        (
            json!({ "title": { "containsIgnoreCase": "a" } }),
            search.to_string(),
        ),
        (
            json!({ "description": { "containsIgnoreCase": "a" } }),
            search.to_string(),
        ),
        (json!({ "number": { "eq": 1 } }), search.to_string()),
        (json!({ "or": [] }), search.to_string()),
        (
            json!({ "or": [{ "title": { "containsIgnoreCase": "a" } }] }),
            search.to_string(),
        ),
        (
            json!({ "or": [
                { "title": { "containsIgnoreCase": "a" } },
                { "description": { "containsIgnoreCase": "b" } },
            ] }),
            search.to_string(),
        ),
        (
            json!({ "or": [
                { "title": { "eq": "a" } },
                { "description": { "containsIgnoreCase": "a" } },
            ] }),
            search.to_string(),
        ),
        (clause(json!({})), search.to_string()),
        (clause(json!({ "number": {} })), search.to_string()),
        (
            clause(json!({ "assignee": person("robin") })),
            search.to_string(),
        ),
        (
            clause(json!({ "number": { "eq": 1 }, "assignee": person("robin") })),
            search.to_string(),
        ),
        (
            json!({ "or": text("a"), "and": [{ "or": text("b") }] }),
            search.to_string(),
        ),
        // The library reads each of these as if it had not been sent.
        (json!({ "assignee": null }), null.to_string()),
        (json!({ "and": null }), null.to_string()),
        (
            json!({ "and": [{ "assignee": { "displayName": null } }] }),
            null.to_string(),
        ),
        (
            json!({ "labels": { "some": { "name": { "eq": null } } } }),
            null.to_string(),
        ),
    ];
    for (filter, sentence) in cases {
        let refused = adapter.refused("T3Issues", listing(filter.clone()));
        assert_eq!(refused, sentence, "{filter}");
    }
    let mut nowhere = listing(json!({}));
    nowhere["filter"] = json!({});
    assert_eq!(adapter.refused("T3Issues", nowhere), one_ledger);
    // Not one of them reached gonk.
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_list_pages_to_its_end() {
    let items = (1..=120).map(|n| item(n, "An item")).collect();
    let adapter = Adapter::start(FakeGonk::holding(items));
    let (lengths, issues) = adapter.pages("T3Issues", listing(json!({})), &["issues"]);
    assert_eq!(lengths, [50, 50, 20]);
    let numbers: Vec<_> = issues
        .iter()
        .map(|i| i["number"].as_f64().unwrap())
        .collect();
    let down: Vec<_> = (1..=120).rev().map(f64::from).collect();
    assert_eq!(numbers, down);

    // A page that ends where the list does is the last one.
    let mut even = listing(json!({}));
    even["first"] = json!(60);
    assert_eq!(adapter.pages("T3Issues", even, &["issues"]).0, [60, 60]);
}

#[test]
fn a_cursor_is_good_for_its_own_list_only() {
    let mut items: Vec<_> = (1..=120)
        .map(|n| Item {
            claim: claimed_by("robin"),
            labels: vec!["bug".into()],
            ..item(n, "An item")
        })
        .collect();
    items[0].comments = comments(120);
    items[1].comments = comments(120);
    let adapter = Adapter::start(FakeGonk::holding(items));
    let first = adapter.data("T3Issues", listing(json!({})));
    let cursor = first["issues"]["pageInfo"]["endCursor"].clone();
    let with = |filter: Value, after: &Value| {
        let mut list = listing(filter);
        list["after"] = after.clone();
        list
    };
    // The page may be of another size, which T3 never asks for.
    let mut smaller = with(json!({}), &cursor);
    smaller["first"] = json!(5);
    let page = adapter.data("T3Issues", smaller);
    assert_eq!(keys(&page["issues"])[0], "MYAPP-70");

    adapter.gonk.reads.lock().unwrap().clear();
    let refused = |variables: Value| {
        assert_eq!(adapter.refused("T3Issues", variables), NO_CURSOR);
    };
    for filter in [
        json!({ "state": { "type": { "nin": CLOSED } } }),
        json!({ "assignee": person("robin") }),
        json!({ "and": [labeled("bug")] }),
        json!({ "or": text("item") }),
        json!({ "or": number("1", 1) }),
    ] {
        refused(with(filter, &cursor));
    }
    let mut by_created = with(json!({}), &cursor);
    by_created["orderBy"] = json!("createdAt");
    refused(by_created);
    let whole = cursor.as_str().unwrap();
    for bad in [
        "",
        "50",
        &whole[1..],
        &format!("{whole}A"),
        &"A".repeat(50_000),
    ] {
        refused(with(json!({}), &json!(bad)));
    }

    // Comments have cursors of the same kind, and each issue its own.
    let page = |id: &str, after: &Value| json!({ "id": id, "first": 50, "after": after });
    let first = adapter.data("T3Issue", json!({ "id": "MYAPP-1", "comments": 50 }));
    let of_1 = &first["issue"]["comments"]["pageInfo"]["endCursor"];
    adapter.data("T3Comments", page("MYAPP-1", of_1));
    assert_eq!(
        adapter.refused("T3Comments", page("MYAPP-2", of_1)),
        NO_CURSOR
    );
    assert_eq!(
        adapter.refused("T3Comments", page("MYAPP-1", &cursor)),
        NO_CURSOR
    );
    refused(with(json!({}), of_1));
    assert_eq!(adapter.gonk.pages(), []);
}

/// What the README says of an item that changes: it moves, so one place is there twice and another
/// is missed until the list is loaded again. T3 shows the first of the two only. Nothing fails.
#[test]
fn an_item_that_changes_between_two_pages_moves() {
    let items = (1..=6).map(|n| item(n, "An item")).collect();
    let adapter = Adapter::start(FakeGonk::holding(items));
    let mut list = listing(json!({}));
    list["first"] = json!(3);
    let first = adapter.data("T3Issues", list.clone());
    assert_eq!(keys(&first["issues"]), ["MYAPP-6", "MYAPP-5", "MYAPP-4"]);
    // 1 is changed, so it is the newest now, and everything else is one further down.
    adapter.gonk.items.lock().unwrap()[0].modified = "2026-06-01T00:00:00Z".to_string();
    list["after"] = first["issues"]["pageInfo"]["endCursor"].clone();
    let second = adapter.data("T3Issues", list.clone());
    assert_eq!(keys(&second["issues"]), ["MYAPP-4", "MYAPP-3", "MYAPP-2"]);
    // All of them are gone, and the page is empty and the last.
    adapter.gonk.items.lock().unwrap().clear();
    let gone = adapter.data("T3Issues", list);
    assert!(keys(&gone["issues"]).is_empty());
    assert_eq!(gone["issues"]["pageInfo"]["hasNextPage"], false);
}

#[test]
fn a_search_for_a_number_finds_that_item_first() {
    let mut items: Vec<_> = (1..=120).map(|n| item(n, "An item")).collect();
    for with_text in [3, 12, 90] {
        items[with_text - 1].title = "See 12 and #12 and MYAPP-12".into();
    }
    items[11].labels = vec!["bug".into()];
    items[12].status = Status::Closed;
    let adapter = Adapter::start(FakeGonk::holding(items));
    for query in ["12", "#12", "MYAPP-12"] {
        let found = adapter.list(json!({ "or": number(query, 12) }));
        assert_eq!(found, ["MYAPP-12", "MYAPP-90", "MYAPP-3"], "{query}");
    }
    // It must be in the rest of the filter too.
    let search = |filter: Value| {
        let mut filter = filter;
        filter["or"] = number("12", 12);
        adapter.list(filter)
    };
    assert_eq!(search(json!({ "and": [labeled("bug")] })), ["MYAPP-12"]);
    assert!(search(json!({ "and": [labeled("ui")] })).is_empty());
    assert!(search(json!({ "assignee": person("robin") })).is_empty());
    assert!(search(json!({ "state": { "type": { "in": CLOSED } } })).is_empty());
    let open = json!({ "state": { "type": { "nin": CLOSED } }, "or": number("no text", 13) });
    assert!(adapter.list(open).is_empty());
    // No item has these numbers, and the text is still searched for.
    for none in [json!(999), json!(0), json!(-1), json!(12.5), json!(1e300)] {
        let mut or = text("12");
        let clause = json!({ "number": { "eq": none } });
        or.as_array_mut().unwrap().push(clause);
        let found = adapter.list(json!({ "or": or }));
        assert_eq!(found, ["MYAPP-90", "MYAPP-12", "MYAPP-3"], "{none}");
    }
}

/// The item found by its number takes a place on the first page, and none on the others, wherever
/// gonk lists it.
#[test]
fn a_search_for_a_number_pages_without_a_gap_or_a_repeat() {
    for searched in [1, 60, 120] {
        for first in [1, 2, 7, 50] {
            let items = (1..=120).map(|n| item(n, "An item")).collect();
            let adapter = Adapter::start(FakeGonk::holding(items));
            let mut list = listing(json!({ "or": number("item", searched) }));
            list["first"] = json!(first);
            let (lengths, issues) = adapter.pages("T3Issues", list, &["issues"]);
            assert!(lengths.iter().all(|length| *length <= first));
            let number = |issue: &Value| issue["number"].as_f64().unwrap() as u64;
            let numbers: Vec<u64> = issues.iter().map(number).collect();
            let others = (1..=120).rev().filter(|n| *n != searched);
            let expected: Vec<u64> = [searched].into_iter().chain(others).collect();
            assert_eq!(numbers, expected, "{searched} {first}");
        }
    }
}

#[test]
fn an_issue_is_the_item_with_all_of_its_text() {
    let body = "# A heading\n\n<b>&amp;</b> [link](javascript:alert(1)) \u{202e}\u{1b}[2J \"q\"";
    let whole = Item {
        title: "Fix <it>".into(),
        body: body.into(),
        labels: vec!["bug".into(), "ui".into()],
        claim: claimed_by("robin"),
        comments: comments(2),
        ..item(12, "")
    };
    let nobody = Item {
        author: None,
        ..item(13, "No author")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![whole, nobody]));
    let user = |name: &str| {
        json!({
            "id": format!("author:{name}"), "name": name, "displayName": name, "email": "",
            "avatarUrl": null,
        })
    };
    let labels = json!({ "nodes": [
        { "id": "label:bug", "name": "bug", "color": "#6b7280" },
        { "id": "label:ui", "name": "ui", "color": "#6b7280" },
    ] });
    let state = |id: &str, name: &str, kind: &str, position: f64| json!({ "id": id, "name": name, "type": kind, "position": position });
    let states = [
        state("gonk-deferred", "Deferred", "backlog", -1.0),
        state("gonk-open", "Open", "unstarted", 0.0),
        state("gonk-claimed", "Claimed", "started", 1.0),
        state("gonk-done", "Done", "completed", 2.0),
        state("gonk-dropped", "Closed without work", "canceled", 3.0),
        state("gonk-duplicate", "Duplicate", "duplicate", 4.0),
    ];
    let iri = "urn:iki:ledger:my-app:item:01test12";
    let comment = |n: usize| {
        let id = format!("urn:iki:ledger:my-app:comment:01test{n}");
        json!({
            "id": format!("{iri}#{id}"),
            "body": format!("comment {n}"),
            "createdAt": format!("2026-01-01T20:40:0{n}Z"),
            "url": format!("http://gonk.test/l/my-app/item/12#{id}"),
            "user": user("sam"),
            "botActor": null,
            "reactions": [],
        })
    };
    let expected = json!({
        "id": iri,
        "identifier": "MYAPP-12",
        "number": 12.0,
        "title": "Fix <it>",
        "description": body,
        "url": "http://gonk.test/l/my-app/item/12",
        "createdAt": "2026-01-01T00:00:12Z",
        "updatedAt": "2026-01-01T00:00:12Z",
        "completedAt": null,
        "canceledAt": null,
        "state": states[2],
        "team": { "key": "MYAPP", "states": { "nodes": states } },
        "creator": user("robin"),
        "botActor": null,
        "assignee": user("robin"),
        "labels": labels,
        "allLabels": labels,
        "comments": {
            "nodes": [comment(1), comment(2)],
            "pageInfo": { "hasNextPage": false, "endCursor": null },
        },
        "reactions": [],
        "attachments": { "nodes": [] },
        "history": { "nodes": [] },
    });
    // By its key, and by the id this adapter gave it.
    for id in ["MYAPP-12", "myapp-12", iri] {
        let data = adapter.data("T3Issue", json!({ "id": id, "comments": 50 }));
        assert_eq!(data["issue"], expected, "{id}");
        let data = adapter.data("T3IssueReactions", json!({ "id": id }));
        assert_eq!(data["issue"], json!({ "reactions": [] }));
    }
    let data = adapter.data("T3Issue", json!({ "id": "MYAPP-13", "comments": 1 }));
    assert!(data["issue"]["creator"].is_null() && data["issue"]["assignee"].is_null());

    let id = expected["comments"]["nodes"][1]["id"].clone();
    let data = adapter.data("T3CommentReactions", json!({ "id": id }));
    assert_eq!(
        data["comment"],
        json!({ "issue": { "id": iri }, "reactions": [] })
    );
}

/// The numbers of the comments on a page, in its order.
fn numbers(comments: &Value) -> Vec<usize> {
    let number = |c: &Value| c["body"].as_str()?.strip_prefix("comment ")?.parse().ok();
    let nodes = comments["nodes"].as_array().unwrap();
    nodes.iter().map(|c| number(c).unwrap()).collect()
}

/// T3 reads the next page as older comments, and its agent tool reads the first page only.
#[test]
fn comments_page_from_the_newest_to_the_oldest() {
    let long = Item {
        comments: comments(120),
        ..item(1, "Much discussed")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![long]));
    let page = |after: &Value| {
        let next = json!({ "id": "MYAPP-1", "first": 50, "after": after });
        adapter.data("T3Comments", next)["issue"]["comments"].clone()
    };
    let list = |range: std::ops::RangeInclusive<usize>| range.collect::<Vec<_>>();
    // T3 asks for the first page with the issue, and for the rest with the other query.
    let issue = adapter.data("T3Issue", json!({ "id": "MYAPP-1", "comments": 50 }));
    let first = &issue["issue"]["comments"];
    assert_eq!(numbers(first), list(71..=120));
    assert_eq!(page(&Value::Null), *first);

    // Comments that arrive between two pages change nothing that follows.
    adapter.gonk.items.lock().unwrap()[0].comments = comments(123);
    let second = page(&first["pageInfo"]["endCursor"]);
    assert_eq!(numbers(&second), list(21..=70));
    let third = page(&second["pageInfo"]["endCursor"]);
    assert_eq!(numbers(&third), list(1..=20));
    let last = json!({ "hasNextPage": false, "endCursor": null });
    assert_eq!(third["pageInfo"], last);
    assert_eq!(numbers(&page(&Value::Null)), list(74..=123));

    // A page that is exactly the rest is the last one.
    adapter.gonk.items.lock().unwrap()[0].comments = comments(50);
    let whole = page(&Value::Null);
    assert_eq!((numbers(&whole), &whole["pageInfo"]), (list(1..=50), &last));
    // Fewer comments than the cursor says are left: the newest of them follow.
    let fewer = page(&first["pageInfo"]["endCursor"]);
    assert_eq!(numbers(&fewer), list(1..=50));

    // A position in the list that began with the oldest is not one in this list.
    let old = "the comments of urn:iki:ledger:my-app:item:01test1";
    let old = ikigai_t3_adapter::cursor::write(old, 50).unwrap();
    let asked = json!({ "id": "MYAPP-1", "first": 50, "after": old });
    assert_eq!(adapter.refused("T3Comments", asked), NO_CURSOR);
}

/// A gonk with comment pages gives the newest with the item, and the adapter reads each older page
/// that the item does not hold, one read for each.
#[test]
fn comment_pages_reach_the_oldest_comment() {
    let long = Item {
        comments: comments(120),
        ..item(1, "Much discussed")
    };
    let mut gonk = FakeGonk::holding(vec![long]);
    gonk.comment_pages = Some(60);
    let adapter = Adapter::start(gonk);
    let page = |after: &Value| {
        let next = json!({ "id": "MYAPP-1", "first": 50, "after": after });
        adapter.data("T3Comments", next)["issue"]["comments"].clone()
    };
    let list = |range: std::ops::RangeInclusive<usize>| range.collect::<Vec<_>>();
    let issue = adapter.data("T3Issue", json!({ "id": "MYAPP-1", "comments": 50 }));
    let first = &issue["issue"]["comments"];
    assert_eq!(numbers(first), list(71..=120));
    assert_eq!(first["pageInfo"]["hasNextPage"], true);
    let comment = |n: usize| format!("urn:iki:ledger:my-app:comment:01test{n}");
    let older = |reads: Vec<Asked>| -> Vec<String> {
        let before = |read| match read {
            Asked::Comments(_, before) => Some(before),
            _ => None,
        };
        reads.into_iter().filter_map(before).collect()
    };
    let taken = || std::mem::take(&mut *adapter.gonk.reads.lock().unwrap());
    assert_eq!(older(taken()), Vec::<String>::new());

    // Comments that arrive between two pages change nothing that follows.
    adapter.gonk.items.lock().unwrap()[0].comments = comments(123);
    let second = page(&first["pageInfo"]["endCursor"]);
    assert_eq!(numbers(&second), list(21..=70));
    assert_eq!(older(taken()), [comment(71)]);
    let third = page(&second["pageInfo"]["endCursor"]);
    assert_eq!(numbers(&third), list(1..=20));
    assert_eq!(older(taken()), [comment(21)]);
    let last = json!({ "hasNextPage": false, "endCursor": null });
    assert_eq!(third["pageInfo"], last);

    // A page the item holds is read from it.
    let list_name =
        "the comments of urn:iki:ledger:my-app:item:01test1, newest page first, by name";
    let before = ikigai_t3_adapter::cursor::write_name(list_name, &comment(120)).unwrap();
    let held = page(&json!(before));
    assert_eq!(numbers(&held), list(70..=119));
    assert_eq!(older(taken()), Vec::<String>::new());

    // A counted cursor is not one of these.
    let counted = "the comments of urn:iki:ledger:my-app:item:01test1, newest page first";
    let counted = ikigai_t3_adapter::cursor::write(counted, 50).unwrap();
    let asked = json!({ "id": "MYAPP-1", "first": 50, "after": counted });
    assert_eq!(adapter.refused("T3Comments", asked), NO_CURSOR);
}

/// JSON writes a control character as six bytes, so an answer can be far longer than its text.
#[test]
fn an_answer_is_measured_as_it_is_sent() {
    let long = Item {
        body: "\u{1}".repeat(340_000),
        ..item(1, "Long")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![long]));
    let sent = |times: usize| {
        let fields: String = (0..times).map(|n| format!("a{n}:description ")).collect();
        let query = format!("query T3Issue{{issue(id:\"MYAPP-1\"){{{fields}}}}}");
        let reply = adapter.call().query(&query).send();
        let length: usize = reply.header("content-length").unwrap().parse().unwrap();
        assert!(length <= MAX_REPLY, "{length}");
        (reply, length)
    };
    let (reply, length) = sent(2);
    assert_eq!(length, reply.body.to_string().len());
    assert!(length > 2 * 6 * 340_000);
    for times in [3, 12] {
        let (reply, _) = sent(times);
        assert_eq!(reply.status, 200);
        assert_eq!(
            reply.refusal(),
            "The answer comes to more than 4096 KiB, the most this adapter sends."
        );
    }
}

/// A ledger with no code or no grant is not in `teams`, and neither says that gonk has it.
#[test]
fn what_t3_is_not_shown_is_not_found_in_the_same_words() {
    let hidden = Item {
        iri: "urn:iki:ledger:secret:item:01hidden".into(),
        comments: comments(1),
        ..item(1, "Hidden")
    };
    let shown = Item {
        comments: comments(1),
        ..item(12, "Shown")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![shown, hidden]));
    let no_issue = |id: &str| format!("The issue `{id}` was not found in the ledgers T3 is shown.");
    let long = format!("MYAPP-{}", "9".repeat(5_000));
    for id in [
        "MYAPP-99",
        "SECRET-1",
        "NOSUCH-1",
        "urn:iki:ledger:secret:item:01hidden",
        "urn:iki:ledger:nosuch:item:01hidden",
        "urn:iki:ledger:my-app:item:01nosuch",
        // gonk would find item 12 by these, and they are not what an issue is called.
        "urn:iki:ledger:my-app:item:12",
        "urn:iki:ledger:my-app:item:",
        "urn:iki:ledger:my-app:item:01test12:x",
        "urn:iki:ledger:my-app:item:key:a",
        "MYAPP-012",
        "MYAPP-+12",
        "MYAPP-0",
        "MYAPP-99999999999999999999",
        "MYAPP",
        "12",
        "",
    ] {
        let refused = adapter.refused("T3Issue", json!({ "id": id, "comments": 50 }));
        assert_eq!(refused, no_issue(id));
        let refused = adapter.refused("T3Comments", json!({ "id": id, "first": 50 }));
        assert_eq!(refused, no_issue(id));
    }
    let refused = adapter.refused("T3Issue", json!({ "id": long, "comments": 50 }));
    assert!(refused.len() < 400 && refused.contains("not found"));
    let refused = adapter.refused("T3IssueReactions", json!({ "id": "A\u{1b}[2J" }));
    assert_eq!(refused, no_issue("A\\u{1b}[2J"));
    // The hidden ledger was never asked for, and neither was a name no issue has.
    let mut read: Vec<_> = std::mem::take(&mut *adapter.gonk.reads.lock().unwrap())
        .into_iter()
        .map(|read| match read {
            Asked::Item(ledger, id) => (ledger, id),
            Asked::Page(ask) => panic!("{ask:?}"),
            Asked::Comments(..) => panic!("{read:?}"),
        })
        .collect();
    read.sort();
    read.dedup();
    let mine = |id: &str| ("my-app".to_string(), id.to_string());
    assert_eq!(read, [mine("01nosuch"), mine("12"), mine("99")]);

    let hidden = "urn:iki:ledger:secret:item:01hidden#urn:iki:ledger:my-app:comment:01test1";
    let absent = "urn:iki:ledger:my-app:item:01test12#urn:iki:ledger:my-app:comment:01test9";
    for id in [hidden, absent, "MYAPP-12", "", "#"] {
        assert_eq!(
            adapter.refused("T3CommentReactions", json!({ "id": id })),
            format!("The comment `{id}` was not found in the ledgers T3 is shown.")
        );
    }

    for code in ["SECRET", "NOSUCH"] {
        let mut list = listing(json!({}));
        list["filter"]["team"]["key"]["eq"] = json!(code);
        assert_eq!(
            adapter.refused("T3Issues", list),
            format!(
                "T3 is shown no ledger with the code `{code}`. It is shown those that have a code \
                 and that gonk lets this adapter read."
            )
        );
        let team = adapter.data("T3Team", json!({ "key": code }));
        assert_eq!(team["teams"]["nodes"], json!([]));
    }
}

#[test]
fn a_read_that_failed_is_an_error_and_never_an_empty_list() {
    let mut gonk = FakeGonk::holding(vec![item(12, "An item")]);
    let sentence = "gonk is not running.".to_string();
    gonk.fails = Some(GonkError::new(sentence.clone()));
    let adapter = Adapter::start(gonk);
    for (operation, variables) in [
        ("T3Issues", listing(json!({}))),
        ("T3Issues", listing(json!({ "or": number("12", 12) }))),
        ("T3Issue", json!({ "id": "MYAPP-12", "comments": 50 })),
        ("T3Comments", json!({ "id": "MYAPP-12", "first": 50 })),
        ("T3Team", json!({ "key": "MYAPP" })),
        ("T3IssueReactions", json!({ "id": "MYAPP-12" })),
    ] {
        assert_eq!(
            adapter.refused(operation, variables),
            sentence,
            "{operation}"
        );
    }
}

#[test]
fn a_team_has_the_labels_of_its_items_and_six_states() {
    let mut items: Vec<_> = (1..=3).map(|n| item(n, "An item")).collect();
    items[0].labels = vec!["ui".into(), "bug".into()];
    items[1].labels = vec!["bug".into()];
    items[1].status = Status::Closed;
    let adapter = Adapter::start(FakeGonk::holding(items));
    let data = adapter.data("T3Team", json!({ "key": "MYAPP" }));
    let team = &data["teams"]["nodes"][0];
    let last = json!({ "hasNextPage": false, "endCursor": null });
    let label = |name: &str| {
        json!({
            "id": format!("label:{name}"), "name": name, "color": "#6b7280", "description": null,
        })
    };
    assert_eq!(team["id"], "my-app");
    assert_eq!(team["key"], "MYAPP");
    assert_eq!(team["states"]["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(team["states"]["pageInfo"], last);
    let labels = json!({ "nodes": [label("bug"), label("ui")], "pageInfo": last });
    assert_eq!(team["labels"], labels);
    let none = json!({ "nodes": [], "pageInfo": last });
    // The viewer and nobody else, so T3's menu offers only "you".
    let robin = json!({
        "id": "author:robin", "name": "robin", "displayName": "robin", "email": "",
        "avatarUrl": null,
    });
    assert_eq!(
        team["members"],
        json!({ "nodes": [robin], "pageInfo": last })
    );
    assert_eq!(team["templates"], json!({ "nodes": [] }));
    assert_eq!(data["issueLabels"], none);
    assert!(adapter.gonk.pages().is_empty());
    assert_eq!(adapter.gonk.asked.load(Ordering::SeqCst), 2);
}

/// T3 says "More labels exist than are listed here." when the page has a next one.
#[test]
fn a_label_list_that_was_cut_short_says_so() {
    let more = |items: u64, labels: u64| {
        let items = (1..=items)
            .map(|n| Item {
                labels: vec![format!("l{:03}", n % labels)],
                ..item(n, "An item")
            })
            .collect();
        let adapter = Adapter::start(FakeGonk::holding(items));
        let data = adapter.data("T3Team", json!({ "key": "MYAPP" }));
        let labels = &data["teams"]["nodes"][0]["labels"];
        let count = labels["nodes"].as_array().unwrap().len();
        (count, labels["pageInfo"]["hasNextPage"].as_bool().unwrap())
    };
    assert_eq!(more(500, 250), (250, false));
    assert_eq!(more(5000, 3), (3, false));
    assert_eq!(more(300, 251), (250, true));
}

#[test]
fn an_argument_that_would_change_nothing_is_refused() {
    let adapter = Adapter::start(FakeGonk::holding(vec![item(1, "An item")]));
    let refused = |query: &str| {
        let reply = adapter.call().query(query).send();
        assert_eq!(reply.status, 200);
        reply.refusal().to_string()
    };
    let size = "`first` must be from 1 to 250.";
    let teams = "Teams are filtered by `key.eq` and nothing else.";
    let global = "The only labels listed outside a team are those with `team.null` true.";
    let null = "This adapter reads no `null` in a filter.";
    let issue = |field: &str| format!("query T3Issue{{issue(id:\"MYAPP-1\"){{{field}}}}}");
    let labels = |filter: &str| {
        format!("query T3Team{{issueLabels(first:1,filter:{filter}){{nodes{{id}}}}}}")
    };
    for (query, sentence) in [
        (
            issue("comments(first:1,orderBy:updatedAt){nodes{id}}"),
            "Comments are listed by `createdAt` and nothing else.",
        ),
        (
            issue("comments(first:0,orderBy:createdAt){nodes{id}}"),
            size,
        ),
        (issue("labels(first:251){nodes{id}}"), size),
        (issue("attachments(first:0){nodes{url}}"), size),
        (issue("history(first:0,orderBy:createdAt){nodes{id}}"), size),
        (issue("team{states(first:0){nodes{id}}}"), size),
        (issue("team{members(first:0){nodes{id}}}"), size),
        (issue("team{labels(first:0){nodes{id}}}"), size),
        (
            "query T3Team{teams(first:1,filter:{}){nodes{id}}}".into(),
            teams,
        ),
        (
            "query T3Team{teams(first:1,filter:{key:{in:[\"MYAPP\"]}}){nodes{id}}}".into(),
            teams,
        ),
        (
            "query T3Team{teams(first:1,filter:{key:null}){nodes{id}}}".into(),
            null,
        ),
        (labels("{}"), global),
        (labels("{team:{null:false}}"), global),
        (labels("{team:{null:true},name:{eq:\"bug\"}}"), global),
        (labels("{team:{null:null}}"), null),
    ] {
        assert_eq!(refused(&query), sentence, "{query}");
    }
    let mut none = listing(json!({}));
    none["first"] = json!(0);
    assert_eq!(adapter.refused("T3Issues", none), size);
}

#[test]
fn a_list_never_reads_its_items_one_by_one() {
    let items = (1..=50)
        .map(|n| Item {
            comments: comments(3),
            labels: vec!["bug".into()],
            ..item(n, "An item")
        })
        .collect();
    let adapter = Adapter::start(FakeGonk::holding(items));
    let list = |nodes: &str| {
        format!(
            "query T3Issues{{issues(first:50,filter:{{team:{{key:{{eq:\"MYAPP\"}}}}}},\
             orderBy:updatedAt){{nodes{{{nodes}}}}}}}"
        )
    };
    let asked = |query: String| {
        let before = adapter.gonk.asked.load(Ordering::SeqCst);
        let reply = adapter.call().query(&query).send();
        (reply, adapter.gonk.asked.load(Ordering::SeqCst) - before)
    };
    // Neither is in the list, and neither looks empty.
    for (field, name) in [
        ("description", "description"),
        ("comments(first:1,orderBy:createdAt){nodes{id}}", "comments"),
    ] {
        let (reply, reads) = asked(list(field));
        let sentence = format!("A list of issues has no `{name}`. Ask for one issue at a time.");
        assert_eq!(reply.refusal(), sentence);
        assert_eq!(reads, 2);
    }
    // The labels of the ledger are one read more, however many issues ask for them.
    let (reply, reads) = asked(list(
        "team{labels(first:5){nodes{name}}} labels{nodes{name}}",
    ));
    assert!(reply.body.get("errors").is_none(), "{}", reply.body);
    assert_eq!(reads, 3);
}

#[test]
fn one_request_makes_three_reads_at_most() {
    let ledgers: Vec<_> = (0..20).map(|n| format!("l{n}")).collect();
    let gonk = || {
        let mut gonk = FakeGonk::holding((1..=50).map(|n| item(n, "An item 12")).collect());
        let teams = gonk.teams.as_mut().unwrap();
        teams.extend(ledgers.iter().map(|ledger| Team {
            ledger: ledger.clone(),
            code: ledger.to_uppercase(),
        }));
        gonk
    };
    let too_many =
        "This query needs more than 3 reads of gonk, the most this adapter makes for one.";
    let many = |field: fn(usize) -> String| -> String {
        (1..=20).map(|n| format!("a{n}:{} ", field(n))).collect()
    };
    // A refusal answers at once, and the reads already given out run on threads of their own, so
    // they may be counted after it. Each query that is refused has a gonk of its own, so that a
    // late read is counted against it and no other, until the end of the test.
    let refused = [
        format!("query T3Issue{{{}}}", many(|n| format!("issue(id:\"MYAPP-{n}\"){{id}}"))),
        format!(
            "query T3Issues{{{}}}",
            many(|n| format!(
                "issues(first:{n},filter:{{team:{{key:{{eq:\"MYAPP\"}}}}}},orderBy:createdAt)\
                 {{nodes{{id}}}}"
            ))
        ),
        "query T3Team{teams(first:250){nodes{...F}}} fragment F on Team{labels(first:1){nodes{id}}}"
            .to_string(),
    ]
    .map(|query| {
        let adapter = Adapter::start(gonk());
        let reply = adapter.call().query(&query).send();
        assert_eq!(reply.refusal(), too_many);
        (adapter, MAX_READS_PER_REQUEST)
    });
    // Nothing is read for an answer that is an error already.
    let failed = {
        let adapter = Adapter::start(gonk());
        let failed = "query T3Issue{teams(first:0){nodes{id}} issue(id:\"MYAPP-1\"){id}}";
        let reply = adapter.call().query(failed).send();
        assert_eq!(reply.refusal(), "`first` must be from 1 to 250.");
        (adapter, 0)
    };
    let refused: Vec<_> = refused.into_iter().chain([failed]).collect();
    let reads = |adapter: &Adapter| adapter.gonk.asked.load(Ordering::SeqCst);
    // Wait for the reads each was given, with a limit.
    let deadline = Instant::now() + Duration::from_secs(5);
    for (adapter, given) in &refused {
        while reads(adapter) < *given && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(reads(adapter), *given);
    }

    let adapter = Adapter::start(gonk());
    let asked = |query: &str| {
        let before = adapter.gonk.asked.load(Ordering::SeqCst);
        let reply = adapter.call().query(query).send();
        (reply, adapter.gonk.asked.load(Ordering::SeqCst) - before)
    };
    // The same read under twenty names is one.
    let same = many(|_| {
        "issue(id:\"MYAPP-1\"){title comments(first:1,orderBy:createdAt){nodes{id}}}".into()
    });
    let (reply, reads_made) = asked(&format!("query T3Issue{{{same}}}"));
    assert_eq!(reply.body["data"]["a20"]["title"], "An item 12");
    assert_eq!(reads_made, 2);
    // T3's own longest takes three, and is answered.
    let before = adapter.gonk.asked.load(Ordering::SeqCst);
    adapter.data("T3Issues", listing(json!({ "or": number("12", 12) })));
    let reads_made = adapter.gonk.asked.load(Ordering::SeqCst) - before;
    assert_eq!(reads_made, MAX_READS_PER_REQUEST);

    // However late a read came, none came beyond what each refused query was given.
    for (adapter, given) in &refused {
        assert_eq!(reads(adapter), *given);
    }
}

/// A few kilobytes of query could ask for a long text a thousand times.
#[test]
fn an_answer_that_would_be_too_large_is_refused_and_not_made() {
    let long = Item {
        body: "x".repeat(1024 * 1024),
        comments: comments(250),
        labels: (0..250).map(|n| format!("label-{n}")).collect(),
        ..item(1, "Long")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![long]));
    let issue = |fields: String| format!("query T3Issue{{issue(id:\"MYAPP-1\"){{{fields}}}}}");
    let aliases = |field: &str| {
        (0..900)
            .map(|n| format!("a{n}:{field} "))
            .collect::<String>()
    };
    let sentence = format!(
        "The answer comes to more than {} KiB, the most this adapter sends.",
        MAX_REPLY / 1024
    );
    let through = |inside: &str| {
        let comments = "comments(first:250,orderBy:createdAt){nodes{issue{";
        format!("{comments}{inside}}}}}}}")
    };
    for fields in [
        aliases("description"),
        through(&through("id")),
        // The lists are made even when nothing in them is asked for.
        through("labels(first:250){pageInfo{hasNextPage}}"),
        through("comments(first:250,orderBy:createdAt){pageInfo{hasNextPage}}"),
    ] {
        let began = Instant::now();
        let reply = adapter.call().query(&issue(fields.clone())).send();
        assert_eq!(reply.refusal(), sentence, "{:.80}", fields);
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "{:?}",
            began.elapsed()
        );
    }
    // Three times is inside the bound.
    let reply = adapter
        .call()
        .query(&issue("a:description b:description c:description".into()));
    let reply = reply.send();
    assert_eq!(
        reply.body["data"]["issue"]["c"].as_str().unwrap().len(),
        1024 * 1024
    );
}

/// The reads of one request wait together for as long as one alone would.
#[test]
fn a_request_is_not_waited_for_longer_because_it_reads_more() {
    let mut gonk = FakeGonk::holding(vec![item(12, "An item")]);
    gonk.takes = Duration::from_millis(700);
    gonk.patience = Duration::from_secs(1);
    let adapter = Adapter::start(gonk);
    let began = Instant::now();
    let refused = adapter.refused("T3Issue", json!({ "id": "MYAPP-12", "comments": 50 }));
    assert_eq!(
        refused,
        "gonk did not answer within 1 seconds. Try again in a moment."
    );
    assert!(began.elapsed() < Duration::from_millis(1_400));
}

#[test]
fn closing_dates_follow_the_closing_reason() {
    let date = "2026-12-29T12:34:56Z";
    let items = [Some("done"), Some("duplicate"), None]
        .into_iter()
        .enumerate()
        .map(|(i, reason)| Item {
            status: Status::Closed,
            closed_reason: reason.map(str::to_string),
            closed_at: Some(date.to_string()),
            ..item(i as u64 + 1, "Closed")
        })
        .collect();
    let adapter = Adapter::start(FakeGonk::holding(items));
    let data = adapter.data("T3Issues", listing(json!({})));
    for issue in data["issues"]["nodes"].as_array().unwrap() {
        if issue["number"].as_f64() == Some(1.0) {
            assert_eq!(issue["completedAt"], date);
            assert!(issue["canceledAt"].is_null());
        } else {
            assert!(issue["completedAt"].is_null());
            assert_eq!(issue["canceledAt"], date);
        }
    }
}

#[test]
fn certificates_are_shown_by_names_people_can_read_and_keep_their_ids() {
    let other = format!(
        "urn:iki:host:gonk:client:{}",
        "fedcba987654".repeat(5) + "3210"
    );
    let mut said = comments(2);
    said[0].author = Some(common::PRINCIPAL.to_string());
    said[1].author = Some(other.clone());
    let filed = Item {
        author: Some(other.clone()),
        claim: claimed_by(&other),
        comments: said,
        ..item(12, "Filed by a client")
    };
    let ours = Item {
        author: Some(common::PRINCIPAL.to_string()),
        ..item(13, "Filed by this program")
    };
    let lookalike = Item {
        author: Some("urn:iki:host:gonk:client:not-a-fingerprint".to_string()),
        ..item(14, "Filed under a name")
    };
    let adapter = Adapter::start(FakeGonk::holding(vec![filed, ours, lookalike]));
    let user = |id: &str, name: &str| {
        json!({
            "id": format!("author:{id}"), "name": name, "displayName": name, "email": "",
            "avatarUrl": null,
        })
    };
    let client = user(&other, "client fedcba987654");
    let robin = user(common::PRINCIPAL, "robin");
    let twelve = adapter.data("T3Issue", json!({ "id": "MYAPP-12", "comments": 50 }));
    assert_eq!(twelve["issue"]["creator"], client);
    assert_eq!(twelve["issue"]["assignee"], client);
    let said = &twelve["issue"]["comments"]["nodes"];
    assert_eq!(said[0]["user"], robin);
    assert_eq!(said[1]["user"], client);
    let thirteen = adapter.data("T3Issue", json!({ "id": "MYAPP-13", "comments": 50 }));
    assert_eq!(thirteen["issue"]["creator"], robin);
    // A name that only looks like a certificate's is shown as it was written.
    let fourteen = adapter.data("T3Issue", json!({ "id": "MYAPP-14", "comments": 1 }));
    let lookalike = "urn:iki:host:gonk:client:not-a-fingerprint";
    assert_eq!(fourteen["issue"]["creator"], user(lookalike, lookalike));
}

#[test]
fn deferred_gonk_item_appears_deferred() {
    let value = json!({"number": 1, "iri": "urn:iki:ledger:my-app:item:01test1", "title": "Deferred", "body": "", "status": "open", "closed_reason": null, "labels": [], "author": null, "claim": null, "created": "2026-01-01T00:00:01Z", "modified": "2026-01-01T00:00:01Z", "comments": [], "deferred": true});
    let item: Item = serde_json::from_value(value).unwrap();
    let adapter = Adapter::start(FakeGonk::holding(vec![item]));
    let data = adapter.data("T3Issues", listing(json!({})));
    assert_eq!(data["issues"]["nodes"][0]["state"]["id"], "gonk-deferred");
}

#[test]
fn deferred_does_not_override_claimed_or_closed_states() {
    for deferred in [false, true] {
        let mut rows = one_of_each();
        for row in &mut rows {
            row.deferred = deferred;
        }
        let adapter = Adapter::start(FakeGonk::holding(rows));
        let data = adapter.data(
            "T3Issues",
            listing(json!({"state": {"type": {"nin": CLOSED}}})),
        );
        let nodes = data["issues"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0]["state"]["id"], "gonk-claimed");
        assert_eq!(
            nodes[1]["state"]["id"],
            if deferred {
                "gonk-deferred"
            } else {
                "gonk-open"
            }
        );
        let data = adapter.data(
            "T3Issues",
            listing(json!({"state": {"type": {"in": CLOSED}}})),
        );
        let ids: Vec<_> = data["issues"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["state"]["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "gonk-duplicate",
                "gonk-dropped",
                "gonk-dropped",
                "gonk-dropped",
                "gonk-done"
            ]
        );
    }
}

#[test]
fn missing_deferred_field_defaults_to_false() {
    let value = json!({"number": 1, "iri": "urn:iki:ledger:my-app:item:01test1", "title": "Open", "body": "", "status": "open", "closed_reason": null, "labels": [], "author": null, "claim": null, "created": "2026-01-01T00:00:01Z", "modified": "2026-01-01T00:00:01Z", "comments": []});
    let item: Item = serde_json::from_value(value).unwrap();
    assert!(!item.deferred);
    let adapter = Adapter::start(FakeGonk::holding(vec![item]));
    assert_eq!(
        adapter.data("T3Issues", listing(json!({})))["issues"]["nodes"][0]["state"]["id"],
        "gonk-open"
    );
}
