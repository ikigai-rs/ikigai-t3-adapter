//! The short codes: what T3 puts before the number in an issue key, such as `MYAPP` in `MYAPP-12`.
//!
//! A ledger's name cannot be one, because T3 reads only a letter followed by letters and digits.
//! So each ledger is given a code the first time it is seen, and the code is kept in a file.
//!
//! **A code belongs to its ledger for good.** Somebody may have written `MYAPP-12` in a chat, and
//! it must never come to mean an item of another ledger. gonk answers alike for a ledger that was
//! deleted, one the grant no longer reads and one with nothing filed in it, so this program does
//! not try to tell them apart: a ledger gonk does not list is not shown, its code stays with its
//! name, and it has the same code if it comes back. Nothing is written when a ledger goes, so a
//! read that failed can retire nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::text::brief;

const FORMAT: i64 = 1;

/// How long to wait for other runs of this program to finish writing. Each write waits for the
/// disk: 16 at once took more than 2 seconds on a CI machine. With `quic::READ_LIMIT` it stays
/// inside `schema::PATIENCE`.
const LOCK_PATIENCE: Duration = Duration::from_secs(4);

/// What the file says about itself, for a person who opens it.
const HEADING: &str = "\
# The code T3 Code shows for each gonk ledger, written by ikigai-t3-adapter.
# A code belongs to its ledger for good, even when the ledger is gone. Add one with
# `ikigai-t3-adapter code set <ledger> <CODE>`.
";

/// The file as written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    /// The file's format, so a later version can tell this one from its own.
    format: i64,
    /// Ledger name to code.
    codes: Codes,
}

/// Every code ever given, by ledger name.
pub type Codes = BTreeMap<String, String>;

/// Which ledgers T3 is shown, and why the others are not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Ledger name to code, for the ledgers that are shown.
    pub shown: Codes,
    /// Those of `shown` whose code is not in the file yet.
    pub new: Codes,
    pub left_out: Vec<LeftOut>,
}

/// Why a ledger is not shown, as a sentence that says what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftOut {
    /// Its name makes no code.
    NoCode(String),
    /// The code its name makes belongs to another ledger.
    Taken {
        ledger: String,
        code: String,
        owner: String,
    },
    /// Ledgers whose names make one code, none of which has a code yet. There is no telling which
    /// of them it should be, so none gets it.
    Collision { code: String, ledgers: Vec<String> },
    /// gonk listed something that is not a ledger's name.
    NotAName(String),
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LeftOut::NoCode(ledger) => write!(
                f,
                "`{ledger}` is not shown: its name makes no code, because a code starts with a \
                 letter. Give it one with `ikigai-t3-adapter code set {ledger} <CODE>`."
            ),
            LeftOut::Taken {
                ledger,
                code,
                owner,
            } => write!(
                f,
                "`{ledger}` is not shown: its name makes the code {code}, which belongs to \
                 `{owner}`. Give it another with `ikigai-t3-adapter code set {ledger} <CODE>`."
            ),
            LeftOut::Collision { code, ledgers } => write!(
                f,
                "{} are not shown: their names make the same code, {code}. Give one of them \
                 another with `ikigai-t3-adapter code set {} <CODE>`.",
                listed(ledgers),
                ledgers[0]
            ),
            LeftOut::NotAName(name) => write!(
                f,
                "gonk lists a ledger named `{name}`, which is not shown: this version of \
                 ikigai-t3-adapter does not know such a name."
            ),
        }
    }
}

/// Names in backticks: `a` and `b`, or `a`, `b` and `c`.
fn listed(names: &[String]) -> String {
    let quoted: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => quoted.concat(),
    }
}

/// Decides, from the codes already given, what each listed ledger is shown as.
pub fn plan(codes: &Codes, listed: &BTreeSet<String>) -> Plan {
    let owners: BTreeMap<&str, &str> = codes
        .iter()
        .map(|(ledger, code)| (code.as_str(), ledger.as_str()))
        .collect();
    let mut plan = Plan::default();
    let mut wanted: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ledger in listed {
        if let Some(code) = codes.get(ledger) {
            plan.shown.insert(ledger.clone(), code.clone());
        } else if !is_ledger_name(ledger) {
            plan.left_out.push(LeftOut::NotAName(brief(ledger)));
        } else if let Some(code) = proposal(ledger) {
            match owners.get(code.as_str()) {
                Some(owner) => plan.left_out.push(LeftOut::Taken {
                    ledger: ledger.clone(),
                    code,
                    owner: owner.to_string(),
                }),
                None => wanted.entry(code).or_default().push(ledger.clone()),
            }
        } else {
            plan.left_out.push(LeftOut::NoCode(ledger.clone()));
        }
    }
    for (code, mut ledgers) in wanted {
        if ledgers.len() > 1 {
            plan.left_out.push(LeftOut::Collision { code, ledgers });
        } else if let Some(ledger) = ledgers.pop() {
            plan.new.insert(ledger.clone(), code.clone());
            plan.shown.insert(ledger, code);
        }
    }
    plan
}

/// The code a ledger's name makes: its letters and digits in capitals, if a letter comes first.
///
/// ```
/// use ikigai_t3_adapter::codes::proposal;
/// assert_eq!(proposal("my-app").as_deref(), Some("MYAPP"));
/// assert_eq!(proposal("notes_2").as_deref(), Some("NOTES2"));
/// assert_eq!(proposal("2026"), None);
/// ```
pub fn proposal(ledger: &str) -> Option<String> {
    let code: String = ledger
        .chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .collect::<String>()
        .to_ascii_uppercase();
    is_code(&code).then_some(code)
}

/// What T3 v0.1.17 accepts before the number of an issue key, in the capitals it turns it into
/// (`LinearIssueTracker.ts`, lines 125 to 127).
fn is_code(code: &str) -> bool {
    code.len() <= MAX_NAME
        && code.starts_with(|c: char| c.is_ascii_uppercase())
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// The longest name gonk gives a ledger.
const MAX_NAME: usize = 64;

/// gonk's rule for a ledger's name. It is `ikigai_ledger::Ledger::parse` without its list of
/// reserved words. The original is not used because `ikigai-ledger` brings a whole RDF database
/// with it. A name goes into a command a person is told to run, so one that breaks the rule is
/// never repeated in one.
pub fn is_ledger_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= MAX_NAME
        && name.starts_with(plain)
        && name.ends_with(plain)
        && name.chars().all(|c| plain(c) || c == '-' || c == '_')
}

/// What `code set` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Set {
    Given,
    /// The ledger had this code already.
    Already,
}

/// Where the codes are kept.
#[derive(Debug, Clone)]
pub struct CodeFile {
    path: PathBuf,
}

impl CodeFile {
    /// The codes in a config home. They are in a file of their own, because `config.toml` is
    /// shared with other programs and is not this one's to rewrite.
    pub fn in_home(home: &Path) -> CodeFile {
        CodeFile {
            path: home.join("t3-adapter").join("codes.toml"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every code given so far. No file is no codes yet; a file that cannot be used is an error.
    pub fn load(&self) -> Result<Codes, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Codes::new()),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                return Err(self.damaged("it is not text"))
            }
            Err(e) => {
                return Err(format!(
                    "The codes file {} could not be read just now: {e}. It was left as it is, so \
                     try again.",
                    self.path.display()
                ))
            }
        };
        let table: toml::Table = text.parse().map_err(|e| self.invalid(&e))?;
        // The format comes first, because a later one may hold anything.
        match table.get("format").and_then(toml::Value::as_integer) {
            Some(FORMAT) => {}
            Some(_) => return Err(self.damaged("another version of this program wrote it")),
            None => return Err(self.damaged("it has no format number")),
        }
        let record: Record = table.try_into().map_err(|e| self.invalid(&e))?;
        let mut seen = BTreeSet::new();
        for (ledger, code) in &record.codes {
            if !is_ledger_name(ledger) || !is_code(code) {
                return Err(self.damaged(&format!("`{ledger}` = `{code}` is not a ledger's code")));
            }
            if !seen.insert(code) {
                return Err(self.damaged(&format!("it gives {code} to two ledgers")));
            }
        }
        Ok(record.codes)
    }

    /// Plans for the listed ledgers and writes down the codes that are new. `accept` sees the plan
    /// first, and nothing is written when it refuses.
    pub fn settle(
        &self,
        listed: &BTreeSet<String>,
        accept: impl Fn(&Plan) -> Result<(), String>,
    ) -> Result<Plan, String> {
        let planned = plan(&self.load()?, listed);
        accept(&planned)?;
        if planned.new.is_empty() {
            return Ok(planned);
        }
        // Another run may have given a code since, so it is planned again from what it left.
        self.change(|codes| {
            let planned = plan(codes, listed);
            accept(&planned)?;
            codes.extend(planned.new.clone());
            Ok(planned)
        })
    }

    /// Gives a ledger its first code.
    pub fn set(&self, ledger: &str, code: &str) -> Result<Set, String> {
        if !is_ledger_name(ledger) {
            return Err(LeftOut::NotAName(brief(ledger)).to_string());
        }
        let code = &read_code(code)?;
        self.change(|codes| {
            if let Some(has) = codes.get(ledger) {
                return if has == code {
                    Ok(Set::Already)
                } else {
                    Err(format!(
                        "`{ledger}` has the code {has}, and a code is never changed: an issue key \
                         such as {has}-12 may be written down somewhere."
                    ))
                };
            }
            if let Some((owner, _)) = codes.iter().find(|(_, given)| *given == code) {
                return Err(format!(
                    "{code} is the code of `{owner}`, and a code is never given to another \
                     ledger, even when the first one is gone. Choose another."
                ));
            }
            codes.insert(ledger.to_string(), code.to_string());
            Ok(Set::Given)
        })
    }

    /// Reads, changes and writes the file while no other run of this program can. The lock is on a
    /// file beside it, because writing replaces the file itself.
    fn change<T>(&self, change: impl FnOnce(&mut Codes) -> Result<T, String>) -> Result<T, String> {
        let unwritable =
            |e: std::io::Error| format!("{} could not be written: {e}.", self.path.display());
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(unwritable)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))
            .map_err(unwritable)?;
        let asked = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(e)) => return Err(unwritable(e)),
                Err(TryLockError::WouldBlock) if asked.elapsed() < LOCK_PATIENCE => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(format!(
                        "{} is being written by another run of ikigai-t3-adapter. Try again in a \
                         moment.",
                        self.path.display()
                    ))
                }
            }
        }
        let before = self.load()?;
        let mut codes = before.clone();
        let done = change(&mut codes)?;
        if codes != before {
            self.store(codes).map_err(unwritable)?;
        }
        Ok(done)
    }

    fn store(&self, codes: Codes) -> std::io::Result<()> {
        let record = Record {
            format: FORMAT,
            codes,
        };
        let text = toml::to_string(&record).map_err(std::io::Error::other)?;
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(HEADING.as_bytes())?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }

    fn invalid(&self, e: &toml::de::Error) -> String {
        self.damaged(e.message())
    }

    /// The file was read and is no use. It may hold the only record of the codes, so nothing
    /// writes over it.
    fn damaged(&self, why: &str) -> String {
        format!(
            "The codes file {} cannot be used: {why}. It was left as it is. Correct it or bring \
             back a copy. Without it, a ledger may get another code than the one in T3's issue \
             keys.",
            self.path.display()
        )
    }
}

/// The code a person asked for, in capitals.
pub fn read_code(code: &str) -> Result<String, String> {
    let capitals = code.to_ascii_uppercase();
    if is_code(&capitals) {
        Ok(capitals)
    } else {
        Err(format!(
            "`{code}` cannot be a code. A code is letters and digits, starting with a letter, and \
             at most {MAX_NAME} of them."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn codes(pairs: &[(&str, &str)]) -> Codes {
        let owned = |(ledger, code): &(&str, &str)| (ledger.to_string(), code.to_string());
        pairs.iter().map(owned).collect()
    }

    fn scratch() -> (tempfile::TempDir, CodeFile) {
        let home = tempfile::tempdir().unwrap();
        let file = CodeFile::in_home(home.path());
        (home, file)
    }

    fn settle(file: &CodeFile, listed: &[&str]) -> Plan {
        file.settle(&names(listed), |_| Ok(())).unwrap()
    }

    #[test]
    fn a_name_makes_its_code_and_a_number_makes_none() {
        let (_home, file) = scratch();
        let plan = settle(&file, &["my-app", "2026", "notes_2"]);
        let given = codes(&[("my-app", "MYAPP"), ("notes_2", "NOTES2")]);
        assert_eq!(plan.shown, given);
        assert_eq!(file.load().unwrap(), given);
        let said: Vec<String> = plan.left_out.iter().map(LeftOut::to_string).collect();
        assert_eq!(
            said,
            [
                "`2026` is not shown: its name makes no code, because a code starts with a letter. \
              Give it one with `ikigai-t3-adapter code set 2026 <CODE>`."
            ]
        );

        assert_eq!(file.set("2026", "Y2026"), Ok(Set::Given));
        assert_eq!(settle(&file, &["2026"]).shown, codes(&[("2026", "Y2026")]));
    }

    #[test]
    fn names_that_make_one_code_get_none_until_a_person_decides() {
        let (_home, file) = scratch();
        let plan = settle(&file, &["my-app", "my_app", "other"]);
        assert_eq!(plan.shown, codes(&[("other", "OTHER")]));
        assert_eq!(
            plan.left_out[0].to_string(),
            "`my-app` and `my_app` are not shown: their names make the same code, MYAPP. Give one \
             of them another with `ikigai-t3-adapter code set my-app <CODE>`."
        );
        file.set("my-app", "APP").unwrap();
        let plan = settle(&file, &["my-app", "my_app"]);
        assert_eq!(plan.shown, codes(&[("my-app", "APP"), ("my_app", "MYAPP")]));
        assert_eq!(
            listed(&["a", "b", "c"].map(String::from)),
            "`a`, `b` and `c`"
        );
    }

    #[test]
    fn nothing_is_written_when_the_plan_is_refused() {
        let (_home, file) = scratch();
        let refused = file.settle(&names(&["fine"]), |_| Err("no".to_string()));
        assert_eq!(refused, Err("no".to_string()));
        assert!(!file.path().exists());
    }

    #[test]
    fn a_retired_code_comes_back_to_its_own_ledger_and_to_no_other() {
        let (_home, file) = scratch();
        settle(&file, &["my-app", "other"]);
        let kept = std::fs::read(file.path()).unwrap();
        // `my-app` is gone, or the grant stopped reading it, or nothing is filed in it.
        assert_eq!(settle(&file, &["other"]).shown.len(), 1);
        assert_eq!(settle(&file, &[]).shown.len(), 0);
        assert_eq!(std::fs::read(file.path()).unwrap(), kept);

        let plan = settle(&file, &["myapp", "other"]);
        assert_eq!(plan.shown, codes(&[("other", "OTHER")]));
        assert_eq!(
            plan.left_out[0].to_string(),
            "`myapp` is not shown: its name makes the code MYAPP, which belongs to `my-app`. Give \
             it another with `ikigai-t3-adapter code set myapp <CODE>`."
        );
        let refused = file.set("myapp", "MYAPP").unwrap_err();
        assert_eq!(
            refused,
            "MYAPP is the code of `my-app`, and a code is never given to another ledger, even \
             when the first one is gone. Choose another."
        );
        let plan = settle(&file, &["my-app"]);
        assert_eq!(plan.shown, codes(&[("my-app", "MYAPP")]));
        assert_eq!(std::fs::read(file.path()).unwrap(), kept);
    }

    #[test]
    fn a_code_is_never_changed() {
        let (_home, file) = scratch();
        settle(&file, &["my-app"]);
        assert_eq!(file.set("my-app", "MYAPP"), Ok(Set::Already));
        assert_eq!(
            file.set("my-app", "APP").unwrap_err(),
            "`my-app` has the code MYAPP, and a code is never changed: an issue key such as \
             MYAPP-12 may be written down somewhere."
        );
    }

    #[test]
    fn only_what_t3_can_read_is_a_code() {
        assert_eq!(read_code("app2").unwrap(), "APP2");
        for bad in ["", "2APP", "MY-APP", "MY_APP", "É", "A B", &"A".repeat(65)] {
            let refused = read_code(bad).unwrap_err();
            assert_eq!(
                refused,
                format!(
                    "`{bad}` cannot be a code. A code is letters and digits, starting with a \
                     letter, and at most 64 of them."
                )
            );
        }
    }

    #[test]
    fn a_name_gonk_would_not_give_never_reaches_a_command() {
        for bad in [
            "x; reboot",
            "$(x)",
            "-x",
            "x-",
            "Upper",
            "a:b",
            "",
            "\u{1b}[2J",
        ] {
            let plan = plan(&Codes::new(), &names(&[bad]));
            assert_eq!(plan.left_out, [LeftOut::NotAName(brief(bad))]);
            let said = plan.left_out[0].to_string();
            assert!(!said.contains("code set"), "{said}");
            let (_home, file) = scratch();
            assert_eq!(file.set(bad, "X"), Err(said));
        }
    }

    #[test]
    fn a_damaged_file_is_refused_and_left_as_it_is() {
        let (_home, file) = scratch();
        settle(&file, &["my-app"]);
        let good = std::fs::read_to_string(file.path()).unwrap();
        assert!(
            good.ends_with("format = 1\n\n[codes]\nmy-app = \"MYAPP\"\n"),
            "{good}"
        );
        for (bad, why) in [
            ("format = 1\n[codes\n".to_string(), "cannot be used"),
            (good.replace("format = 1", "format = 2"), "another version"),
            (good.replace("format = 1\n", ""), "it has no format number"),
            (format!("{good}other = \"MYAPP\"\n"), "gives MYAPP to two"),
            (format!("{good}other = \"2\"\n"), "is not a ledger's code"),
            (
                format!("{good}\"a b\" = \"AB\"\n"),
                "is not a ledger's code",
            ),
            (format!("{good}[more]\n"), "unknown field"),
            (String::new(), "it has no format number"),
        ] {
            assert_ne!(bad, good);
            std::fs::write(file.path(), &bad).unwrap();
            let start = format!("The codes file {} cannot be used: ", file.path().display());
            for refused in [
                file.load().unwrap_err(),
                file.settle(&names(&["new"]), |_| Ok(())).unwrap_err(),
                file.set("new", "NEW").unwrap_err(),
            ] {
                assert!(refused.starts_with(&start), "{refused}");
                assert!(refused.contains(why), "{refused}");
                assert!(!refused.contains('\n'), "{refused}");
            }
            assert_eq!(std::fs::read_to_string(file.path()).unwrap(), bad);
        }
        std::fs::remove_file(file.path()).unwrap();
        std::fs::create_dir(file.path()).unwrap();
        let refused = file.set("new", "NEW").unwrap_err();
        assert!(refused.contains("could not be read just now"), "{refused}");
    }

    #[test]
    fn writers_at_the_same_time_lose_nothing() {
        let (_home, file) = scratch();
        let writers: Vec<_> = (0..8)
            .map(|n| {
                let file = file.clone();
                std::thread::spawn(move || match n % 2 {
                    0 => assert_eq!(file.set(&format!("l{n}"), &format!("L{n}")), Ok(Set::Given)),
                    _ => assert_eq!(settle(&file, &[&format!("l{n}")]).new.len(), 1),
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let expected = (0..8).map(|n| (format!("l{n}"), format!("L{n}")));
        assert_eq!(file.load().unwrap(), expected.collect());
        // Nothing half-written is left beside it.
        let mut left: Vec<_> = std::fs::read_dir(file.path().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["codes.lock", "codes.toml"]);
    }

    #[test]
    fn a_writer_that_never_finishes_is_not_waited_for() {
        let (_home, file) = scratch();
        settle(&file, &["my-app"]);
        let lock = File::open(file.path().with_extension("lock")).unwrap();
        lock.lock().unwrap();
        let asked = Instant::now();
        let refused = file.set("other", "OTHER").unwrap_err();
        assert!(
            refused.contains("is being written by another run"),
            "{refused}"
        );
        assert!(asked.elapsed() < LOCK_PATIENCE * 2);
        // Reading needs no lock, so T3 still sees the ledgers that have codes.
        assert_eq!(settle(&file, &["my-app"]).shown.len(), 1);
    }
}
