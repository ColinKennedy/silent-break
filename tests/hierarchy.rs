use serde_json::Value;
use std::{path::Path, process::Command};

fn scan(case: &str, before: &str, after: &str, flags: &[&str], expected: usize) -> Vec<Value> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/warning")
        .join(case);
    let output = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(dir)
        .args(["files", before, after, "--fail-on-change", "--json"])
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(i32::from(expected > 0)),
        "{output:?}"
    );
    let findings: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(findings.len(), expected, "{findings:?}");
    findings
}

fn check_handler(findings: &[Value], callee: &str, old: &str, new: &str) {
    let item = findings
        .iter()
        .find(|r| r["callee"] == callee)
        .unwrap_or_else(|| panic!("Missing {callee} in {findings:?}"));
    assert_eq!(item["code"], "SB101");
    assert_eq!(item["before"]["context"][0], format!("except {old}"));
    assert_eq!(item["after"]["context"][0], format!("except {new}"));
    let advice = item["advice"].as_str().unwrap();
    assert!(advice.contains(old) && advice.contains(new), "{advice}");
}

#[test]
fn narrowing_builtin_and_local_handlers_reports_both_exception_names() {
    for flags in [&[][..], &["--expanded"]] {
        let findings = scan("hierarchy", "before.py", "after.py", flags, 2);
        check_handler(
            &findings,
            "import_module",
            "ImportError",
            "ModuleNotFoundError",
        );
        check_handler(&findings, "catalog.fetch", "CatalogError", "MissingEntry");
    }
}

#[test]
fn widening_builtin_and_local_handlers_is_quiet() {
    for flags in [&[][..], &["--expanded"]] {
        scan("hierarchy", "after.py", "before.py", flags, 0);
    }
}

#[test]
fn an_unknown_exception_relationship_needs_expanded_review() {
    scan("unresolved_handler", "before.py", "after.py", &[], 0);
    let findings = scan(
        "unresolved_handler",
        "before.py",
        "after.py",
        &["--expanded"],
        1,
    );
    check_handler(&findings, "store.read", "ReadError", "CorruptRecord");
}
