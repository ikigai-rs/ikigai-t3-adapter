//! What the adapter reads and writes through gonk, as traits, so the door and the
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

/// The reads and writes the adapter makes. Calls may block; the schema makes them off the async
/// workers, a few at a time, and stops waiting for one that takes too long.
pub trait Gonk: Items + Comments + GonkState {
    /// Every ledger T3 is shown, in any order.
    fn teams(&self) -> Result<Vec<Team>, GonkError>;
}

/// A state T3 can request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Claimed,
    Done,
    Duplicate,
    Wontfix,
}

/// Decide on a write from the item read immediately before it.
pub fn state_change(
    item: &Item,
    state: State,
    viewer: &str,
    principal: &str,
) -> Result<Option<&'static str>, GonkError> {
    use crate::items::Status;
    if state == State::Claimed || (state == State::Open && item.claim.is_some()) {
        return Err(GonkError::new(
            "Claim or release this item on gonk's page, so nothing was written.",
        ));
    }
    if item.status == Status::Closed {
        if state == State::Open {
            return Ok(Some("reopen"));
        }
        let same = match state {
            State::Done => item.closed_reason.as_deref() == Some("done"),
            State::Duplicate => item.closed_reason.as_deref() == Some("duplicate"),
            State::Wontfix => !matches!(item.closed_reason.as_deref(), Some("done" | "duplicate")),
            _ => false,
        };
        return if same {
            Ok(None)
        } else {
            Err(GonkError::new(
                "Reopen the item first, so nothing was written.",
            ))
        };
    }
    if state == State::Open {
        return Ok(None);
    }
    if let Some(claim) = &item.claim {
        let own = match &claim.principal {
            Some(p) => p == principal,
            None => claim.holder == viewer,
        };
        if !own {
            return Err(GonkError::new(format!("This item is claimed by {}, so nothing was written. Release the claim on gonk's page first.", brief(&claim.holder))));
        }
    }
    if item.awaiting.as_deref() == Some("dispatcher") {
        return Err(GonkError::new(
            "This item awaits its dispatcher, so nothing was written. Close it on gonk's page.",
        ));
    }
    Ok(Some(match state {
        State::Done => "done",
        State::Duplicate => "duplicate",
        State::Wontfix => "wontfix",
        _ => unreachable!(),
    }))
}

/// A state change reads the current item before it writes.
pub trait GonkState: Send + Sync + 'static {
    fn set_state(
        &self,
        ledger: &str,
        item: &str,
        state: State,
        viewer: &str,
    ) -> Result<(), Unwritten>;
}

/// A comment on an item.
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
    /// Distinct label names across open and closed items, in order, up to `limit`.
    fn labels(&self, ledger: &str, limit: usize) -> Result<Vec<String>, GonkError>;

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
