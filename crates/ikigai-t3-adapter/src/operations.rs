//! Which operations are answered: the ones T3 sends, by the names it gives them.

use async_graphql::parser::types::{DocumentOperations, ExecutableDocument, OperationType};

use crate::text::brief;
use crate::SUPPORTED_T3;

/// The operations of the supported T3, which `tests/t3/` has in full.
pub const QUERIES: [&str; 7] = [
    "T3Viewer",
    "T3Issues",
    "T3Issue",
    "T3Comments",
    "T3Team",
    "T3IssueReactions",
    "T3CommentReactions",
];
pub const MUTATIONS: [&str; 5] = [
    "T3IssueCreate",
    "T3IssueUpdate",
    "T3CommentCreate",
    "T3ReactionCreate",
    "T3ReactionDelete",
];

/// Refuses a document with any operation T3 does not send. It goes by the parsed operation's kind
/// and name. What a known operation asks for is the schema's to check, and [`crate::schema`] bounds
/// what it may cost.
pub fn check(document: &ExecutableDocument) -> Result<(), String> {
    let DocumentOperations::Multiple(operations) = &document.operations else {
        return Err(format!(
            "T3 Code {SUPPORTED_T3} name every operation they send, and this one has no name, so \
             this adapter does not answer it."
        ));
    };
    for (name, operation) in operations {
        let known: &[&str] = match operation.node.ty {
            OperationType::Query => &QUERIES,
            OperationType::Mutation => &MUTATIONS,
            OperationType::Subscription => &[],
        };
        if !known.contains(&name.as_str()) {
            return Err(format!(
                "T3 sent the {} `{}`, which T3 Code {SUPPORTED_T3} do not send, so this adapter \
                 does not answer it. If T3 was updated, update this adapter too.",
                operation.node.ty,
                brief(name)
            ));
        }
    }
    Ok(())
}
