//! The configuration: flat `t3-adapter.` lines in the config home's `config.toml`, the file every
//! ikigai program on the machine shares.
//!
//! ```toml
//! t3-adapter.port = 1071          # this is the default; 0 takes any free port
//! t3-adapter.viewer = "robin"     # who "assigned to me" means in T3
//! ```
//!
//! There is no setting for the address: the door is on 127.0.0.1 and nowhere else.

use std::path::{Path, PathBuf};

const NAME: &str = "t3-adapter";
const PORT: &str = "t3-adapter.port";
const VIEWER: &str = "t3-adapter.viewer";

/// The port when the configuration names none.
pub const DEFAULT_PORT: u16 = 1071;

/// The viewer's name when the configuration names none.
pub const DEFAULT_VIEWER: &str = "t3-adapter";

/// What the adapter was configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The loopback port the door opens. 0 takes any free one.
    pub port: u16,
    /// The name T3 shows for the signed-in person.
    pub viewer: String,
}

/// The config home: the directory given with `--config-home`, or the one every ikigai program uses.
pub fn home(flag: Option<PathBuf>) -> Result<PathBuf, String> {
    match flag {
        Some(dir) => {
            std::path::absolute(&dir).map_err(|e| format!("--config-home {}: {e}.", dir.display()))
        }
        None => ikigai_core::config::config_home().ok_or_else(|| {
            "There is no config home, because HOME is not set. Name one with --config-home."
                .to_string()
        }),
    }
}

/// Reads the settings. A missing file is an unconfigured adapter; an unreadable one is an error.
pub fn load(home: &Path) -> Result<Settings, String> {
    let path = home.join("config.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse(""),
        Err(e) => Err(format!("{} could not be read: {e}.", path.display())),
    }
}

fn parse(text: &str) -> Result<Settings, String> {
    let mut port = None;
    let mut viewer = None;
    for line in text.lines().map(str::trim) {
        if !is_ours(line) {
            continue;
        }
        let flat = |key: &str| key.split('.').all(is_bare) && key.contains('.');
        let setting = line.split_once('=').map(|(key, value)| (key.trim(), value));
        let Some((key, value)) = setting.filter(|(key, _)| flat(key)) else {
            return Err(format!(
                "`{line}` is not written as this program reads its settings. Write each on a line \
                 of its own, such as `{PORT} = {DEFAULT_PORT}`."
            ));
        };
        let slot = match key {
            PORT => &mut port,
            VIEWER => &mut viewer,
            _ => {
                return Err(format!(
                    "`{key}` is not a setting of this program, which reads {PORT} and {VIEWER}. \
                     It always listens on 127.0.0.1, and no setting changes that."
                ))
            }
        };
        if slot.replace(one_value(key, value)?).is_some() {
            return Err(format!("`{key}` is set more than once."));
        }
    }
    Ok(Settings {
        port: port.map_or(Ok(DEFAULT_PORT), |v| read_port(&v))?,
        viewer: viewer.map_or(Ok(DEFAULT_VIEWER.to_string()), |v| read_viewer(&v))?,
    })
}

/// Whether a line sets something of this program's, however it is spelled: TOML also allows spaces
/// and quotes in a key, a table and an inline table. The file is shared and its other lines need
/// not be TOML, so a line that is neither TOML nor starts with this program's name is not ours.
fn is_ours(line: &str) -> bool {
    let names_us = |toml: &str| {
        toml.parse::<toml::Table>()
            .is_ok_and(|table| table.contains_key(NAME))
    };
    let start = line.trim_start_matches(['[', ' ', '\t']);
    let name = start.split(|c: char| !is_bare_character(c)).next();
    name == Some(NAME)
        || (line.starts_with('[') && names_us(line))
        // A quoted key may hold an `=` of its own, so each is tried as the end of the key.
        || line
            .match_indices('=')
            .any(|(at, _)| names_us(&format!("{}= 0", &line[..at])))
}

fn is_bare(key: &str) -> bool {
    !key.is_empty() && key.chars().all(is_bare_character)
}

/// What TOML allows in a key without quotes.
fn is_bare_character(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn one_value(key: &str, value: &str) -> Result<toml::Value, String> {
    format!("v = {value}")
        .parse::<toml::Table>()
        .ok()
        .and_then(|mut table| table.remove("v"))
        .ok_or_else(|| format!("the value of `{key}` is not a TOML value; a name needs quotes."))
}

fn read_port(value: &toml::Value) -> Result<u16, String> {
    value
        .as_integer()
        .and_then(|n| u16::try_from(n).ok())
        // Below 1024 a port needs privileges, and at 80 a client leaves it out of `Host`.
        .filter(|port| *port == 0 || *port >= 1024)
        .ok_or_else(|| {
            format!("`{PORT}` must be a number from 1024 to 65535, or 0 for any free port.")
        })
}

fn read_viewer(value: &toml::Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.contains(char::is_control))
        .map(str::to_string)
        .ok_or_else(|| format!("`{VIEWER}` must be a name in quotes."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_programs_lines_are_theirs() {
        let text = "gonk.port = 1062\nmount = bare token\n[section]\nx = 1\n\
                    t3-adapter-old.port = 1\n[t3-adapters]\n\"t3-adapter.x\".port = 1\n\
                    note = \"t3-adapter.port = 1\"\ngonk.t3-adapter = { a = 1 }\n\
                    t3-adapter.port = 2000 # mine\nt3-adapter.viewer = \"a # b\"\n";
        let settings = parse(text).unwrap();
        assert_eq!(settings.port, 2000);
        assert_eq!(settings.viewer, "a # b");
    }

    #[test]
    fn nothing_configured_is_the_defaults() {
        let settings = parse("# t3-adapter.port = 9999\n").unwrap();
        assert_eq!(settings.port, DEFAULT_PORT);
        assert_eq!(settings.viewer, DEFAULT_VIEWER);
    }

    #[test]
    fn a_line_that_would_be_ignored_is_refused_instead() {
        for (line, says) in [
            ("t3-adapter.prot = 2000", "is not a setting"),
            (
                "t3-adapter.port = 2000\nt3-adapter.port = 2001",
                "more than once",
            ),
            ("t3-adapter.port = 80", "from 1024 to 65535"),
            ("t3-adapter.port = 70000", "from 1024 to 65535"),
            ("t3-adapter.viewer = robin", "a name needs quotes"),
            ("t3-adapter.viewer = \" \"", "must be a name"),
            ("t3-adapter.viewer = \"a\\u001bb\"", "must be a name"),
        ] {
            let refused = parse(line).unwrap_err();
            assert!(refused.contains(says), "{line}: {refused}");
        }
    }

    #[test]
    fn a_setting_spelled_another_way_is_refused() {
        for line in [
            "t3-adapter.port 2000",
            "t3-adapter",
            "[t3-adapter]",
            "[ t3-adapter ] # mine",
            "[[t3-adapter]]",
            "[t3-adapter.door]",
            "[ \"t3-adapter\" ]",
            "['t3-adapter'.door]",
            "[t3-adapter",
            "t3-adapter . bind = \"0.0.0.0\"",
            "t3-adapter .port = 2000",
            "\"t3-adapter\".bind = \"0.0.0.0\"",
            "'t3-adapter' . port = 2000",
            "\"t3\\u002dadapter\".port = 2000",
            "t3-adapter.\"port\" = 2000",
            "\"t3-adapter\".\"a=b\" = 1",
            "t3-adapter = { bind = \"0.0.0.0\" }",
            "\"t3-adapter\"={port=2000}",
        ] {
            assert_eq!(
                parse(line).unwrap_err(),
                format!(
                    "`{line}` is not written as this program reads its settings. Write each on a \
                     line of its own, such as `t3-adapter.port = 1071`."
                )
            );
        }
    }
}
