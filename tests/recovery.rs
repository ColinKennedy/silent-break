use serde_json::Value;
use std::{fs, process::Command};

const BEFORE: &str = include_str!("fixtures/warning/redispatch/before.py");
const AFTER: &str = include_str!("fixtures/warning/redispatch/after.py");

fn scan(before: &str, after: &str, flags: &[&str]) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("before.py"), before).unwrap();
    fs::write(dir.path().join("after.py"), after).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(dir.path())
        .args(["files", "before.py", "after.py", "--json"])
        .args(flags)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn retains_uncertainty_when_all_translations_are_present() {
    assert!(scan(BEFORE, AFTER, &[]).is_empty());
    let expanded = scan(BEFORE, AFTER, &["--expanded"]);
    assert_eq!(expanded.len(), 2, "{expanded:?}");
    let advice = expanded[0]["advice"].as_str().unwrap();
    for part in [
        "isinstance",
        "transport.CertificateError",
        "transport.DataError",
        "close()",
    ] {
        assert!(advice.contains(part), "{advice}");
    }
    assert!(
        expanded[1]["advice"]
            .as_str()
            .unwrap()
            .contains("FileNotFoundError")
    );
    let broad = scan(BEFORE, AFTER, &["--all-changes"]);
    assert_eq!(broad.iter().filter(|r| r["code"] == "SB101").count(), 2);
}

#[test]
fn changes_to_a_translation_or_its_conditions_still_warn() {
    for (old, new) in [
        ("transport.CertificateError", "transport.OtherError"),
        ("isinstance(error,", "isinstance(previous,"),
        ("raise InvalidCertificate()", "raise ReadError()"),
        ("missing is not None", "missing is None"),
        ("find_missing(*error.args)", "find_missing(None)"),
        (
            "raise PartialRead(missing, cause=error)",
            "raise PartialRead(0, cause=error)",
        ),
        (
            "raise ReadError() from error",
            "raise ReadError() from None",
        ),
        ("stream.close()", "return None"),
        ("raise NotFound() from error", "return None"),
    ] {
        let changed = AFTER.replacen(old, new, 1);
        assert_eq!(scan(BEFORE, &changed, &[]).len(), 1, "{old} -> {new}");
    }
}

#[test]
fn incompatible_or_unrelated_types_do_not_count_as_coverage() {
    for (old, new) in [
        ("FileNotFoundError", "TypeError"),
        ("transport.DataError", "other.DataError"),
    ] {
        let findings = scan(&BEFORE.replace(old, new), &AFTER.replace(old, new), &[]);
        assert_eq!(findings.len(), 1, "{old} -> {new}");
    }
}

#[test]
fn shared_handler_must_preserve_the_return_and_default() {
    let before = include_str!("fixtures/warning/shared_return/before.py");
    let after = include_str!("fixtures/warning/shared_return/after.py");
    assert!(scan(before, after, &[]).is_empty());
    let expanded = scan(before, after, &["--expanded"]);
    assert_eq!(expanded[0]["change"]["after"][0]["line"], 4);
    for changed in [
        after.replace("return None", "return False"),
        after.replace("raise", "return None"),
        after.replace("store.read()", "store.read(1)"),
    ] {
        assert_eq!(scan(before, &changed, &[]).len(), 1);
    }
}
