//! Bounds on a GraphQL request, checked before the library walks it.
//!
//! What the library does with a request can be far larger than the request:
//!
//! - It reads and checks argument values by recursion with no limit. Values a few hundred deep
//!   overflow a worker's 2 MiB stack in a debug build, and that aborts the whole process.
//! - It follows every use of a fragment, so a few kilobytes of fragments that each use the next
//!   one several times would keep it busy for hours.
//! - It copies a variable's value into every place the variable is used, so a few kilobytes that
//!   use one variable a thousand times would take gigabytes.
//!
//! So a request is measured here as the library will see it, with every fragment and variable
//! written out where it is used. The measuring itself costs only the request's own length.

use std::collections::HashMap;

use async_graphql::parser::parse_query;
use async_graphql::parser::types::{Directive, ExecutableDocument, Selection, SelectionSet};
use async_graphql::{Name, Positioned, Variables};
use async_graphql_value::Value as InputValue;

use crate::door::MAX_BODY;

/// The most opening brackets a query may hold. Nothing can nest deeper than it has opening
/// brackets, whatever its strings and comments say, so counting them bounds the parser's
/// recursion with no lexer here. T3's largest query has 49.
pub const MAX_BRACKETS: usize = 128;

/// The deepest a field may sit. T3's deepest is 6.
pub const MAX_DEPTH: usize = 15;

/// The most selections a query may come to once every fragment is written out where it is used.
/// T3's largest query comes to 164.
pub const MAX_SELECTIONS: usize = 2_000;

/// The deepest an argument's lists and objects may nest, the query's own and its variables'
/// together. T3's deepest is 6.
pub const MAX_VALUE_DEPTH: usize = 16;

/// The most argument values a request may come to, written out. Each `{}` can become a filter of
/// about a kilobyte. T3's largest has 43, and five more for each further label it filters by.
pub const MAX_VALUES: usize = 2_000;

/// The most bytes of text a request may come to, written out: strings, and the names of fields.
/// Twice the largest body, so that a description as long as a body can hold passes when it is used
/// once, as T3 uses each of its variables.
pub const MAX_TEXT: usize = 2 * MAX_BODY;

/// Parses a query that is within the bounds with its variables, or says in a sentence why not.
pub fn parse(query: &str, variables: &Variables) -> Result<ExecutableDocument, String> {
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
    let size = measure(&document, variables)?;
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
    if size.value_depth > MAX_VALUE_DEPTH {
        return Err(format!(
            "The query's values nest {} levels deep with its variables, and this adapter reads at \
             most {MAX_VALUE_DEPTH}.",
            size.value_depth
        ));
    }
    if size.values > MAX_VALUES {
        return Err(format!(
            "The query comes to more than {MAX_VALUES} values once its variables are written out."
        ));
    }
    if size.text > MAX_TEXT {
        return Err(format!(
            "The query comes to more than {} KiB of text once its variables and fragments are \
             written out.",
            MAX_TEXT / 1024
        ));
    }
    Ok(document)
}

/// What a request comes to with every fragment and variable written out.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub depth: usize,
    pub selections: usize,
    pub value_depth: usize,
    pub values: usize,
    pub text: usize,
}

impl Size {
    /// Two parts side by side.
    fn and(self, other: Size) -> Size {
        Size {
            depth: self.depth.max(other.depth),
            selections: self.selections.saturating_add(other.selections),
            value_depth: self.value_depth.max(other.value_depth),
            values: self.values.saturating_add(other.values),
            text: self.text.saturating_add(other.text),
        }
    }

    fn value(text: usize) -> Size {
        Size {
            values: 1,
            text,
            ..Size::default()
        }
    }
}

/// Measures everything in the document: every operation, and the fragments none of them uses,
/// because the library checks those too. Each fragment and variable is walked once however often
/// it is used, and the counts saturate.
pub fn measure(document: &ExecutableDocument, variables: &Variables) -> Result<Size, String> {
    let mut walk = Walk {
        document,
        variables: variable_sizes(document, variables),
        fragments: HashMap::new(),
    };
    // The library also checks a variable that nothing uses, so its depth counts by itself.
    let mut total = Size {
        value_depth: walk
            .variables
            .values()
            .map(|v| v.value_depth)
            .max()
            .unwrap_or(0),
        ..Size::default()
    };
    for (_, operation) in document.operations.iter() {
        let operation = &operation.node;
        total = total
            .and(walk.directives(&operation.directives))
            .and(walk.selections(&operation.selection_set.node)?);
        for variable in &operation.variable_definitions {
            total = total.and(walk.directives(&variable.node.directives));
        }
    }
    for name in document.fragments.keys() {
        if !walk.fragments.contains_key(name.as_str()) {
            total = total.and(walk.fragment(name)?);
        }
    }
    Ok(total)
}

/// The size of each variable by name. The library takes the value sent, and in some places falls
/// back to the default of the operation it runs, so a variable counts as the largest of these.
fn variable_sizes<'a>(
    document: &'a ExecutableDocument,
    variables: &'a Variables,
) -> HashMap<&'a str, Size> {
    let operations = document.operations.iter();
    let defaults = operations
        .flat_map(|(_, operation)| &operation.node.variable_definitions)
        .filter_map(|v| Some((&v.node.name.node, &v.node.default_value.as_ref()?.node)));
    let mut sizes: HashMap<&str, Size> = HashMap::new();
    for (name, value) in variables.iter().chain(defaults) {
        let size = value_size(&value.clone().into_value(), &HashMap::new());
        let largest = sizes.entry(name.as_str()).or_default();
        *largest = Size {
            value_depth: largest.value_depth.max(size.value_depth),
            values: largest.values.max(size.values),
            text: largest.text.max(size.text),
            ..Size::default()
        };
    }
    sizes
}

fn value_size(value: &InputValue, variables: &HashMap<&str, Size>) -> Size {
    let within = |inside: Size| Size {
        value_depth: inside.value_depth + 1,
        ..inside
    };
    match value {
        InputValue::Variable(name) => variables
            .get(name.as_str())
            .copied()
            .unwrap_or(Size::value(0)),
        InputValue::String(text) => Size::value(text.len()),
        InputValue::Enum(name) => Size::value(name.len()),
        InputValue::List(items) => within(items.iter().fold(Size::value(0), |size, item| {
            size.and(value_size(item, variables))
        })),
        InputValue::Object(fields) => {
            within(fields.iter().fold(Size::value(0), |size, (name, field)| {
                let field = value_size(field, variables);
                size.and(field).and(Size {
                    text: name.len(),
                    ..Size::default()
                })
            }))
        }
        InputValue::Null
        | InputValue::Number(_)
        | InputValue::Boolean(_)
        | InputValue::Binary(_) => Size::value(0),
    }
}

struct Walk<'a> {
    document: &'a ExecutableDocument,
    variables: HashMap<&'a str, Size>,
    /// The size of each fragment met so far; `None` while it is being measured.
    fragments: HashMap<&'a str, Option<Size>>,
}

type Arguments = [(Positioned<Name>, Positioned<InputValue>)];

impl<'a> Walk<'a> {
    fn selections(&mut self, set: &'a SelectionSet) -> Result<Size, String> {
        let mut total = Size::default();
        for selection in &set.items {
            let size = match &selection.node {
                Selection::Field(field) => {
                    let field = &field.node;
                    let inside = self.selections(&field.selection_set.node)?;
                    let named = Size {
                        text: field.response_key().node.len(),
                        ..Size::default()
                    };
                    Size {
                        depth: inside.depth + 1,
                        ..inside
                    }
                    .and(named)
                    .and(self.arguments(&field.arguments))
                }
                Selection::InlineFragment(inline) => {
                    self.selections(&inline.node.selection_set.node)?
                }
                Selection::FragmentSpread(spread) => {
                    self.fragment(&spread.node.fragment_name.node)?
                }
            };
            let one = Size {
                selections: 1,
                ..Size::default()
            };
            let directives = self.directives(selection.node.directives());
            total = total.and(one).and(size).and(directives);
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
        let size = self
            .selections(&fragment.node.selection_set.node)?
            .and(self.directives(&fragment.node.directives));
        self.fragments.insert(name, Some(size));
        Ok(size)
    }

    fn directives(&self, directives: &[Positioned<Directive>]) -> Size {
        directives.iter().fold(Size::default(), |size, directive| {
            size.and(self.arguments(&directive.node.arguments))
        })
    }

    fn arguments(&self, arguments: &Arguments) -> Size {
        arguments.iter().fold(Size::default(), |size, (_, value)| {
            size.and(value_size(&value.node, &self.variables))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(query: &str) -> Result<ExecutableDocument, String> {
        super::parse(query, &Variables::default())
    }

    #[test]
    fn depth_counts_fields_through_fragments() {
        let query = "query A { a { ...F } } fragment F on T { b { ... on U { c } } }";
        let size = measure(&parse(query).unwrap(), &Variables::default()).unwrap();
        assert_eq!((size.depth, size.selections), (3, 5));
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

    /// Every place the library can write a variable out: an argument, whole or inside a literal,
    /// a directive wherever one may stand, and a fragment no operation uses.
    #[test]
    fn a_variable_counts_wherever_it_is_used() {
        let sent = Variables::from_json(json!({ "v": vec![0; MAX_VALUES / 2] }));
        for (place, query) in [
            ("nothing", "query($v:T){a}"),
            ("an argument", "query($v:T){a(b:$v) c:a(b:$v)}"),
            ("a list", "query($v:T){a(b:[$v $v])}"),
            ("an object", "query($v:T){a(b:{c:$v d:$v})}"),
            ("a field's directive", "query($v:T){a@x(b:$v)@y(b:$v)}"),
            (
                "an inline fragment's directive",
                "query($v:T){...@x(b:$v)@y(b:$v){a}}",
            ),
            (
                "a spread's directive",
                "query($v:T){...F@x(b:$v)@y(b:$v)} fragment F on T{a}",
            ),
            ("an operation's directive", "query($v:T)@x(b:$v)@y(b:$v){a}"),
            ("a variable's directive", "query($v:T@x(b:$v)@y(b:$v)){a}"),
            (
                "a fragment's directive",
                "query($v:T){...F} fragment F on T@x(b:$v)@y(b:$v){a}",
            ),
            (
                "a fragment used twice",
                "query($v:T){...F ...F} fragment F on T{a(b:$v)}",
            ),
            (
                "a fragment never used",
                "query($v:T){a} fragment F on T{a(b:$v) c:a(b:$v)}",
            ),
            ("a variable never declared", "{a(b:$v) c:a(b:$v)}"),
        ] {
            let answer = super::parse(query, &sent);
            if place == "nothing" {
                assert!(answer.is_ok());
                continue;
            }
            let refused = answer.expect_err(place);
            assert_eq!(
                refused,
                "The query comes to more than 2000 values once its variables are written out.",
                "{place}"
            );
            // Used once, the same variable is fine there.
            let once = query.replacen("$v)@y(b:$v", "$v", 1);
            if once != query {
                assert!(super::parse(&once, &sent).is_ok(), "{place}");
            }
        }
    }

    #[test]
    fn a_default_counts_as_a_value_sent_does() {
        let list = "0 ".repeat(MAX_VALUES / 2);
        let query = |uses: &str| format!("query($v:T=[{list}]){{a(b:[{uses}])}}");
        assert!(parse(&query("$v")).is_ok());
        assert!(parse(&query("$v $v")).unwrap_err().contains("2000 values"));
        // A small value sent does not hide a large default.
        let sent = Variables::from_json(json!({ "v": 0 }));
        assert!(super::parse(&query("$v $v"), &sent).is_err());
    }

    #[test]
    fn values_nest_through_variables() {
        let nested = |n: usize| (0..n).fold(json!(0), |inside, _| json!([inside]));
        let parse = |own: usize, sent: usize| {
            let query = format!(
                "query($v:T){{a(b:{}$v{})}}",
                "[".repeat(own),
                "]".repeat(own)
            );
            super::parse(&query, &Variables::from_json(json!({ "v": nested(sent) })))
        };
        assert!(parse(8, 8).is_ok());
        assert_eq!(
            parse(8, 9).unwrap_err(),
            "The query's values nest 17 levels deep with its variables, and this adapter reads at \
             most 16."
        );
        assert!(parse(17, 0).is_err() && parse(0, 17).is_err());
        let unused = Variables::from_json(json!({ "v": nested(17) }));
        assert!(super::parse("query($v:T){a}", &unused).is_err());
    }

    #[test]
    fn text_counts_through_variables_and_fragments() {
        let refused = "The query comes to more than 128 KiB of text once its variables and \
                       fragments are written out.";
        let sent = Variables::from_json(json!({ "v": "x".repeat(MAX_TEXT / 2) }));
        let parse = |query: &str| super::parse(query, &sent);
        assert!(parse("query($v:T){a(b:$v)}").is_ok());
        assert_eq!(parse("query($v:T){a(b:[$v $v])}").unwrap_err(), refused);
        // A field's name is written once for each use in the answer.
        let name = "x".repeat(MAX_TEXT / 2);
        let query = format!("{{a{{...F}} b{{...F}}}} fragment F on T{{{name}:c}}");
        assert_eq!(parse(&query).unwrap_err(), refused);
    }
}
