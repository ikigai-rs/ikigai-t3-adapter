//! What the adapter reads from gonk, as traits, so the door and the schema are tested without one.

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

/// The reads the adapter makes. A call may block; the schema makes it off the async workers, a few
/// at a time, and stops waiting for one that takes too long.
///
/// There is no write here, and a read-only adapter adds none.
pub trait Gonk: Items {
    /// Every ledger T3 is shown, in any order.
    fn teams(&self) -> Result<Vec<Team>, GonkError>;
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
