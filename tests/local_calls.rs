use serde_json::Value;
use std::{path::Path, process::Command};

fn scan(case: &str, options: &[&str]) -> Vec<Value> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/warning")
        .join(case);
    let output = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(directory)
        .args(["files", "before.py", "after.py", "--json"])
        .args(options)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn uncertain_adapters_require_expanded_review() {
    assert!(scan("local_calls", &[]).is_empty());
    let items = scan("local_calls", &["--expanded"]);
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0]["callee"], "source.read");
    assert!(items[0]["advice"].as_str().unwrap().contains("translates"));
    assert_eq!(items[1]["callee"], "self.prepare");
    assert!(items[1]["advice"].as_str().unwrap().contains("setup call"));
    assert_eq!(items[1]["change"]["before"].as_array().unwrap().len(), 2);
    assert_eq!(items[1]["change"]["after"], serde_json::json!([]));
}

#[test]
fn explicit_raise_and_changed_fallback_still_warn() {
    for flags in [&[][..], &["--expanded"]] {
        let items = scan("local_calls_strict", flags);
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0]["callee"], "source.read");
        assert_eq!(items[1]["callee"], "self.prepare");
    }
}
