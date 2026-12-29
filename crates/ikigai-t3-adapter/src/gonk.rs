//! What the adapter reads from gonk, and the one thing it writes, as traits, so the door and the
//! schema are tested without one.

use crate::items::{Ask, Item, Page};
use crate::text::brief;

/// A ledger the adapter may read, with the short code T3 shows for it. T3 calls this a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    /// The ledger's name in gonk.
    pub ledger: String,
    /// The prefix of its issue keys, such as `MYAPP` in `MYAPP-12`.
    pub code: String,
}

/// Why gonk could not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GonkError {
    /// One sentence for a person. T3 shows it in its panel.
    pub said: String,
    /// gonk's own error, as it displayed, when the sentence stands for one. It is written to the
    /// log and never shown in T3, where it would ask a person for what they cannot do.
    pub gonk: Option<String>,
}

impl GonkError {
    /// A sentence of this adapter's own, with no error of gonk's behind it.
    pub fn new(said: impl Into<String>) -> GonkError {
        GonkError {
            said: said.into(),
            gonk: None,
        }
    }

    /// The sentence, and gonk's own words after it, for a person at a terminal: `check`, `code
    /// set` and the start of `serve`, where nobody else would have them.
    pub fn in_full(&self) -> String {
        match &self.gonk {
            None => self.said.clone(),
            Some(words) => format!(
                "{} gonk said: {}.",
                self.said,
                brief(words.trim_end_matches('.'))
            ),
        }
    }
}

/// The reads the adapter makes, and its one write. A call may block; the schema makes it off the
/// async workers, a few at a time, and stops waiting for one that takes too long.
///
/// The only write is a comment, in [`Comments`]. Nothing here claims, closes, files or edits, and
/// no other write is added.
pub trait Gonk: Items + Comments {
    /// Every ledger T3 is shown, in any order.
    fn teams(&self) -> Result<Vec<Team>, GonkError>;
}

/// The one write: a comment on an item.
pub trait Comments: Send + Sync + 'static {
    /// Writes `text`, exactly as it is, as a comment on the item whose IRI is `item`, in `ledger`.
    /// The caller has checked that T3 is shown the item. It is sent once at most, and never again.
    fn comment(&self, ledger: &str, item: &str, text: &str) -> Result<(), Unwritten>;
}

/// Why a comment did not come back written, by what is known of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unwritten {
    /// It never reached gonk. The sentence says why, and the caller adds that nothing was
    /// written.
    NotSent(GonkError),
    /// gonk refused it, and the sentence says that nothing was written.
    Refused(GonkError),
    /// It was sent and no answer says what became of it, so it may have been written. The
    /// sentence says so, and to load the issue again before it is written a second time.
    Unknown(GonkError),
}

impl Unwritten {
    pub fn error(&self) -> &GonkError {
        match self {
            Unwritten::NotSent(e) | Unwritten::Refused(e) | Unwritten::Unknown(e) => e,
        }
    }

    /// The sentence T3 shows.
    pub fn said(&self) -> String {
        match self {
            Unwritten::NotSent(e) => format!("{} {NOT_SENT}", e.said),
            Unwritten::Refused(e) | Unwritten::Unknown(e) => e.said.clone(),
        }
    }
}

/// Said after the reason a comment never reached gonk.
pub const NOT_SENT: &str = "The comment was not sent, so nothing was written.";

/// The sentence for a comment that was sent and may have been written, after what happened.
pub fn may_have_been_written(what: &str) -> String {
    format!(
        "{what} after the comment was sent, so it may have been written. Load the issue again to \
         see whether it was, before you write it a second time."
    )
}

/// The items of one ledger. The caller has checked that T3 is shown that ledger.
pub trait Items: Send + Sync + 'static {
    fn page(&self, ask: &Ask) -> Result<Page, GonkError>;

    /// The whole item, with its text and every comment. `id` is its number or the last part of its
    /// IRI. `None` is gonk's word that there is no such item, and never a read that failed.
    fn item(&self, ledger: &str, id: &str) -> Result<Option<Item>, GonkError>;
}

/// gonk's own list of ledgers, before any has a code.
pub trait Inventory: Send + Sync + 'static {
    /// The name of every ledger the adapter's grant reads, as gonk wrote it.
    fn names(&self) -> Result<Vec<String>, GonkError>;
}
