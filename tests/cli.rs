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
    let from = include_str!("fixtures/warning/handler/before.py");
    let to = include_str!("fixtures/warning/handler/after.py");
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
    let from = include_str!("fixtures/warning/try_suites/before.py");
    let changes = compare(from, include_str!("fixtures/warning/try_suites/after.py"));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["callee"], "a");
}

#[test]
fn nested_handlers_and_bare_except() {
    let old = include_str!("fixtures/warning/nested_handlers/before.py");
    let new = include_str!("fixtures/warning/nested_handlers/after.py");
    assert_eq!(
        compare(old, new)[0]["after"]["context"],
        serde_json::json!(["except", "except* OSError"])
    );
}

#[test]
fn call_moves_before_early_exit() {
    let old = include_str!("fixtures/warning/early_exit/before.py");
    let changed = compare(old, include_str!("fixtures/warning/early_exit/after.py"));
    assert_eq!(changed[0]["code"], "SB102");
    assert_eq!(changed[0]["before"]["context"][0], "if ok");
}

#[test]
fn elif_and_else_track_prior_tests() {
    let new = include_str!("fixtures/warning/branches/after.py");
    let changes = compare(include_str!("fixtures/warning/branches/before.py"), new);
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
    let new = include_str!("fixtures/warning/loop/after.py");
    let changes = compare(include_str!("fixtures/warning/loop/before.py"), new);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["code"], "SB103");
    assert_eq!(changes[0]["callee"], "process");
}

#[test]
fn context_managers_enter_left_to_right() {
    let changes = compare(
        include_str!("fixtures/warning/managers/before.py"),
        include_str!("fixtures/warning/managers/after.py"),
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
    let old = include_str!("fixtures/good/deferred/before.py");
    let new = include_str!("fixtures/good/deferred/after.py");
    assert!(compare(old, new).is_empty());
    assert!(compare(new, old).is_empty());
}

#[test]
fn does_not_report_expression_renames_or_mock_argument_changes() {
    let old = include_str!("fixtures/good/renames/before.py");
    let new = include_str!("fixtures/good/renames/after.py");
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
    for (i, content) in [
        "send()\n",
        include_str!("fixtures/error/invalid_syntax/before.py"),
        include_str!("fixtures/error/invalid_syntax/after.py"),
    ]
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
fn reversed_short_circuit_changes_the_guard() {
    let old = include_str!("fixtures/warning/short_circuit/before.py");

    assert_eq!(
        compare(old, include_str!("fixtures/warning/short_circuit/after.py"))[0]["code"],
        "SB102"
    );
}

#[test]
fn repeated_calls_follow_their_arguments_not_their_positions() {
    let from = include_str!("fixtures/warning/repeated/before.py");
    let to = include_str!("fixtures/warning/repeated/after.py");
    let changes = compare(from, to);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["before"]["line"], 2);
    assert_eq!(changes[0]["after"]["line"], 2);
    assert_eq!(changes[0]["code"], "SB102");
}

#[test]
fn repeated_identical_calls_are_not_paired_by_position() {
    let old = include_str!("fixtures/warning/ambiguous/before.py");
    let new = include_str!("fixtures/warning/ambiguous/after.py");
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
    let old = include_str!("fixtures/warning/boundary/before.py");
    let changes = compare(old, include_str!("fixtures/warning/boundary/after.py"));
    assert_eq!(changes[0]["code"], "SB102");
    assert!(changes[0]["advice"].as_str().unwrap().contains("equality"));
}

#[test]
fn nested_contexts_report_only_the_changed_boundaries() {
    let old = include_str!("fixtures/warning/nested_contexts/before.py");
    let new = include_str!("fixtures/warning/nested_contexts/after.py");
    let changes = compare(old, new);
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["code"], "SB103");
    assert_eq!(changes[1]["code"], "SB104");
}

#[test]
fn try_else_preserves_failure_boundary() {
    let old = include_str!("fixtures/good/try_else/before.py");
    let new = include_str!("fixtures/good/try_else/after.py");
    assert!(compare(old, new).is_empty());
}

#[test]
fn every_fixture_matches_its_directory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (group, status) in [("good", 0), ("warning", 1), ("error", 2)] {
        for entry in fs::read_dir(root.join(group)).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.is_dir() {
                continue;
            }
            let out = run(
                &dir,
                &[
                    "files",
                    "before.py",
                    "after.py",
                    "--json",
                    "--fail-on-change",
                ],
                status,
            );
            if status == 2 {
                assert!(out.stdout.is_empty());
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("after after.py"),
                    "{dir:?}"
                );
            } else {
                let findings: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
                assert_eq!(findings.is_empty(), status == 0, "{dir:?}");
            }
        }
    }
}

#[test]
fn filters_current_file_before_counting_or_failing() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir_all(dir.join("src/feature")).unwrap();
    fs::write(
        dir.join("old.py"),
        include_str!("fixtures/warning/nested_contexts/before.py"),
    )
    .unwrap();
    fs::write(
        dir.join("src/feature/new.py"),
        include_str!("fixtures/warning/nested_contexts/after.py"),
    )
    .unwrap();
    let args = [
        "files",
        "old.py",
        "src/feature/new.py",
        "--json",
        "--fail-on-change",
        "--stats",
    ];
    fs::write(
        dir.join("pyproject.toml"),
        r#"[tool.silent-break.lint.per-file-ignores]
"src/**/*.py" = ["SB103"]
"unrelated" = ["SB"]
"#,
    )
    .unwrap();
    let out = run(dir, &args, 1);
    let results: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["code"], "SB104");
    assert!(String::from_utf8_lossy(&out.stderr).contains("Findings: 1"));
    fs::write(
        dir.join("src/pyproject.toml"),
        "[tool.silent-break.lint.per-file-ignores]\nfeature=['SB']",
    )
    .unwrap();
    assert_eq!(run(dir, &args, 0).stdout, b"[]\n");
    run(dir, &[&args[..], &["--isolated"]].concat(), 1);
    run(dir, &[&args[..], &["--ignore", "SB999"]].concat(), 2);
    fs::write(dir.join("src/feature/new.py"), "invalid python !").unwrap();
    run(dir, &args, 0);
    run(
        dir,
        &[&args[..], &["--isolated", "--exclude", "feature"]].concat(),
        0,
    );
}

#[test]
fn inline_directives_are_local_and_code_specific() {
    let base = include_str!("fixtures/warning/nested_contexts/before.py");
    let head = include_str!("fixtures/warning/nested_contexts/after.py");
    for suffix in [
        "update()  # noqa: SB103, E501",
        "# silent-break: ignore[SB103]\n    update()",
    ] {
        let results = compare(base, &head.replace("update()", suffix));
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["code"], "SB104");
    }
    assert_eq!(
        compare(base, &head.replace("update()", "update('# noqa')")).len(),
        2
    );
    assert!(compare(base, &head.replace("update()", "update()  # noqa")).is_empty());
}
