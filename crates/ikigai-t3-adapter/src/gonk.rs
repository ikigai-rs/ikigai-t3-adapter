//! What the adapter reads from gonk, as traits, so the door and the schema are tested without one.

/// A ledger the adapter may read, with the short code T3 shows for it. T3 calls this a team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    /// The ledger's name in gonk.
    pub ledger: String,
    /// The prefix of its issue keys, such as `MYAPP` in `MYAPP-12`.
    pub code: String,
}

/// Why gonk could not answer: one sentence for a person. T3 shows it in its panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GonkError(pub String);

/// The reads the adapter makes. A call may block; the schema makes it off the async workers, a few
/// at a time, and stops waiting for one that takes too long.
///
/// There is no write here, and a read-only adapter adds none.
pub trait Gonk: Send + Sync + 'static {
    /// Every ledger T3 is shown, in any order.
    fn teams(&self) -> Result<Vec<Team>, GonkError>;
}

/// gonk's own list of ledgers, before any has a code.
pub trait Inventory: Send + Sync + 'static {
    /// The name of every ledger the adapter's grant reads, as gonk wrote it.
    fn names(&self) -> Result<Vec<String>, GonkError>;
}
