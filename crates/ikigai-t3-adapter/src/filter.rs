//! T3's issue filter, turned into what gonk can be asked for.
//!
//! T3 v0.1.17 builds its filter in one way (`LinearIssueTracker.ts`, `listIssues`), and Linear's
//! language allows many more. What gonk cannot be asked for is refused with a sentence. Nothing is
//! dropped, because a list that ignores half of its filter looks like an answer.

use async_graphql::Value;
use serde_json::json;

use crate::items::{Ask, Item, Sort, Status, MAX_NUMBER};
use crate::schema::{IssueFilter, IssueLabelCollectionFilter, NullableUserFilter};
use crate::schema::{StringComparator, TeamFilter, WorkflowStateFilter};
use crate::text::brief;

/// Linear's types of the states T3 calls closed.
const CLOSED: [&str; 3] = ["completed", "canceled", "duplicate"];

const ONE_LEDGER: &str = "An issue list is of one ledger, named by `team.key.eq`.";
const STATES: &str = "gonk items are open or closed, so the only state filters are `in` and `nin` \
                      with completed, canceled and duplicate.";
const HOLDER: &str = "An assignee is filtered by `displayName.eq` and nothing else.";
const LABEL: &str = "Labels are filtered by `some.name.eq` and nothing else.";
const SEARCH: &str = "The only search is the one T3 sends: `or` of one text in `title` and in \
                      `description`, with or without one `number`.";

/// What a filter asks for. Everything in it must hold at once.
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    /// The ledger's code.
    pub code: String,
    status: Option<Status>,
    holder: Option<String>,
    labels: Vec<String>,
    search: Option<Search>,
    /// Two people were asked for, and an item has one claim at most.
    pub nothing: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Search {
    text: String,
    /// The item with this number is found too, whatever its text.
    number: Option<u64>,
}

impl Wanted {
    /// `sent` is the same filter as it arrived. `IssueFilter` reads a `null` as nothing at all, so
    /// only `sent` shows it.
    pub fn read(filter: IssueFilter, sent: &Value) -> Result<Wanted, String> {
        no_null(sent)?;
        let mut wanted = Wanted::default();
        wanted.add(filter)?;
        if wanted.code.is_empty() {
            return Err(ONE_LEDGER.to_string());
        }
        // In one order, so that the same filter always makes the same list.
        wanted.labels.sort();
        wanted.labels.dedup();
        Ok(wanted)
    }

    /// Recursion follows the depth of the filter, which [`crate::document`] bounds.
    fn add(&mut self, filter: IssueFilter) -> Result<(), String> {
        let IssueFilter {
            team,
            state,
            assignee,
            creator,
            subscribers,
            labels,
            title,
            description,
            number,
            and,
            or,
        } = filter;
        if let Some(team) = team {
            let code = code(team).ok_or(ONE_LEDGER)?;
            if !self.code.is_empty() && self.code != code {
                return Err(ONE_LEDGER.to_string());
            }
            self.code = code;
        }
        if let Some(state) = state {
            let status = status(state).ok_or(STATES)?;
            if self.status.is_some_and(|other| other != status) {
                return Err(STATES.to_string());
            }
            self.status = Some(status);
        }
        if let Some(assignee) = assignee {
            let holder = holder(assignee)?;
            self.nothing |= self.holder.as_ref().is_some_and(|other| *other != holder);
            self.holder = Some(holder);
        }
        if creator.is_some() {
            return Err(
                "The gonk adapter cannot filter by author: gonk's list of items has no \
                        author filter."
                    .to_string(),
            );
        }
        if subscribers.is_some() {
            return Err(
                "The gonk adapter cannot filter by who was mentioned: gonk items have no \
                 subscribers."
                    .to_string(),
            );
        }
        if let Some(labels) = labels {
            self.labels.push(label(labels)?);
        }
        if title.is_some() || description.is_some() || number.is_some() {
            return Err(SEARCH.to_string());
        }
        if let Some(or) = or {
            let search = search(or).ok_or(SEARCH)?;
            if self.search.as_ref().is_some_and(|other| *other != search) {
                return Err(SEARCH.to_string());
            }
            self.search = Some(search);
        }
        and.into_iter()
            .flatten()
            .try_for_each(|part| self.add(part))
    }

    pub fn number(&self) -> Option<u64> {
        self.search.as_ref()?.number
    }

    /// Whether the item found by its number belongs in the list: it need not hold the text, and
    /// must be everything else.
    pub fn admits(&self, item: &Item) -> bool {
        let holder = item.claim.as_ref().map(|claim| &claim.holder);
        !self.nothing
            && self.status.is_none_or(|status| status == item.status)
            && self.holder.as_ref().is_none_or(|name| Some(name) == holder)
            && self.labels.iter().all(|label| item.labels.contains(label))
    }

    /// The first page of what gonk is asked for in this ledger.
    pub fn ask(&self, ledger: &str, sort: Sort, limit: usize) -> Ask {
        Ask {
            ledger: ledger.to_string(),
            status: self.status,
            holder: self.holder.clone(),
            labels: self.labels.clone(),
            // Every text holds the empty one.
            text: self
                .search
                .as_ref()
                .map(|s| s.text.clone())
                .filter(|t| !t.is_empty()),
            sort,
            limit,
            offset: 0,
        }
    }

    /// What a cursor of this list is bound to: all that decides which items it has, and where.
    pub fn describe(&self, ledger: &str, sort: Sort) -> String {
        json!({
            "items": ledger,
            "status": self.status.map(|status| match status {
                Status::Open => "open",
                Status::Closed => "closed",
            }),
            "holder": self.holder,
            "labels": self.labels,
            "text": self.search.as_ref().map(|search| &search.text),
            "number": self.number(),
            "sort": match sort {
                Sort::Created => "created",
                Sort::Modified => "modified",
            },
        })
        .to_string()
    }
}

/// Refuses a `null` in a filter. Linear gives some of them a meaning, and none is "no filter".
pub fn no_null(sent: &Value) -> Result<(), String> {
    match sent {
        Value::Null => Err("This adapter reads no `null` in a filter.".to_string()),
        Value::List(list) => list.iter().try_for_each(no_null),
        Value::Object(fields) => fields.values().try_for_each(no_null),
        _ => Ok(()),
    }
}

/// The code in `{key: {eq: CODE}}`, as every code is written. T3 writes it in capitals too.
pub fn code(filter: TeamFilter) -> Option<String> {
    only_eq(filter.key?)
        .filter(|code| !code.is_empty())
        .map(|code| code.to_ascii_uppercase())
}

fn only_eq(comparator: StringComparator) -> Option<String> {
    match comparator {
        StringComparator {
            eq: Some(text),
            one_of: None,
            none_of: None,
            contains_ignore_case: None,
        } => Some(text),
        _ => None,
    }
}

fn only_contains(comparator: StringComparator) -> Option<String> {
    match comparator {
        StringComparator {
            eq: None,
            one_of: None,
            none_of: None,
            contains_ignore_case,
        } => contains_ignore_case,
        _ => None,
    }
}

fn status(filter: WorkflowStateFilter) -> Option<Status> {
    let (kinds, status) = match filter.kind? {
        StringComparator {
            eq: None,
            one_of: Some(kinds),
            none_of: None,
            contains_ignore_case: None,
        } => (kinds, Status::Closed),
        StringComparator {
            eq: None,
            one_of: None,
            none_of: Some(kinds),
            contains_ignore_case: None,
        } => (kinds, Status::Open),
        _ => return None,
    };
    let all = CLOSED.iter().all(|kind| kinds.iter().any(|k| k == kind));
    (all && kinds.iter().all(|kind| CLOSED.contains(&kind.as_str()))).then_some(status)
}

fn holder(filter: NullableUserFilter) -> Result<String, String> {
    let name = filter.display_name.and_then(only_eq).ok_or(HOLDER)?;
    // gonk reads these two as questions of its own, and an empty name as nobody's.
    if ["", "any", "none"].contains(&name.as_str()) {
        return Err(format!(
            "gonk cannot be asked for what `{name}` has claimed, because it does not read that as \
             a name."
        ));
    }
    Ok(name)
}

fn label(filter: IssueLabelCollectionFilter) -> Result<String, String> {
    let some = filter
        .some
        .filter(|some| some.team.is_none())
        .ok_or(LABEL)?;
    let name = some.name.and_then(only_eq).ok_or(LABEL)?;
    // gonk takes labels as one text with commas, and trims each.
    if name.is_empty() || name.contains(',') || name.trim() != name {
        return Err(format!(
            "gonk cannot be asked for the label `{}`.",
            brief(&name)
        ));
    }
    Ok(name)
}

fn search(clauses: Vec<IssueFilter>) -> Option<Search> {
    let (mut text, mut also, mut number) = (None, None, None);
    for clause in clauses {
        let IssueFilter {
            title,
            description,
            number: is,
            team: None,
            state: None,
            assignee: None,
            creator: None,
            subscribers: None,
            labels: None,
            and: None,
            or: None,
        } = clause
        else {
            return None;
        };
        // One field in each clause, and each field once.
        match (title, description, is) {
            (Some(title), None, None) if text.is_none() => text = Some(only_contains(title)?),
            (None, Some(description), None) if also.is_none() => {
                also = Some(description.contains_ignore_case?);
            }
            (None, None, Some(is)) if number.is_none() => number = Some(is.eq?),
            _ => return None,
        }
    }
    Some(Search {
        text: text.filter(|text| Some(text) == also.as_ref())?,
        // No item has a number that is not a whole one from 1 up, so none is found by it.
        number: number
            .filter(|n| n.fract() == 0.0 && (1.0..=MAX_NUMBER as f64).contains(n))
            .map(|n| n as u64),
    })
}
