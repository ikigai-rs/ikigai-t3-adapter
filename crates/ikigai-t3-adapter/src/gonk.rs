//! What the adapter reads from gonk, as a trait, so the door and the schema are tested without one.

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

/// The reads the adapter makes. A call may block; the schema makes it off the async workers.
///
/// There is no write here, and a read-only adapter adds none.
pub trait Gonk: Send + Sync + 'static {
    /// Every ledger the adapter's grant reads, in any order.
    fn teams(&self) -> Result<Vec<Team>, GonkError>;
}

/// The gonk this version has: none. The connection is the next step, and until then T3 is told so
/// instead of being shown an empty list.
pub struct NotConnected;

/// What T3 shows while there is no connection to gonk.
pub const NOT_CONNECTED: &str = "This version of ikigai-t3-adapter cannot connect to gonk yet.";

impl Gonk for NotConnected {
    fn teams(&self) -> Result<Vec<Team>, GonkError> {
        Err(GonkError(NOT_CONNECTED.to_string()))
    }
}
