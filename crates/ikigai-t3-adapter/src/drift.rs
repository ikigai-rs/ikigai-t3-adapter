//! Notices when T3 sends one of its operations in a form the supported releases do not.
//!
//! Each operation is compared by the SHA-256 of its parsed document, not its text: the operation
//! and the fragments it uses, as the library's AST holds them, with every source position left
//! out. So spacing, comments and the order of fragments make no difference, and a changed field,
//! argument or variable does.
//!
//! A known operation in a new form is still answered if the schema validates it, and the log says
//! so once for each new form. One that does not validate is refused with the library's reason,
//! after a sentence that names the supported releases.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use async_graphql::extensions::{Extension, ExtensionContext, ExtensionFactory, NextValidation};
use async_graphql::parser::parse_query;
use async_graphql::parser::types::{
    DocumentOperations, ExecutableDocument, OperationDefinition, Selection, SelectionSet,
};
use async_graphql::{ServerError, ValidationResult};
use sha2::{Digest, Sha256};
use std::sync::Arc;

use crate::text::{brief, log};
use crate::SUPPORTED_T3;

/// T3's own operations, copied from the pinned release. The supported releases send the same.
const PINNED: &str = include_str!("../tests/t3/v0.1.17/LinearApi.graphql");

/// The most new forms remembered, so that a client with the key cannot grow the set without end.
/// Past it, a new form is answered as before and not logged again.
const MAX_SEEN: usize = 256;

/// The digest of each pinned operation, by its name.
fn pinned() -> &'static HashMap<String, [u8; 32]> {
    static PINNED_DIGESTS: OnceLock<HashMap<String, [u8; 32]>> = OnceLock::new();
    PINNED_DIGESTS.get_or_init(|| {
        let document = parse_query(PINNED).expect("T3's pinned operations parse");
        let DocumentOperations::Multiple(operations) = &document.operations else {
            unreachable!("T3 names every operation");
        };
        operations
            .iter()
            .map(|(name, operation)| (name.to_string(), digest(name, &operation.node, &document)))
            .collect()
    })
}

/// The digests of the forms already logged.
fn seen() -> &'static Mutex<HashSet<[u8; 32]>> {
    static SEEN: OnceLock<Mutex<HashSet<[u8; 32]>>> = OnceLock::new();
    SEEN.get_or_init(Mutex::default)
}

/// The sentence logged the first time a form of `name` is seen.
pub fn changed(name: &str) -> String {
    format!(
        "T3 sent its operation `{}` in a form T3 Code {SUPPORTED_T3} do not send. It is answered \
         if it is valid, and refused with the reason if not. If T3 was updated, update this \
         adapter too. Each new form is said once.",
        brief(name)
    )
}

/// Logs each operation of a document whose form is not the pinned one, once per form. The
/// operations are known by name already ([`crate::operations::check`]).
pub fn notice(document: &ExecutableDocument) {
    for (name, operation) in document.operations.iter() {
        let Some(name) = name else { continue };
        let sent = digest(name, &operation.node, document);
        if pinned().get(name.as_str()) == Some(&sent) {
            continue;
        }
        let mut seen = seen().lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() < MAX_SEEN && seen.insert(sent) {
            log(&changed(name));
        }
    }
}

/// Whether every operation of a document is in its pinned form.
pub fn is_pinned(document: &ExecutableDocument) -> bool {
    document.operations.iter().all(|(name, operation)| {
        name.is_some_and(|name| {
            pinned().get(name.as_str()) == Some(&digest(name, &operation.node, document))
        })
    })
}

/// The SHA-256 of an operation's name, its definition and the fragments it uses, by name.
fn digest(name: &str, operation: &OperationDefinition, document: &ExecutableDocument) -> [u8; 32] {
    let mut used = Vec::new();
    spreads(&operation.selection_set.node, document, &mut used);
    used.sort();
    let fragments: Vec<_> = used
        .iter()
        .filter_map(|name| Some((name, &document.fragments.get(*name)?.node)))
        .collect();
    let form = serde_json::to_value((name, operation, fragments)).map(unplaced);
    // The AST always serializes; a form that did not is never the pinned one.
    let bytes = form.map(|form| form.to_string()).unwrap_or_default();
    Sha256::digest(bytes.as_bytes()).into()
}

/// Every fragment a selection uses, through the fragments it uses. The document was bounded and
/// checked for a fragment that contains itself before it gets here.
fn spreads<'a>(set: &'a SelectionSet, document: &'a ExecutableDocument, used: &mut Vec<&'a str>) {
    for selection in &set.items {
        match &selection.node {
            Selection::Field(field) => spreads(&field.node.selection_set.node, document, used),
            Selection::InlineFragment(inline) => {
                spreads(&inline.node.selection_set.node, document, used)
            }
            Selection::FragmentSpread(spread) => {
                let name = spread.node.fragment_name.node.as_str();
                if !used.contains(&name) {
                    used.push(name);
                    if let Some(fragment) = document.fragments.get(name) {
                        spreads(&fragment.node.selection_set.node, document, used);
                    }
                }
            }
        }
    }
}

/// The serialized AST with each node in place of its `{"pos": …, "node": …}`.
fn unplaced(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(mut map) if is_positioned(&map) => {
            unplaced(map.remove("node").unwrap_or_default())
        }
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, unplaced(v))).collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(unplaced).collect()),
        other => other,
    }
}

fn is_positioned(map: &serde_json::Map<String, serde_json::Value>) -> bool {
    let place = map.get("pos").and_then(|pos| pos.as_object());
    map.len() == 2
        && map.contains_key("node")
        && place.is_some_and(|p| p.len() == 2 && p.contains_key("line") && p.contains_key("column"))
}

/// The start of the answer to a document the schema does not validate.
pub fn invalid() -> String {
    format!("This adapter, for T3 Code {SUPPORTED_T3}, cannot answer this query:")
}

/// Puts [`invalid`] before each of the library's reasons a document does not validate.
pub struct Validation;

impl ExtensionFactory for Validation {
    fn create(&self) -> Arc<dyn Extension> {
        Arc::new(Validation)
    }
}

#[async_graphql::async_trait::async_trait]
impl Extension for Validation {
    async fn validation(
        &self,
        ctx: &ExtensionContext<'_>,
        next: NextValidation<'_>,
    ) -> Result<ValidationResult, Vec<ServerError>> {
        next.run(ctx).await.map_err(|errors| {
            errors
                .into_iter()
                .map(|mut e| {
                    e.message = format!("{} {}", invalid(), e.message);
                    e
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(query: &str) -> ExecutableDocument {
        parse_query(query).unwrap()
    }

    #[test]
    fn every_pinned_operation_is_its_own_form() {
        assert_eq!(pinned().len(), 12);
        let document = parsed(PINNED);
        assert!(is_pinned(&document));
    }

    #[test]
    fn spacing_comments_and_fragment_order_are_not_a_change() {
        let one = "query Q { a { ...F ...G } } fragment F on T { b } fragment G on T { c }";
        let two = "fragment G on T{c}\n# note\nquery Q{a{...F,...G}}fragment F on T{  b }";
        let digest_of = |query: &str| {
            let document = parsed(query);
            let (name, operation) = document.operations.iter().next().unwrap();
            digest(name.unwrap(), &operation.node, &document)
        };
        assert_eq!(digest_of(one), digest_of(two));
        for changed in [
            "query Q { a { ...F ...G } } fragment F on T { b } fragment G on T { d }",
            "query Q { a { ...G ...F } } fragment F on T { b } fragment G on T { c }",
            "query R { a { ...F ...G } } fragment F on T { b } fragment G on T { c }",
            "query Q($v: Int) { a { ...F ...G } } fragment F on T { b } fragment G on T { c }",
        ] {
            assert_ne!(digest_of(one), digest_of(changed), "{changed}");
        }
    }
}
