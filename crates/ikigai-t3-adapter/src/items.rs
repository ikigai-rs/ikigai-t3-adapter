//! gonk's items, as much of them as this program uses.
//!
//! `ikigai_ledger::json` has the whole types. They are not used for the reason
//! `codes::is_ledger_name` gives.

use std::sync::Arc;

use serde::Deserialize;

/// The largest whole number that JSON, and so T3, holds exactly.
pub const MAX_NUMBER: u64 = 1 << 53;

/// Which items a list holds, and in what order. gonk is asked for exactly this, and never for the
/// items' text: a list does not show it, and it may be any length.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ask {
    pub ledger: String,
    /// Both when it is `None`.
    pub status: Option<Status>,
    /// Who has claimed the item, exactly.
    pub holder: Option<String>,
    /// Every one of these is on the item.
    pub labels: Vec<String>,
    /// Is in the title or the body, in any case.
    pub text: Option<String>,
    pub sort: Sort,
    /// At least 1, because gonk reads 0 as its own limit.
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Closed,
}

/// The newest first, either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sort {
    Created,
    Modified,
}

/// One page of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Arc<Item>>,
    /// How many items the whole list has.
    pub total: usize,
    /// Items of the ledger that gonk itself cannot read, whatever was asked for.
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Item {
    pub number: u64,
    pub iri: String,
    pub title: String,
    pub body: String,
    pub status: Status,
    #[serde(default)]
    pub deferred: bool,
    pub closed_reason: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub digest: Option<String>,
    /// Who holds the item and what it awaits, as one digest (ikigai-ledger 0.28.6), which a close
    /// sends as `if_claim_digest`. `None` from an older gonk.
    #[serde(default)]
    pub claim_digest: Option<String>,
    #[serde(default)]
    pub awaiting: Option<String>,
    pub labels: Vec<String>,
    pub author: Option<String>,
    pub claim: Option<Claim>,
    pub created: String,
    pub modified: String,
    /// The oldest first.
    pub comments: Vec<Comment>,
    /// The parts gonk left out, which then look empty.
    #[serde(default)]
    pub omitted: Vec<String>,
    /// How many comments the item has, when `comments` holds only the newest of them: a gonk with
    /// comment pages (ikigai-ledger 0.28.6) gives the first page with the item. `None` when
    /// `comments` holds them all.
    #[serde(skip)]
    pub comments_total: Option<usize>,
    /// Where the comments older than `comments` start, in gonk's words: the `before` of the next
    /// page. `None` when there are none.
    #[serde(skip)]
    pub older: Option<String>,
}

impl Item {
    pub fn omits(&self, part: &str) -> bool {
        self.omitted.iter().any(|omitted| omitted == part)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Claim {
    pub holder: String,
    #[serde(default)]
    pub principal: Option<String>,
}

/// One page of an item's comments, from a gonk with comment pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentPage {
    /// The oldest first, as an item lists them.
    pub comments: Vec<Comment>,
    /// How many comments the item has.
    pub total: usize,
    /// The `before` of the page of older comments, or `None` at the end.
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Comment {
    /// The comment's IRI.
    pub id: String,
    pub author: Option<String>,
    pub time: String,
    pub text: String,
}
