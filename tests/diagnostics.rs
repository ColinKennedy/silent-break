use serde_json::Value;
use std::{path::Path, process::Command};

fn scan(mode: &[&str]) -> Vec<Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/handler_effects"),
        )
        .args([
            "files",
            "before.py",
            "after.py",
            "--json",
            "--fail-on-change",
        ])
        .args(mode)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn advice<'a>(findings: &'a [Value], scope: &str) -> &'a str {
    findings
        .iter()
        .find(|finding| finding["scope"] == scope && finding["code"] == "SB101")
        .unwrap_or_else(|| panic!("Missing {scope} in {findings:?}"))["advice"]
        .as_str()
        .unwrap()
}

#[test]
fn reports_lost_return_values_and_partial_coverage() {
    for mode in [&[][..], &["--expanded"], &["--all-changes"]] {
        let findings = scan(mode);
        for (scope, handler, result) in [
            ("history", "bare except", "[]"),
            ("refresh", "bare except", "None"),
            ("load", "KeyError", "None"),
        ] {
            let message = advice(&findings, scope);
            assert!(message.contains(handler), "{message}");
            assert!(
                message.contains(&format!("returned `{result}`")),
                "{message}"
            );
            assert!(message.contains("propagate"), "{message}");
        }
        let message = advice(&findings, "revise");
        assert!(message.contains("no longer covered"), "{message}");
        assert!(!message.contains("was removed"), "{message}");
    }
}

#[test]
fn distinguishes_rethrows_from_conversions() {
    let findings = scan(&[]);
    let message = advice(&findings, "save");
    assert!(
        message.contains("InvalidInput") && message.contains("re-raise"),
        "{message}"
    );
    assert!(
        message.contains("Busy handler can raise InvalidInput"),
        "{message}"
    );
    let message = advice(&findings, "poll");
    assert!(
        message.contains("TimeoutError") && message.contains("Offline"),
        "{message}"
    );
    let expanded = scan(&["--expanded"]);
    let message = advice(&expanded, "import_archive");
    assert!(
        message.contains("BadArchive") && message.contains("raised ValueError"),
        "{message}"
    );
}

#[test]
fn shows_the_recovery_at_stake() {
    let findings = scan(&[]);
    for (scope, effect) in [
        ("restore", "returned `None`"),
        ("evaluate", "KeyboardInterrupt and SystemExit"),
        ("record", "called `recorder.halt()`"),
        ("collect", "continued the loop"),
        ("display", "returned `view.message`"),
        ("parse_value", "returns `0`"),
    ] {
        let message = advice(&findings, scope);
        assert!(message.contains(effect), "{message}");
    }
}
