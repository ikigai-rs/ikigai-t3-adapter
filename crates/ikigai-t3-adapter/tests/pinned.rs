//! The adapter supports one T3 release, and the copies under `tests/t3/` are that release's files.

mod common;

use common::generated::Generated;
use common::operations::Operations;
use data_encoding::HEXLOWER;
use ikigai_t3_adapter::{PINNED_T3, SUPPORTED_T3};
use sha2::{Digest, Sha256};

/// The supported releases as every sentence names them, the release the copies are from, and the
/// SHA-256 of its `SHA256SUMS`. They change together or a test fails.
const SUPPORTED: &str = "v0.1.17 and v0.1.18";
const PIN: (&str, &str) = (
    "v0.1.17",
    "1db3308ec0482d9d93154a0d2f63e20951668321faf1bcffd861ce64f835addd",
);

fn digest(file: &str) -> String {
    let bytes = std::fs::read(common::pinned(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    HEXLOWER.encode(&Sha256::digest(bytes))
}

#[test]
fn the_copies_are_the_supported_releases_files() {
    assert_eq!(SUPPORTED_T3, SUPPORTED);
    assert_eq!(PINNED_T3, PIN.0);
    assert!(SUPPORTED_T3.starts_with(PINNED_T3));
    assert_eq!(digest("SHA256SUMS"), PIN.1);
    let sums = std::fs::read_to_string(common::pinned("SHA256SUMS")).unwrap();
    let mut listed = Vec::new();
    for line in sums.lines() {
        let (sum, file) = line.split_once("  ").unwrap();
        assert_eq!(digest(file), sum, "{file}");
        listed.push(file);
    }
    assert_eq!(
        listed,
        ["LICENSE", "LinearApi.graphql", "LinearApi.graphql.ts"]
    );
}

#[test]
fn both_copies_name_the_same_12_operations() {
    let operations = Operations::pinned();
    let names = operations.names();
    assert_eq!(names.len(), 12);
    assert_eq!(names, Generated::pinned().operations());
}
