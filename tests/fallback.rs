use serde_json::Value;
use std::{fs, process::Command};

const AFTER: &str = include_str!("fixtures/warning/explicit_fallback/after.py");

fn scan(after: &str, flags: &[&str]) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("before.py"),
        include_str!("fixtures/warning/explicit_fallback/before.py"),
    )
    .unwrap();
    fs::write(dir.path().join("after.py"), after).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(dir.path())
        .args([
            "files",
            "before.py",
            "after.py",
            "--json",
            "--fail-on-change",
        ])
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn keep_callbacks_interrupts_and_cancellation_in_default() {
    let strict = scan(AFTER, &[]);
    let calls: Vec<_> = strict
        .iter()
        .map(|item| item["callee"].as_str().unwrap())
        .collect();
    assert_eq!(calls, ["callback", "client.read", "input"]);
    let expanded = scan(AFTER, &["--expanded"]);
    assert_eq!(expanded.len(), 6);
    for (item, line) in expanded.iter().zip([6, 12]) {
        assert_eq!(item["change"]["after"][0]["line"], line);
        assert!(item["advice"].as_str().unwrap().contains("fallback"));
    }
    assert_eq!(expanded[2]["callee"], "record.format");
}

#[test]
fn changed_fallback_requires_review() {
    // Windows checkouts may use CRLF, which the multi-line replacement would not match.
    let source = AFTER.replace("\r\n", "\n");
    for (original, replacement, call) in [
        ("return None", "return False", "cursor.fetchone"),
        ("return \"\"", "return None", "path.exists"),
        ("row is None", "row is missing", "cursor.fetchone"),
        (
            "return record.format()\n    except Exception:\n        return None",
            "return record.format()\n    except Exception:\n        return False",
            "record.format",
        ),
    ] {
        let changed = source.replacen(original, replacement, 1);
        assert_ne!(changed, source, "{original:?} is not in the fixture");
        let strict = scan(&changed, &[]);
        assert!(
            strict.iter().any(|item| item["callee"] == call),
            "{strict:?}"
        );
    }
}
