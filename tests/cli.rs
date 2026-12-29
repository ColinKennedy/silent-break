use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(dir: &Path, args: &[&str], expected: i32) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_silent-break"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(expected), "{out:?}");
    out
}

fn compare(old: &str, new: &str) -> Vec<Value> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.py"), old).unwrap();
    fs::write(dir.path().join("b.py"), new).unwrap();
    let out = run(dir.path(), &["files", "a.py", "b.py", "--json"], 0);
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn handler_now_covers_nested_parse() {
    let from = include_str!("fixtures/handler/before.py");
    let to = include_str!("fixtures/handler/after.py");
    assert!(compare(from, include_str!("fixtures/handler/equivalent.py")).is_empty());
    let changes = compare(from, to);
    assert_eq!(changes.len(), 1);
    let item = &changes[0];
    assert_eq!(item["code"], "SB101");
    assert_eq!(item["scope"], "load");
    assert_eq!(item["callee"], "parse");
    assert_eq!(item["before"]["line"], 21);
    assert_eq!(item["after"]["line"], 17);
    assert_eq!(item["after"]["context"][0], "except ValueError");
    assert_eq!(
        compare(to, from)[0]["after"]["context"],
        serde_json::json!([])
    );
}

#[test]
fn exceptions_only_cover_try_body() {
    let from = include_str!("fixtures/try_suites/before.py");
    let changes = compare(from, include_str!("fixtures/try_suites/after.py"));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["callee"], "a");
    assert!(compare(from, &from.replace("OSError", "(OSError)")).is_empty());
}

#[test]
fn nested_handlers_and_bare_except() {
    let old = include_str!("fixtures/nested_handlers/before.py");
    let new = include_str!("fixtures/nested_handlers/after.py");
    assert_eq!(
        compare(old, new)[0]["after"]["context"],
        serde_json::json!(["except", "except* OSError"])
    );
}

#[test]
fn early_exit_and_equivalent_positive_branch() {
    let old = include_str!("fixtures/early_exit/before.py");
    let new = include_str!("fixtures/early_exit/equivalent.py");
    assert!(compare(old, new).is_empty());
    let changed = compare(old, include_str!("fixtures/early_exit/after.py"));
    assert_eq!(changed[0]["code"], "SB102");
    assert_eq!(changed[0]["before"]["context"][0], "if ok");
}

#[test]
fn elif_and_else_track_prior_tests() {
    let new = include_str!("fixtures/branches/after.py");
    let changes = compare(include_str!("fixtures/branches/before.py"), new);
    assert_eq!(
        changes[0]["after"]["context"],
        serde_json::json!(["unless ok", "if valid"])
    );
    assert_eq!(
        changes[1]["after"]["context"],
        serde_json::json!(["unless ok", "unless valid"])
    );
}

#[test]
fn loop_context_excludes_iterator_and_else() {
    let new = include_str!("fixtures/loop/after.py");
    let changes = compare(include_str!("fixtures/loop/before.py"), new);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["code"], "SB103");
    assert_eq!(changes[0]["callee"], "process");
}

#[test]
fn context_managers_enter_left_to_right() {
    let changes = compare(
        include_str!("fixtures/managers/before.py"),
        include_str!("fixtures/managers/after.py"),
    );
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["code"], "SB104");
    assert_eq!(
        changes[0]["after"]["context"],
        serde_json::json!(["with a()"])
    );
    assert_eq!(
        changes[1]["after"]["context"],
        serde_json::json!(["with a()", "with b()"])
    );
}

#[test]
fn skip_ambiguous_and_deferred_calls() {
    let old = include_str!("fixtures/deferred/before.py");
    let new = include_str!("fixtures/deferred/after.py");
    assert!(compare(old, new).is_empty());
    assert!(compare(new, old).is_empty());
}

#[test]
fn does_not_report_expression_renames_or_mock_argument_changes() {
    let old = include_str!("fixtures/renames/before.py");
    let new = include_str!("fixtures/renames/after.py");
    assert!(compare(old, new).is_empty());
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn compares_committed_blobs_from_subdirectory_and_handles_errors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    fs::create_dir(root.join("sub")).unwrap();
    for (i, content) in ["send()\n", "if ok:\n    send()\n", "bad syntax!\n"]
        .iter()
        .enumerate()
    {
        fs::write(root.join("two words.py"), content).unwrap();
        fs::write(
            root.join("another.py"),
            format!("{}other()\n", "\n".repeat(i)),
        )
        .unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "fixture"]);
    }
    let sub = root.join("sub");
    let args = [
        "git",
        "--base",
        "HEAD~2",
        "--head",
        "HEAD~1",
        "--fail-on-change",
    ];
    let result = run(&sub, &args, 1);
    let report = String::from_utf8(result.stdout).unwrap();
    assert!(report.contains("two words.py:2  if ok"), "{report}");
    assert!(run(root, &["git", "--base", "HEAD~2"], 2).stdout.is_empty());
    assert!(
        run(root, &["git", "--base", "invalid-revision"], 2)
            .stdout
            .is_empty()
    );
    assert!(
        run(root, &["git", "--base", "HEAD", "--fail-on-change"], 0)
            .stdout
            .is_empty()
    );
}

#[test]
fn equivalent_conditional_expressions_keep_the_guard() {
    let old = include_str!("fixtures/short_circuit/before.py");
    for new in [
        include_str!("fixtures/short_circuit/conditional.py"),
        include_str!("fixtures/short_circuit/and_guard.py"),
        include_str!("fixtures/short_circuit/or_guard.py"),
    ] {
        assert!(compare(old, new).is_empty());
    }
    assert_eq!(
        compare(old, include_str!("fixtures/short_circuit/reversed.py"))[0]["code"],
        "SB102"
    );
}

#[test]
fn repeated_calls_follow_their_arguments_not_their_positions() {
    let from = include_str!("fixtures/repeated/before.py");
    let to = include_str!("fixtures/repeated/after.py");
    let changes = compare(from, to);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["before"]["line"], 2);
    assert_eq!(changes[0]["after"]["line"], 2);
    assert_eq!(changes[0]["code"], "SB102");
}

#[test]
fn repeated_identical_calls_are_not_paired_by_position() {
    let old = include_str!("fixtures/ambiguous/before.py");
    let new = include_str!("fixtures/ambiguous/after.py");
    let changes = compare(old, new);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["after"]["line"], 3);
}

#[test]
fn worktree_includes_staged_and_unstaged_edits_with_stats_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    fs::create_dir(root.join("sub")).unwrap();
    for file in ["one.py", "sub/two.py"] {
        fs::write(root.join(file), "save()\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture"]);
    fs::write(root.join("one.py"), "if ok:\n    save()\n").unwrap();
    git(root, &["add", "one.py"]);
    fs::write(root.join("sub/two.py"), "with lock():\n    save()\n").unwrap();
    fs::write(root.join("untracked.py"), "bad syntax!").unwrap();
    let result = run(
        &root.join("sub"),
        &["git", "--worktree", "--json", "--stats", "--fail-on-change"],
        1,
    );
    let explicit = run(root, &["git", "--base", "HEAD", "--worktree", "--json"], 0);
    assert_eq!(result.stdout, explicit.stdout);
    let committed = run(
        root,
        &["git", "--base", "HEAD", "--head", "HEAD", "--json"],
        0,
    );
    assert_eq!(String::from_utf8(committed.stdout).unwrap().trim(), "[]");
    let conflict = run(
        root,
        &["git", "--base", "HEAD", "--head", "HEAD", "--worktree"],
        2,
    );
    assert!(
        String::from_utf8(conflict.stderr)
            .unwrap()
            .contains("cannot be used with")
    );
    let findings: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(findings.len(), 2);
    let stats = String::from_utf8(result.stderr).unwrap();
    assert!(
        stats.contains("Calls paired: 2. Unpaired before: 0. Unpaired after: 1."),
        "{stats}"
    );
}

#[test]
fn same_depth_guard_change_identifies_the_boundary_case() {
    let old = include_str!("fixtures/boundary/before.py");
    let changes = compare(old, include_str!("fixtures/boundary/after.py"));
    assert_eq!(changes[0]["code"], "SB102");
    assert!(changes[0]["advice"].as_str().unwrap().contains("equality"));
    assert!(compare(old, &old.replace("size", "length")).is_empty());
}

#[test]
fn nested_contexts_report_only_the_changed_boundaries() {
    let old = include_str!("fixtures/nested_contexts/before.py");
    let new = include_str!("fixtures/nested_contexts/after.py");
    let changes = compare(old, new);
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["code"], "SB103");
    assert_eq!(changes[1]["code"], "SB104");
}

#[test]
fn try_else_preserves_failure_boundary() {
    let old = include_str!("fixtures/try_else/before.py");
    let new = include_str!("fixtures/try_else/after.py");
    assert!(compare(old, new).is_empty());
}
