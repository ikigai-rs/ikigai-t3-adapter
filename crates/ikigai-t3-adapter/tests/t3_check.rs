//! `scripts/t3-check` on copies in `scripts/fixtures/`, with no network: it passes on T3's own
//! files, and fails in words on a changed query, on a release that no longer reads the setting or
//! names it only in comments, and prints T3's lines without control characters.

use std::path::PathBuf;
use std::process::Command;

fn check(fixture: &str) -> (Option<i32>, String) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("sh")
        .arg(root.join("scripts/t3-check"))
        .arg("--from")
        .arg(root.join("scripts/fixtures").join(fixture))
        .output()
        .unwrap();
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn the_pinned_queries_pass() {
    let (code, said) = check("same");
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("are the same as those of T3 Code v0.1.17.\n"),
        "{said}"
    );
    assert!(
        said.contains(" still reads T3CODE_LINEAR_API_URL.\n"),
        "{said}"
    );
}

#[test]
fn a_changed_query_fails_with_the_difference() {
    let (code, said) = check("changed-query");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("differ from those of T3 Code v0.1.17, which this adapter answers."));
    assert!(said.contains("\n     urlKey\n+    name\n   }\n"), "{said}");
    assert!(
        said.contains(" still reads T3CODE_LINEAR_API_URL.\n"),
        "{said}"
    );
}

const NOT_FOUND: &str = " does not read T3CODE_LINEAR_API_URL in LinearApi.ts in the one way \
     this script\nknows, Config.String(\"T3CODE_LINEAR_API_URL\") outside a comment. If it no longer \
     reads it, a T3 server of that release\nwould send the adapter's key to Linear, and say \
     \"Linear rejected the API key\".\nDo not use that release with the adapter until a person \
     has read its LinearApi.ts.\n";

#[test]
fn a_release_without_the_setting_fails() {
    let (code, said) = check("no-setting");
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("are the same as those of T3 Code v0.1.17.\n"),
        "{said}"
    );
    assert!(said.contains(NOT_FOUND), "{said}");
}

#[test]
fn the_setting_named_only_in_comments_fails() {
    let (code, said) = check("setting-in-comment");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains(NOT_FOUND), "{said}");
    assert!(!said.contains("still reads"), "{said}");
}

#[test]
fn a_difference_carries_no_control_characters() {
    let fixture = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/fixtures/escape/LinearApi.graphql"),
    )
    .unwrap();
    assert!(fixture.contains("\u{1b}]0;title\u{7}\u{1b}[31mred\u{1b}[0m\r\tend"));
    let (code, said) = check("escape");
    assert_eq!(code, Some(1), "{said}");
    // macOS's diff starts a new `+` line at a carriage return and GNU's does not.
    assert!(
        said.contains("\n+    # ]0;title[31mred[0m\n+\tend\n")
            || said.contains("\n+    # ]0;title[31mred[0m\tend\n"),
        "{said:?}"
    );
    assert!(
        !said
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "{said:?}"
    );
}
