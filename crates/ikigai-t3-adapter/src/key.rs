//! The local key: what T3 sends with every request, and all it can present.
//!
//! It opens nothing but this adapter's loopback door. gonk never sees it. The file keeps its
//! SHA-256 and its expiry, never the key, and making a new one replaces the old.

use std::io::Write;
use std::path::{Path, PathBuf};

use data_encoding::{BASE32_NOPAD, HEXLOWER};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// How long a key works.
pub const LIFETIME: SignedDuration = SignedDuration::from_hours(90 * 24);

/// What every key starts with, so a person can tell what a pasted string is for.
pub const KEY_PREFIX: &str = "gonkt3_";

const FORMAT: u32 = 1;

/// The key file as written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    /// The file's format, so a later version can tell this one from its own.
    format: u32,
    /// The SHA-256 of the whole key, prefix included, in lowercase hexadecimal.
    sha256: String,
    expires: Timestamp,
}

/// A key that was just made. This is the only time it exists in readable form.
pub struct NewKey {
    pub key: String,
    pub expires: Timestamp,
}

/// What a presented key turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Good,
    /// The right key, past its time.
    Expired(Timestamp),
    Wrong,
}

/// Where the key's digest is kept.
#[derive(Debug, Clone)]
pub struct KeyFile {
    path: PathBuf,
}

impl KeyFile {
    /// The key file in a config home. It is a file of its own, because `config.toml` is shared
    /// with other programs and is not this one's to rewrite.
    pub fn in_home(home: &Path) -> KeyFile {
        KeyFile {
            path: home.join("t3-adapter").join("key.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Makes a key and stores its digest, replacing any earlier one, which stops working.
    pub fn replace(&self, now: Timestamp) -> Result<NewKey, String> {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret)
            .map_err(|e| format!("The system gave no random numbers for a key: {e}."))?;
        let key = format!("{KEY_PREFIX}{}", BASE32_NOPAD.encode(&secret));
        let expires = now
            .checked_add(LIFETIME)
            .map_err(|e| format!("This machine's clock cannot date a key: {e}."))?;
        self.store(&Record {
            format: FORMAT,
            sha256: HEXLOWER.encode(&Sha256::digest(&key)),
            expires,
        })
        .map_err(|e| format!("{} could not be written: {e}.", self.path.display()))?;
        Ok(NewKey { key, expires })
    }

    /// Judges a presented key. The file is read each time, so a new key works, and the old one
    /// stops, without a restart.
    pub fn check(&self, presented: &[u8], now: Timestamp) -> Result<Verdict, String> {
        let record = self.load()?;
        let stored = HEXLOWER
            .decode(record.sha256.as_bytes())
            .ok()
            .filter(|digest| digest.len() == 32)
            .ok_or_else(|| self.damaged("its digest is damaged"))?;
        let same: bool = Sha256::digest(presented).as_slice().ct_eq(&stored).into();
        Ok(match (same, now < record.expires) {
            (false, _) => Verdict::Wrong,
            (true, true) => Verdict::Good,
            (true, false) => Verdict::Expired(record.expires),
        })
    }

    /// Whether there is a key at all, and when it stops working.
    pub fn expires(&self) -> Result<Timestamp, String> {
        self.load().map(|record| record.expires)
    }

    fn load(&self) -> Result<Record, String> {
        let text = std::fs::read_to_string(&self.path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "There is no key yet. Run `ikigai-t3-adapter key new`.".to_string()
            }
            std::io::ErrorKind::InvalidData => self.damaged("it is not text"),
            // A new key would not cure this, so the sentence does not send anyone to make one.
            _ => format!(
                "The key file {} could not be read just now: {e}. Your key may still be good, so \
                 try again.",
                self.path.display()
            ),
        })?;
        let record: Record =
            serde_json::from_str(&text).map_err(|e| self.damaged(&e.to_string()))?;
        if record.format != FORMAT {
            return Err(self.damaged("another version of this program wrote it"));
        }
        Ok(record)
    }

    /// The file was read and is no use. A new key replaces it.
    fn damaged(&self, why: &str) -> String {
        format!(
            "The key file {} cannot be used: {why}. Run `ikigai-t3-adapter key new` to replace it.",
            self.path.display()
        )
    }

    fn store(&self, record: &Record) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, record)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        // `tempfile` creates it 0600; the rename keeps that, whatever an older file's mode was.
        file.persist(&self.path)?;
        Ok(())
    }
}

/// The day a timestamp falls on, in UTC, for a sentence.
pub fn day(at: Timestamp) -> String {
    at.strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> (tempfile::TempDir, KeyFile) {
        let home = tempfile::tempdir().unwrap();
        let file = KeyFile::in_home(home.path());
        (home, file)
    }

    #[test]
    fn a_key_works_for_ninety_days_and_no_longer() {
        let (_home, file) = scratch();
        let now: Timestamp = "2026-12-24T12:00:00Z".parse().unwrap();
        let new = file.replace(now).unwrap();
        assert_eq!(day(new.expires), "2027-03-24");
        let last = new.expires - SignedDuration::from_secs(1);
        let check = |at| file.check(new.key.as_bytes(), at).unwrap();
        assert_eq!(check(last), Verdict::Good);
        assert_eq!(check(new.expires), Verdict::Expired(new.expires));
    }

    #[test]
    fn a_key_is_32_bytes_and_never_the_same_twice() {
        let (_home, file) = scratch();
        let now = Timestamp::now();
        let (a, b) = (file.replace(now).unwrap(), file.replace(now).unwrap());
        assert_ne!(a.key, b.key);
        let secret = a.key.strip_prefix(KEY_PREFIX).unwrap();
        assert_eq!(BASE32_NOPAD.decode(secret.as_bytes()).unwrap().len(), 32);
    }

    #[test]
    fn a_file_this_version_cannot_read_is_refused_and_named() {
        let (_home, file) = scratch();
        assert!(file.expires().unwrap_err().contains("There is no key yet"));
        file.replace(Timestamp::now()).unwrap();
        let good = std::fs::read_to_string(file.path()).unwrap();
        for (bad, says) in [
            (
                good.replace("\"format\": 1", "\"format\": 2"),
                "another version",
            ),
            ("{".to_string(), "cannot be used"),
        ] {
            assert_ne!(bad, good);
            std::fs::write(file.path(), bad).unwrap();
            let refused = file.check(b"x", Timestamp::now()).unwrap_err();
            assert!(refused.contains(says), "{refused}");
            assert!(refused.contains("key new"), "{refused}");
        }
        std::fs::write(file.path(), [0xff]).unwrap();
        assert!(file.expires().unwrap_err().contains("it is not text"));
    }

    #[test]
    fn a_file_that_cannot_be_read_does_not_condemn_the_key() {
        let (_home, file) = scratch();
        // A directory in its place fails to read, as a machine out of file handles would.
        std::fs::create_dir_all(file.path()).unwrap();
        let refused = file.check(b"x", Timestamp::now()).unwrap_err();
        assert!(
            refused.contains("could not be read just now: "),
            "{refused}"
        );
        assert!(refused.ends_with(". Your key may still be good, so try again."));
        assert!(!refused.contains("key new"), "{refused}");
    }
}
