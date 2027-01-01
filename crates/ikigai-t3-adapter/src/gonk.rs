//! What the adapter reads and writes through gonk, as traits, so the door and the
//! schema are tested without one.

use crate::items::{Ask, Claim, CommentPage, Item, Page};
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

/// A state T3 can request, or the assignee it can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    /// The state "Claimed", or `assigneeId` set to the viewer.
    Claimed,
    Done,
    Duplicate,
    Wontfix,
    /// `assigneeId: null`.
    Unassigned,
}

/// The one write a state change makes, decided from the item read just before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `close` with this reason.
    Close(&'static str),
    Reopen,
    /// `claim` with this holder: the viewer, or, to renew a claim of our own, the holder read.
    Claim {
        holder: String,
    },
    /// The Delete of `claim`. `from` is the principal gonk recorded, and the holder only when it
    /// recorded none. A name is not enough: gonk lets a certificate that can also close release
    /// any claim whose holder has that name, whoever took it.
    Release {
        from: String,
    },
}

impl Action {
    /// A short name, for a log and for a test.
    pub fn name(&self) -> String {
        match self {
            Action::Close(reason) => reason.to_string(),
            Action::Reopen => "reopen".to_string(),
            Action::Claim { holder } => format!("claim as {holder}"),
            Action::Release { from } => format!("release from {from}"),
        }
    }
}

/// Whether a claim is this program's own: the principal gonk recorded is this program's
/// certificate, or gonk recorded none and the holder is the viewer.
pub fn is_own(claim: &Claim, viewer: &str, principal: &str) -> bool {
    match &claim.principal {
        Some(recorded) => recorded == principal,
        None => claim.holder == viewer,
    }
}

/// Refuses a write to another person's claim, by the holder's name.
fn claimed_by_another(claim: &Claim, viewer: &str, what: &str) -> GonkError {
    GonkError::new(format!(
        "This item is claimed by {}, so nothing was written. {what}",
        brief(&shown_holder(claim, viewer))
    ))
}

/// The holder's name. Under the viewer's own name it says which certificate, or the person reads
/// that only they can release what they are being refused.
fn shown_holder(claim: &Claim, viewer: &str) -> String {
    match &claim.principal {
        Some(principal) if claim.holder == viewer => {
            format!(
                "{viewer} from another certificate, {}",
                certificate_name(principal)
            )
        }
        _ => claim.holder.clone(),
    }
}

/// A principal gonk recorded for a certificate as `client` and the first 12 characters of its
/// fingerprint, which `ikigai-gonk client list` shows. Anything else is returned as it is.
pub fn certificate_name(recorded: &str) -> String {
    match recorded.strip_prefix(crate::quic::PRINCIPAL) {
        Some(fingerprint)
            if fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            format!("client {}", &fingerprint[..12])
        }
        _ => recorded.to_string(),
    }
}

/// Decide on a write from the item read immediately before it. `principal` is the IRI gonk gives
/// this program's certificate. `None` is a change already made, which writes nothing.
pub fn state_change(
    item: &Item,
    state: State,
    viewer: &str,
    principal: &str,
) -> Result<Option<Action>, GonkError> {
    use crate::items::Status;
    let closed = item.status == Status::Closed;
    let own = |claim: &Claim| is_own(claim, viewer, principal);
    let awaits = item.awaiting.as_deref() == Some("dispatcher");
    match state {
        State::Open if !closed && item.deferred && item.claim.is_none() => {
            return Err(GonkError::new(
                "Resume this item in gonk, so nothing was written.",
            ));
        }
        State::Claimed => {
            if closed {
                return Err(GonkError::new(
                    "A closed item cannot be claimed, so nothing was written. Reopen it first.",
                ));
            }
            if let Some(claim) = item.claim.as_ref().filter(|c| !own(c)) {
                return Err(claimed_by_another(
                    claim,
                    viewer,
                    "Only they can release it, on gonk's page.",
                ));
            }
            if awaits {
                return Err(GonkError::new(
                    "This item awaits its dispatcher, so nothing was written. Claim it on gonk's \
                     page.",
                ));
            }
            let holder = item.claim.as_ref().map_or(viewer, |own| &own.holder);
            return Ok(Some(Action::Claim {
                holder: holder.to_string(),
            }));
        }
        State::Unassigned | State::Open if !closed || state == State::Unassigned => {
            let Some(claim) = &item.claim else {
                return Ok(None);
            };
            if !own(claim) {
                return Err(claimed_by_another(
                    claim,
                    viewer,
                    "Only they can release it, on gonk's page.",
                ));
            }
            return Ok(Some(Action::Release {
                from: claim.principal.as_ref().unwrap_or(&claim.holder).clone(),
            }));
        }
        _ => {}
    }
    if closed {
        if state == State::Open {
            return Ok(Some(Action::Reopen));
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
    if let Some(claim) = item.claim.as_ref().filter(|c| !own(c)) {
        return Err(claimed_by_another(
            claim,
            viewer,
            "Release the claim on gonk's page first.",
        ));
    }
    if awaits {
        return Err(GonkError::new(
            "This item awaits its dispatcher, so nothing was written. Close it on gonk's page.",
        ));
    }
    Ok(Some(Action::Close(match state {
        State::Done => "done",
        State::Duplicate => "duplicate",
        _ => "wontfix",
    })))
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

    /// The whole item, with its text and its comments. `id` is its number or the last part of its
    /// IRI. `None` is gonk's word that there is no such item, and never a read that failed.
    ///
    /// A gonk with comment pages gives only the newest page of comments, and says in
    /// [`Item::comments_total`] and [`Item::older`] that there are more. An older gonk gives every
    /// comment.
    fn item(&self, ledger: &str, id: &str) -> Result<Option<Item>, GonkError>;

    /// At most `limit` comments of the item `item` (its IRI), older than the comment `before`
    /// (its IRI), from a gonk with comment pages.
    fn comments(
        &self,
        ledger: &str,
        item: &str,
        before: &str,
        limit: usize,
    ) -> Result<CommentPage, GonkError>;
}

/// gonk's own list of ledgers, before any has a code.
pub trait Inventory: Send + Sync + 'static {
    /// The name of every ledger the adapter's grant reads, as gonk wrote it.
    fn names(&self) -> Result<Vec<String>, GonkError>;
}
