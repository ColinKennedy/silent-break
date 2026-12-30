use serde_json::Value;
use std::{path::Path, process::Command};

fn scan(group: &str, paths: [&str; 2], options: &[&str]) -> Vec<Value> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(group)
        .join("argument_filter");
    let output = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(directory)
        .arg("files")
        .args(paths)
        .args(options)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn removed_filters_report_the_exclusion_and_the_unchanged_call() {
    let paths = ["before.py", "after.py"];
    assert!(scan("warning", paths, &[]).is_empty());
    let items = scan("warning", paths, &["--expanded"]);
    assert_eq!(items.len(), 3, "{items:?}");
    assert!(items.iter().all(|item| item["code"] == "SB106"));
    let item = &items[0];
    assert_eq!(item["callee"], "query.select_related");
    assert_eq!(item["before"]["line"], 10);
    assert_eq!(item["after"]["line"], 6);
    let filter = &item["change"]["before"][0];
    assert_eq!(filter["line"], 8);
    assert_eq!(filter["text"], "filter field not in deferred");
    assert_eq!(item["change"]["after"], serde_json::json!([]));
    assert!(item["advice"].as_str().unwrap().contains("*fields"));
    assert_eq!(items[1]["callee"], "sender.send");
    assert_eq!(items[2]["callee"], "storage.archive");
}

#[test]
fn adding_filters_or_changing_the_source_is_quiet() {
    for (group, paths) in [
        ("warning", ["after.py", "before.py"]),
        ("good", ["before.py", "after.py"]),
    ] {
        let items = scan(group, paths, &["--expanded"]);
        assert!(items.is_empty(), "{items:?}");
    }
}
