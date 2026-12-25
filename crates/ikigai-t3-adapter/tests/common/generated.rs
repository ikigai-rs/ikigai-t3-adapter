//! T3's own answer types, read from its pinned `LinearApi.graphql.ts`, and a check of a JSON answer
//! against them.
//!
//! The file is generated, so its shape is regular: `export const X = Schema.Struct({ … })` for a
//! type, and `export const X = GraphQL.query("X", { …, result: Schema.Struct({ … }) })` for an
//! operation. The reader knows those two and the few type constructors in them, and panics on
//! anything else, so a type it does not understand is never taken for a match.

use std::collections::BTreeMap;

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
enum Type {
    Text,
    Float,
    Int,
    Bool,
    AnyJson,
    NullOr(Box<Type>),
    Array(Box<Type>),
    Struct(Vec<Entry>),
    Named(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Field(String, Type),
    /// `...X.fields`
    Spread(String),
}

pub struct Generated {
    types: BTreeMap<String, Type>,
    results: BTreeMap<String, Type>,
}

impl Generated {
    pub fn pinned() -> Generated {
        let source = std::fs::read_to_string(super::pinned("LinearApi.graphql.ts")).unwrap();
        Generated::read(&source)
    }

    fn read(source: &str) -> Generated {
        let mut at = Reader {
            tokens: tokens(source),
            next: 0,
        };
        let mut types = BTreeMap::new();
        let mut results = BTreeMap::new();
        while at.next < at.tokens.len() {
            if !at.takes(&["export", "const"]) {
                at.next += 1;
                continue;
            }
            let name = at.word();
            at.expect("=");
            if at.takes(&["Schema", ".", "Struct"]) {
                types.insert(name, at.structure());
            } else if at.takes(&["GraphQL", "."]) {
                results.insert(name, at.result());
            }
        }
        Generated { types, results }
    }

    pub fn operations(&self) -> Vec<&str> {
        self.results.keys().map(String::as_str).collect()
    }

    /// Whether `data` is what T3 decodes for `operation`: every field present, of its type, null
    /// only where null is allowed, and nothing that was not asked for.
    pub fn check(&self, operation: &str, data: &Value) -> Result<(), String> {
        self.matches("data", data, &self.results[operation])
    }

    fn matches(&self, path: &str, value: &Value, wanted: &Type) -> Result<(), String> {
        let fits = match wanted {
            Type::Text => value.is_string(),
            Type::Float => value.is_number(),
            Type::Int => value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
            Type::Bool => value.is_boolean(),
            Type::AnyJson => true,
            Type::NullOr(inner) => {
                return if value.is_null() {
                    Ok(())
                } else {
                    self.matches(path, value, inner)
                }
            }
            Type::Array(inner) => {
                let Some(items) = value.as_array() else {
                    return Err(format!("{path} is {value}, not a list"));
                };
                for (n, item) in items.iter().enumerate() {
                    self.matches(&format!("{path}[{n}]"), item, inner)?;
                }
                true
            }
            Type::Named(name) => return self.matches(path, value, &self.types[name]),
            Type::Struct(_) => {
                let Some(object) = value.as_object() else {
                    return Err(format!("{path} is {value}, not an object"));
                };
                let fields = self.fields(wanted);
                for (name, field) in &fields {
                    let inner = object
                        .get(name)
                        .ok_or_else(|| format!("{path}.{name} is missing"))?;
                    self.matches(&format!("{path}.{name}"), inner, field)?;
                }
                if let Some(extra) = object.keys().find(|k| !fields.contains_key(*k)) {
                    return Err(format!("{path}.{extra} was not asked for"));
                }
                true
            }
        };
        if fits {
            Ok(())
        } else {
            Err(format!("{path} is {value}, not {wanted:?}"))
        }
    }

    fn fields(&self, structure: &Type) -> BTreeMap<String, Type> {
        let Type::Struct(entries) = structure else {
            panic!("{structure:?} has no fields");
        };
        let mut fields = BTreeMap::new();
        for entry in entries {
            match entry {
                Entry::Field(name, kind) => {
                    fields.insert(name.clone(), kind.clone());
                }
                Entry::Spread(name) => fields.extend(self.fields(&self.types[name])),
            }
        }
        fields
    }
}

struct Reader {
    tokens: Vec<String>,
    next: usize,
}

impl Reader {
    fn word(&mut self) -> String {
        self.next += 1;
        self.tokens[self.next - 1].clone()
    }

    fn takes(&mut self, wanted: &[&str]) -> bool {
        let found = self.tokens[self.next..]
            .iter()
            .take(wanted.len())
            .eq(wanted);
        if found {
            self.next += wanted.len();
        }
        found
    }

    fn expect(&mut self, wanted: &str) {
        let found = self.word();
        assert_eq!(found, wanted, "at token {}", self.next);
    }

    /// The `result` of a `GraphQL.query(…)` or `GraphQL.mutation(…)`, after `GraphQL.`.
    fn result(&mut self) -> Type {
        self.next += 1; // query, or mutation
        let mut depth = 0;
        loop {
            // `(` and then `{` surround the operation's own keys.
            if depth == 2 && self.takes(&["result", ":", "Schema", ".", "Struct"]) {
                return self.structure();
            }
            match self.word().as_str() {
                "(" | "{" | "[" => depth += 1,
                ")" | "}" | "]" => depth -= 1,
                _ => {}
            }
            assert!(depth > 0, "an operation without a result");
        }
    }

    /// `({ … })`, after `Schema.Struct`.
    fn structure(&mut self) -> Type {
        self.expect("(");
        self.expect("{");
        let mut entries = Vec::new();
        while !self.takes(&["}"]) {
            if self.takes(&["..."]) {
                entries.push(Entry::Spread(self.word()));
                self.expect(".");
                self.expect("fields");
            } else {
                let name = self.word();
                self.expect(":");
                entries.push(Entry::Field(name, self.kind()));
            }
            self.takes(&[","]);
        }
        self.expect(")");
        Type::Struct(entries)
    }

    fn kind(&mut self) -> Type {
        let family = self.word();
        if family != "Schema" && family != "Shared" {
            return Type::Named(family);
        }
        self.expect(".");
        let name = self.word();
        match (family.as_str(), name.as_str()) {
            ("Schema", "String") | ("Shared", "ID" | "DateTime") => Type::Text,
            ("Schema", "Boolean") => Type::Bool,
            ("Shared", "Float") => Type::Float,
            ("Shared", "Int") => Type::Int,
            ("Shared", "JSON" | "JSONObject") => Type::AnyJson,
            ("Schema", "NullOr" | "Array") => {
                self.expect("(");
                let inner = Box::new(self.kind());
                self.expect(")");
                if name == "NullOr" {
                    Type::NullOr(inner)
                } else {
                    Type::Array(inner)
                }
            }
            _ => panic!("{family}.{name} is a type this reader does not know"),
        }
    }
}

/// Words, strings and punctuation, without comments and spaces.
fn tokens(source: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = source.trim_start();
    while let Some(first) = rest.chars().next() {
        let length = if rest.starts_with("/*") {
            rest.find("*/").unwrap() + 2
        } else if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if first == '"' {
            rest[1..].find('"').unwrap() + 2
        } else if rest.starts_with("...") {
            3
        } else if first.is_ascii_alphanumeric() || first == '_' {
            rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (token, after) = rest.split_at(length);
        if !token.starts_with("/*") && !token.starts_with("//") {
            tokens.push(token.to_string());
        }
        rest = after.trim_start();
    }
    tokens
}
