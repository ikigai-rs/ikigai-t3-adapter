//! T3's operations, taken one at a time from its pinned `LinearApi.graphql`.

use std::collections::BTreeMap;

pub struct Operations {
    /// Each top-level definition's source, by its name.
    definitions: BTreeMap<String, String>,
}

impl Operations {
    /// The file is generator input that a formatter keeps regular: a definition starts at the left
    /// margin with its kind and name, and ends at the next `}` there.
    pub fn pinned() -> Operations {
        let source = std::fs::read_to_string(super::pinned("LinearApi.graphql")).unwrap();
        let mut definitions = BTreeMap::new();
        let mut open: Option<(String, String)> = None;
        for line in source.lines() {
            if let Some((_, text)) = &mut open {
                *text += line;
                *text += "\n";
            } else if !line.is_empty() {
                let mut words = line.split([' ', '(']);
                let kind = words.next().unwrap();
                assert!(["query", "mutation", "fragment"].contains(&kind), "{line}");
                open = Some((words.next().unwrap().to_string(), format!("{line}\n")));
            }
            if line == "}" {
                let (name, text) = open.take().unwrap();
                assert!(definitions.insert(name, text).is_none());
            }
        }
        assert!(open.is_none());
        Operations { definitions }
    }

    /// The names of the queries and mutations.
    pub fn names(&self) -> Vec<&str> {
        let operations = self.definitions.iter();
        operations
            .filter(|(_, text)| !text.starts_with("fragment "))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    pub fn is_mutation(&self, name: &str) -> bool {
        self.definitions[name].starts_with("mutation ")
    }

    /// One operation with the fragments it uses and no others, as T3 sends it.
    pub fn document(&self, name: &str) -> String {
        let mut wanted = vec![name.to_string()];
        let mut document = String::new();
        let mut next = 0;
        while next < wanted.len() {
            let text = &self.definitions[&wanted[next]];
            document += text;
            for used in text.split("...").skip(1) {
                let used = used.split_whitespace().next().unwrap().to_string();
                if !wanted.contains(&used) {
                    wanted.push(used);
                }
            }
            next += 1;
        }
        document
    }
}
