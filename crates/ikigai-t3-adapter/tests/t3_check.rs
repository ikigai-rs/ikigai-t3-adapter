//! `scripts/t3-check` on copies in `scripts/fixtures/`, with no network: it passes on T3's own
//! files, and fails in words on a changed query and on a release that no longer reads the setting.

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

#[test]
fn a_release_without_the_setting_fails() {
    let (code, said) = check("no-setting");
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("are the same as those of T3 Code v0.1.17.\n"),
        "{said}"
    );
    assert!(
        said.contains(
            " no longer reads T3CODE_LINEAR_API_URL in LinearApi.ts. A T3 server of that\nrelease \
             would send the adapter's key to Linear, and say \"Linear rejected the API key\".\n"
        ),
        "{said}"
    );
}
