//! Bounds on a GraphQL document, checked before the library walks it.
//!
//! The library limits how deep fields nest, but it reads argument values by recursion with no
//! limit: a list nested 400 deep, under a kilobyte, overflows a worker's 2 MiB stack in a debug
//! build, and that aborts the whole process. Its walks also follow every use of a fragment, so a
//! few kilobytes of fragments that each use the next one several times would keep it busy for
//! hours. Both are refused here.

use std::collections::HashMap;

use async_graphql::parser::parse_query;
use async_graphql::parser::types::{ExecutableDocument, Selection, SelectionSet};

/// The most opening brackets a document may hold. Nothing can nest deeper than it has opening
/// brackets, whatever its strings and comments say, so counting them bounds the parser's
/// recursion with no lexer here. T3's largest query has 49.
pub const MAX_BRACKETS: usize = 128;

/// The deepest a field may sit. T3's deepest is 6.
pub const MAX_DEPTH: usize = 15;

/// The most selections a document may come to once every fragment is written out where it is used.
/// T3's largest query comes to 164.
pub const MAX_SELECTIONS: usize = 2_000;

/// Parses a document that is within the bounds, or says in a sentence why not.
pub fn parse(query: &str) -> Result<ExecutableDocument, String> {
    let brackets = query
        .bytes()
        .filter(|b| matches!(b, b'{' | b'[' | b'('))
        .count();
    if brackets > MAX_BRACKETS {
        return Err(format!(
            "The query has {brackets} opening brackets, and this adapter reads at most {MAX_BRACKETS}."
        ));
    }
    // The library's message for this is a drawing of the source with an arrow under the place.
    let document = parse_query(query).map_err(|e| match e.positions().next() {
        Some(at) => format!(
            "The query is not valid GraphQL at line {}, column {}.",
            at.line, at.column
        ),
        None => "The query is not valid GraphQL.".to_string(),
    })?;
    let size = measure(&document)?;
    if size.depth > MAX_DEPTH {
        return Err(format!(
            "The query nests {} levels deep, and this adapter answers at most {MAX_DEPTH}.",
            size.depth
        ));
    }
    if size.selections > MAX_SELECTIONS {
        return Err(format!(
            "The query asks for more than {MAX_SELECTIONS} fields once its fragments are written out."
        ));
    }
    Ok(document)
}

/// What a document comes to with every fragment written out.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub depth: usize,
    pub selections: usize,
}

/// Measures every operation. Each fragment is walked once however often it is used, so the cost
/// is the document's length, and the counts saturate.
pub fn measure(document: &ExecutableDocument) -> Result<Size, String> {
    let mut walk = Walk {
        document,
        fragments: HashMap::new(),
    };
    let mut total = Size::default();
    for (_, operation) in document.operations.iter() {
        let size = walk.selections(&operation.node.selection_set.node)?;
        total.depth = total.depth.max(size.depth);
        total.selections = total.selections.saturating_add(size.selections);
    }
    Ok(total)
}

struct Walk<'a> {
    document: &'a ExecutableDocument,
    /// The size of each fragment met so far; `None` while it is being measured.
    fragments: HashMap<&'a str, Option<Size>>,
}

impl<'a> Walk<'a> {
    fn selections(&mut self, set: &'a SelectionSet) -> Result<Size, String> {
        let mut total = Size::default();
        for selection in &set.items {
            let size = match &selection.node {
                Selection::Field(field) => {
                    let inside = self.selections(&field.node.selection_set.node)?;
                    Size {
                        depth: inside.depth + 1,
                        ..inside
                    }
                }
                Selection::InlineFragment(inline) => {
                    self.selections(&inline.node.selection_set.node)?
                }
                Selection::FragmentSpread(spread) => {
                    self.fragment(&spread.node.fragment_name.node)?
                }
            };
            total.depth = total.depth.max(size.depth);
            total.selections = total
                .selections
                .saturating_add(size.selections)
                .saturating_add(1);
        }
        Ok(total)
    }

    fn fragment(&mut self, name: &'a str) -> Result<Size, String> {
        match self.fragments.get(name) {
            Some(Some(size)) => return Ok(*size),
            Some(None) => return Err("The query has a fragment that contains itself.".to_string()),
            None => {}
        }
        // A fragment that is used and never defined is the library's to name.
        let Some(fragment) = self.document.fragments.get(name) else {
            return Ok(Size::default());
        };
        self.fragments.insert(name, None);
        let size = self.selections(&fragment.node.selection_set.node)?;
        self.fragments.insert(name, Some(size));
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_counts_fields_through_fragments() {
        let document =
            parse("query A { a { ...F } } fragment F on T { b { ... on U { c } } }").unwrap();
        assert_eq!(
            measure(&document).unwrap(),
            Size {
                depth: 3,
                selections: 5
            }
        );
    }

    #[test]
    fn the_depth_limit_is_exact() {
        let nested = |n: usize| format!("{}a{}", "{a".repeat(n - 1) + "{", "}".repeat(n));
        assert!(parse(&nested(MAX_DEPTH)).is_ok());
        let refused = parse(&nested(MAX_DEPTH + 1)).unwrap_err();
        assert!(refused.contains("nests 16 levels deep"), "{refused}");
    }

    #[test]
    fn closing_brackets_in_a_string_hide_nothing() {
        let query = format!("{}a", "{a(b:\")}\")".repeat(MAX_BRACKETS));
        assert!(parse(&query).unwrap_err().contains("opening brackets"));
    }

    #[test]
    fn a_fragment_that_contains_itself_is_refused() {
        let query = "{...A} fragment A on T {...B} fragment B on T {...A}";
        assert!(parse(query).unwrap_err().contains("contains itself"));
    }
}
