//! The configuration: flat `t3-adapter.` lines in the config home's `config.toml`, the file every
//! ikigai program on the machine shares.
//!
//! ```toml
//! t3-adapter.port = 1071          # this is the default; 0 takes any free port
//! t3-adapter.viewer = "robin"     # who "assigned to me" means in T3
//! t3-adapter.gonk = "127.0.0.1:1062"        # gonk's QUIC door; this is the default
//! t3-adapter.gonk-page = "http://localhost:1062"  # gonk's own pages, which T3 links to
//! t3-adapter.cert-dir = "t3-adapter/gonk"   # what `ikigai-gonk client add` wrote; the default
//! t3-adapter.server-cert = "gonk.crt"       # gonk's certificate, when it is not in cert-dir
//! ```
//!
//! A path is taken from the config home unless it is absolute or starts with `~/`.
//!
//! There is no setting for the address T3 uses: the door is on 127.0.0.1 and nowhere else.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

const NAME: &str = "t3-adapter";
const PORT: &str = "t3-adapter.port";
const VIEWER: &str = "t3-adapter.viewer";
const GONK: &str = "t3-adapter.gonk";
const GONK_PAGE: &str = "t3-adapter.gonk-page";
const CERT_DIR: &str = "t3-adapter.cert-dir";
const SERVER_CERT: &str = "t3-adapter.server-cert";
const CLAIM_LEASE: &str = "t3-adapter.claim-lease";

/// The port when the configuration names none.
pub const DEFAULT_PORT: u16 = 1071;

/// The viewer's name when the configuration names none.
pub const DEFAULT_VIEWER: &str = "t3-adapter";

/// Where gonk's QUIC door is when the configuration does not say: gonk's own default port.
pub const DEFAULT_GONK: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 1062);

/// What the adapter was configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The loopback port the door opens. 0 takes any free one.
    pub port: u16,
    /// The name T3 shows for the signed-in person.
    pub viewer: String,
    /// Where gonk's QUIC door is.
    pub gonk: SocketAddr,
    /// Where gonk's own pages are, with no slash at the end. T3 opens an item there.
    pub gonk_page: String,
    /// The folder with this program's certificate and private key.
    pub cert_dir: PathBuf,
    /// The certificate gonk must present.
    pub server_cert: PathBuf,
    /// How long a claim made from T3 lasts, in whole seconds.
    pub claim_lease: u64,
}

/// How long a claim lasts when `t3-adapter.claim-lease` is not set: 7 days.
pub const DEFAULT_CLAIM_LEASE: u64 = 7 * 24 * 60 * 60;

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
        Ok(text) => parse(&text, home).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse("", home),
        Err(e) => Err(format!("{} could not be read: {e}.", path.display())),
    }
}

fn parse(text: &str, home: &Path) -> Result<Settings, String> {
    let mut port = None;
    let mut viewer = None;
    let mut gonk = None;
    let mut gonk_page = None;
    let mut cert_dir = None;
    let mut server_cert = None;
    let mut claim_lease = None;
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
            GONK => &mut gonk,
            GONK_PAGE => &mut gonk_page,
            CERT_DIR => &mut cert_dir,
            SERVER_CERT => &mut server_cert,
            CLAIM_LEASE => &mut claim_lease,
            _ => {
                return Err(format!(
                    "`{key}` is not a setting of this program, which reads {PORT}, {VIEWER}, \
                     {GONK}, {GONK_PAGE}, {CERT_DIR}, {SERVER_CERT} and {CLAIM_LEASE}. It always \
                     listens on 127.0.0.1, and no setting changes that."
                ))
            }
        };
        if slot.replace(one_value(key, value)?).is_some() {
            return Err(format!("`{key}` is set more than once."));
        }
    }
    let cert_dir = match cert_dir {
        Some(value) => read_path(CERT_DIR, &value, home)?,
        None => home.join(NAME).join("gonk"),
    };
    let gonk = gonk.map_or(Ok(DEFAULT_GONK), |v| read_gonk(&v))?;
    Ok(Settings {
        port: port.map_or(Ok(DEFAULT_PORT), |v| read_port(&v))?,
        viewer: viewer.map_or(Ok(DEFAULT_VIEWER.to_string()), |v| read_viewer(&v))?,
        gonk,
        gonk_page: gonk_page.map_or(Ok(page_of(gonk)), |v| read_page(&v))?,
        server_cert: match server_cert {
            Some(value) => read_path(SERVER_CERT, &value, home)?,
            None => cert_dir.join("server.crt"),
        },
        cert_dir,
        claim_lease: claim_lease.map_or(Ok(DEFAULT_CLAIM_LEASE), |v| read_lease(&v))?,
    })
}

/// A length of time, as jiff reads one: `7d`, `36h`, `P7D`. A month and a year have no one length,
/// and are refused.
fn read_lease(value: &toml::Value) -> Result<u64, String> {
    use jiff::{SpanRelativeTo, Unit};
    value
        .as_str()
        .and_then(|text| text.trim().parse::<jiff::Span>().ok())
        .and_then(|span| {
            span.total((Unit::Second, SpanRelativeTo::days_are_24_hours()))
                .ok()
        })
        .filter(|seconds| (60.0..=10.0 * 365.0 * 86400.0).contains(seconds))
        .map(|seconds| seconds.round() as u64)
        .ok_or_else(|| {
            format!(
                "`{CLAIM_LEASE}` must be a length of time in quotes from a minute to ten years, \
                 such as \"7d\" or \"36h\"."
            )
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

/// An address and not a host name: looking a name up has no time limit of its own, and a read of
/// gonk must have one.
fn read_gonk(value: &toml::Value) -> Result<SocketAddr, String> {
    value
        .as_str()
        .and_then(|address| address.parse().ok())
        .filter(|address: &SocketAddr| address.port() != 0 && !address.ip().is_unspecified())
        .ok_or_else(|| {
            format!(
                "`{GONK}` must be an IP address and a port in quotes, such as \"{DEFAULT_GONK}\"."
            )
        })
}

/// gonk's pages, as gonk has them by default: at the port of its QUIC door. On this machine they
/// are at `localhost`, because a passkey works there and not at 127.0.0.1.
fn page_of(gonk: SocketAddr) -> String {
    if gonk.ip().is_loopback() {
        format!("http://localhost:{}", gonk.port())
    } else {
        format!("http://{gonk}")
    }
}

/// An origin and nothing more: an item's path is put after it.
fn read_page(value: &toml::Value) -> Result<String, String> {
    value
        .as_str()
        .map(|page| page.trim_end_matches('/'))
        .filter(|page| {
            let Ok(uri) = page.parse::<hyper::Uri>() else {
                return false;
            };
            let web = ["http", "https"].contains(&uri.scheme_str().unwrap_or_default());
            // The host and a port that is one, and no more: the parser accepts `:80`, `host:99999`
            // and `robin@host`.
            let host = uri.host().unwrap_or_default();
            let port = uri.port_u16();
            let written = port.map_or(host.to_string(), |port| format!("{host}:{port}"));
            let whole = uri.authority().is_some_and(|a| a.as_str() == written);
            let host = !host.is_empty() && port != Some(0) && whole;
            // The parser drops a `#` and what is after it.
            web && host && uri.path() == "/" && !page.contains(['?', '#'])
        })
        .map(str::to_string)
        .ok_or_else(|| {
            format!(
                "`{GONK_PAGE}` must be where gonk's own pages are, in quotes and with no path, \
                 such as \"{}\".",
                page_of(DEFAULT_GONK)
            )
        })
}

fn read_path(key: &str, value: &toml::Value, home: &Path) -> Result<PathBuf, String> {
    let path = value
        .as_str()
        .filter(|path| !path.is_empty() && !path.contains(char::is_control))
        .ok_or_else(|| format!("`{key}` must be a path in quotes."))?;
    match path.strip_prefix("~/") {
        Some(rest) => std::env::home_dir()
            .map(|user| user.join(rest))
            .ok_or_else(|| format!("`{key}` starts with ~, and HOME is not set.")),
        // An absolute path replaces the config home here.
        None => Ok(home.join(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Settings, String> {
        super::parse(text, Path::new("/home/robin/.config/ikigai"))
    }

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
        assert_eq!(settings.gonk.to_string(), "127.0.0.1:1062");
        assert_eq!(settings.gonk_page, "http://localhost:1062");
        let ours = Path::new("/home/robin/.config/ikigai/t3-adapter/gonk");
        assert_eq!(settings.cert_dir, ours);
        assert_eq!(settings.server_cert, ours.join("server.crt"));
        assert_eq!(settings.claim_lease, 7 * 24 * 3600);
    }

    #[test]
    fn a_claim_lasts_as_long_as_set() {
        for (value, seconds) in [
            ("7d", 604_800),
            ("36h", 129_600),
            ("P2D", 172_800),
            ("90m", 5400),
        ] {
            let line = format!("t3-adapter.claim-lease = \"{value}\"");
            assert_eq!(parse(&line).unwrap().claim_lease, seconds, "{value}");
        }
        for value in ["\"1s\"", "\"1mo\"", "\"P1Y\"", "\"soon\"", "7", "\"\""] {
            let line = format!("t3-adapter.claim-lease = {value}");
            let refused = parse(&line).unwrap_err();
            assert!(
                refused.contains("must be a length of time"),
                "{value}: {refused}"
            );
        }
    }

    #[test]
    fn gonk_and_its_certificates_can_be_elsewhere() {
        let settings = parse(
            "t3-adapter.gonk = \"[2001:db8::1]:1070\"\nt3-adapter.cert-dir = \"/srv/laptop\"\n",
        )
        .unwrap();
        assert_eq!(settings.gonk.to_string(), "[2001:db8::1]:1070");
        assert_eq!(settings.gonk_page, "http://[2001:db8::1]:1070");
        assert_eq!(
            settings.server_cert,
            Path::new("/srv/laptop").join("server.crt")
        );
        let settings = parse(
            "t3-adapter.server-cert = \"~/gonk.crt\"\nt3-adapter.cert-dir = \"gonk/laptop\"\n",
        )
        .unwrap();
        let user = std::env::home_dir().unwrap();
        assert_eq!(settings.server_cert, user.join("gonk.crt"));
        let ours = Path::new("/home/robin/.config/ikigai/gonk/laptop");
        assert_eq!(settings.cert_dir, ours);
    }

    #[test]
    fn gonks_pages_can_be_elsewhere() {
        let page = |line: &str| parse(line).map(|settings| settings.gonk_page);
        let at = |page: &str| format!("t3-adapter.gonk-page = \"{page}\"");
        for origin in [
            "https://gonk.test",
            "http://localhost:1070",
            "http://[::1]:80",
        ] {
            assert_eq!(page(&at(origin)).unwrap(), origin);
            assert_eq!(page(&at(&format!("{origin}/"))).unwrap(), origin);
        }
        assert_eq!(
            page("t3-adapter.gonk = \"[::1]:1070\"").unwrap(),
            "http://localhost:1070"
        );
        for other in [
            "",
            "gonk.test",
            "gonk.test:1062",
            "/l",
            "javascript://gonk.test",
            "file:///l",
            "https://gonk.test/l",
            "https://gonk.test?a",
            "https://gonk.test/#a",
            "https://robin@gonk.test",
            "https://gonk .test",
            "http://",
            "http://:80",
            "http://localhost:",
            "http://localhost:0",
            "http://localhost:99999",
            "http://localhost:http",
        ] {
            assert_eq!(
                page(&at(other)).unwrap_err(),
                "`t3-adapter.gonk-page` must be where gonk's own pages are, in quotes and with no \
                 path, such as \"http://localhost:1062\".",
                "{other}"
            );
        }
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
            ("t3-adapter.gonk = 1062", "must be an IP address and a port"),
            (
                "t3-adapter.gonk = \"gonk.local:1062\"",
                "must be an IP address and a port",
            ),
            (
                "t3-adapter.gonk = \"127.0.0.1\"",
                "must be an IP address and a port",
            ),
            (
                "t3-adapter.gonk = \"0.0.0.0:1062\"",
                "must be an IP address and a port",
            ),
            (
                "t3-adapter.cert-dir = \"\"",
                "`t3-adapter.cert-dir` must be a path",
            ),
            (
                "t3-adapter.server-cert = 1",
                "`t3-adapter.server-cert` must be a path",
            ),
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
