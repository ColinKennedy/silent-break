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
    let out = run(
        dir.path(),
        &["files", "a.py", "b.py", "--json", "--all-changes"],
        0,
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn focus_checks_short_circuit_edits_in_both_directions_and_keeps_writes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/focus");
    for (old, new) in [("before.py", "after.py"), ("after.py", "before.py")] {
        let out = run(&dir, &["files", old, new, "--focus", "--json"], 0);
        let changes: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(changes.len(), 4);
        assert_eq!(changes[0]["callee"], "store.publish");
        assert!(
            changes[0]["advice"]
                .as_str()
                .unwrap()
                .contains("first condition false")
        );
        assert_eq!(changes[1]["callee"], "store.save");
        assert_eq!(changes[2]["callee"], "store.record");
        assert_eq!(changes[3]["callee"], "prepare");
    }
    run(
        &dir,
        &[
            "files",
            "before.py",
            "after.py",
            "--focus",
            "--fail-on-change",
        ],
        2,
    );
}

#[test]
fn validation_checks_specific_handlers_and_unchanged_importers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = include_str!("fixtures/warning/validation/before.py");
    let new = include_str!("fixtures/warning/validation/after.py");
    let caller = include_str!("fixtures/warning/validation/caller.py");
    git(root, &["init", "-q"]);
    fs::write(root.join("reader.py"), old).unwrap();
    fs::write(root.join("caller.py"), caller).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(root.join("reader.py"), new).unwrap();
    let report = run(root, &["git", "--worktree", "--fail-on-change"], 1);
    assert!(
        String::from_utf8_lossy(&report.stdout).contains("AttributeError handler at caller.py:9")
    );
    git(root, &["commit", "-qam", "validate"]);
    let result = run(root, &["git", "--base", "HEAD~1", "--fail-on-change"], 1);
    assert_eq!(report.stdout, result.stdout);
    let args = ["files", "old.py", "reader.py", "--fail-on-change"];
    fs::write(root.join("old.py"), old).unwrap();
    run(root, &args, 0);
    run(root, &[&args[..], &["--expanded"]].concat(), 0);
    for (handler, expected) in [
        ("MissingNode", 1),
        ("AttributeError", 1),
        ("Exception", 0),
        ("(AttributeError, MissingNode)", 0),
        ("KeyError", 0),
    ] {
        let local = caller
            .replace("from reader import read as render", "")
            .replace("render(node)", "read(node)")
            .replace("(AttributeError, KeyError)", handler);
        fs::write(root.join("old.py"), format!("{old}\n{local}")).unwrap();
        fs::write(
            root.join("reader.py"),
            format!("{new}\n{local}").replace("node is None", "not node"),
        )
        .unwrap();
        run(root, &args, expected);
    }
}

#[test]
fn adding_recovery_is_quiet_but_extending_an_existing_fallback_is_not() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning");
    for flags in [vec![], vec!["--expanded"]] {
        let args = [
            &["files", "before.py", "after.py", "--fail-on-change"][..],
            &flags,
        ]
        .concat();
        run(&fixtures.join("handler_fallthrough"), &args, 0);
        run(&fixtures.join("handler"), &args, 1);
    }
}

#[test]
fn a_chained_exception_matters_when_a_caller_distinguishes_the_types() {
    let dir = tempfile::tempdir().unwrap();
    let caller = "\n\ndef display(data):\n    try:\n        return decode(data)\n    except InvalidInput:\n        return None\n";
    for name in ["before.py", "after.py"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/warning/handler_fallthrough")
            .join(name);
        fs::write(
            dir.path().join(name),
            fs::read_to_string(path).unwrap() + caller,
        )
        .unwrap();
    }
    for (a, b) in [("before.py", "after.py"), ("after.py", "before.py")] {
        let out = run(
            dir.path(),
            &["files", a, b, "--json", "--fail-on-change"],
            1,
        );
        let changes: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        assert!(changes.iter().any(|r| {
            r["callee"] == "parse" && r["advice"].as_str().unwrap().contains("InvalidInput")
        }));
    }
}

#[test]
fn expanded_adds_guard_changes_but_skips_recovery() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning");
    let args = [
        "files",
        "before.py",
        "after.py",
        "--json",
        "--fail-on-change",
    ];
    for (flags, expected) in [
        (vec![], vec!["client.local", "callback"]),
        (
            vec!["--expanded"],
            vec!["client.local", "record.save", "callback", "load", "export"],
        ),
    ] {
        let out = run(
            &fixtures.join("selection"),
            &[&args[..], &flags].concat(),
            1,
        );
        let changes: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|r| r["callee"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
    run(&fixtures.join("handler"), &args, 1);
    run(&fixtures.join("loop"), &args, 0);
    run(
        &fixtures.join("loop"),
        &[&args[..], &["--expanded", "--all-changes"]].concat(),
        2,
    );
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
fn groups_shared_branch_sites_but_keeps_independent_edits_and_call_suppressions() {
    let old = include_str!("fixtures/warning/grouped_guards/before.py");
    let new = include_str!("fixtures/warning/grouped_guards/after.py");
    let changes = compare(old, new);
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["callee"], "save");
    assert_eq!(changes[0]["change"]["before"], serde_json::json!([]));
    assert_eq!(
        changes[0]["change"]["after"],
        serde_json::json!([{ "line": 5, "text": "ready" }])
    );
    let calls = changes[0]["related_calls"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["callee"], "broadcast");
    assert_eq!(calls[0]["after"]["context"][1], "if notify");
    assert_eq!(calls[1]["callee"], "rollback");
    assert_eq!(calls[1]["after"]["context"][0], "unless ready");
    assert_eq!(changes[1]["callee"], "archive");
    assert_eq!(changes[1]["change"]["after"][0]["line"], 11);

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("before.py"), old).unwrap();
    fs::write(
        dir.path().join("after.py"),
        new.replace("save()", "save()  # noqa: SB102"),
    )
    .unwrap();
    let args = [
        "files",
        "before.py",
        "after.py",
        "--fail-on-change",
        "--all-changes",
    ];
    let out = run(dir.path(), &[&args[..], &["--stats"]].concat(), 1);
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("2 calls in publish"));
    assert!(report.contains("After boundary  after.py:5  ready"));
    assert!(!report.contains("save()"));
    let stats = String::from_utf8(out.stderr).unwrap();
    assert!(stats.contains("Findings: 2. Call findings: 3."));

    let out = run(
        dir.path(),
        &[&args[..], &["--json", "--per-call"]].concat(),
        1,
    );
    let separate: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(separate.len(), 3);
    assert_eq!(separate[0]["callee"], "broadcast");
    assert_eq!(separate[0]["change"]["after"][0]["line"], 5);
    assert!(separate[0].get("related_calls").is_none());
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
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0]["after"]["context"],
        serde_json::json!(["unless ok", "if valid"])
    );
    assert_eq!(
        changes[0]["related_calls"][0]["after"]["context"],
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
        "--all-changes",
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
        &[
            "git",
            "--worktree",
            "--json",
            "--stats",
            "--fail-on-change",
            "--all-changes",
        ],
        1,
    );
    let explicit = run(
        root,
        &[
            "git",
            "--base",
            "HEAD",
            "--worktree",
            "--json",
            "--all-changes",
        ],
        0,
    );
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
                    "--all-changes",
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
        "--all-changes",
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

#[test]
fn helper_extraction_does_not_pair_unrelated_reads() {
    let before = include_str!("fixtures/good/extraction/before.py");
    let after = include_str!("fixtures/good/extraction/after.py");
    assert!(compare(before, after).is_empty());
    assert!(compare(after, before).is_empty());
}

#[test]
fn removing_a_wrapper_exposes_the_original_type() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/handler_fallthrough");
    let out = run(
        &dir,
        &["files", "after.py", "before.py", "--fail-on-change"],
        1,
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("converted TypeError to InvalidInput"));
}

#[test]
fn narrowing_a_catch_explains_the_risk_and_both_choices() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/narrow_handler");
    let out = run(
        &dir,
        &[
            "files",
            "before.py",
            "after.py",
            "--json",
            "--fail-on-change",
        ],
        1,
    );
    let changes: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    let advice = changes[0]["advice"].as_str().unwrap();
    assert!(!advice.contains("Restore 'except Exception'"));
    for part in [
        "caught Exception",
        "only (ValueError, RuntimeError)",
        "escape",
        "add only those types",
        "ignore[SB101]",
    ] {
        assert!(advice.contains(part), "{advice}");
    }
}

#[test]
fn removed_conditional_handler_explains_both_paths() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/conditional_recovery");
    let out = run(
        &dir,
        &[
            "files",
            "before.py",
            "after.py",
            "--json",
            "--fail-on-change",
        ],
        1,
    );
    let changes: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(changes.len(), 1);
    let advice = changes[0]["advice"].as_str().unwrap();
    for part in [
        "RuntimeError, TypeError",
        "not source.available()",
        "raised ValueError",
        "otherwise let execution continue",
        "ignore[SB101]",
    ] {
        assert!(advice.contains(part), "{advice}");
    }
}

#[test]
fn adding_a_type_to_the_same_catch_is_quiet() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/extended_catch");
    let args = ["files", "before.py", "after.py", "--fail-on-change"];
    run(&dir, &args, 0);
    run(&dir, &[&args[..], &["--expanded"]].concat(), 0);
    run(&dir, &[&args[..], &["--all-changes"]].concat(), 1);
}

#[test]
fn no_return_stops_execution_without_proving_exception_identity() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/no_return");
    let before = fs::read_to_string(dir.join("before.py")).unwrap();
    let after = fs::read_to_string(dir.join("after.py")).unwrap();
    let args = ["files", "before.py", "after.py", "--fail-on-change"];
    run(&dir, &args, 0);
    let out = run(&dir, &[&args[..], &["--expanded"]].concat(), 1);
    assert!(String::from_utf8_lossy(&out.stdout).contains("NoReturn helper"));
    assert_eq!(compare(&before, &after).len(), 1);
    assert_eq!(
        compare(&before, &after.replace("-> Exit", "-> None")).len(),
        2
    );
    assert_eq!(
        compare(&before, &after.replace("def reject", "async def reject")).len(),
        2
    );
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("before.py"), before).unwrap();
    fs::write(
        temp.path().join("after.py"),
        after.replace("typing.NoReturn", "None"),
    )
    .unwrap();
    run(temp.path(), &args, 1);
}

#[test]
fn expanded_identifies_the_retry_instead_of_the_pause() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/retry");
    let args = [
        "files",
        "before.py",
        "after.py",
        "--fail-on-change",
        "--json",
    ];
    run(&dir, &args, 0);
    let out = run(&dir, &[&args[..], &["--expanded"]].concat(), 1);
    let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["callee"], "read");
    assert_eq!(rows[0]["after"]["line"], 7);
}

#[test]
fn finally_advice_covers_both_directions_and_groups_calls() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/finally");
    for (a, b, side, question) in [
        ("before.py", "after.py", "after", "always safe"),
        ("after.py", "before.py", "before", "skipped safely"),
    ] {
        let args = ["files", a, b, "--json", "--fail-on-change"];
        for flag in [vec![], vec!["--expanded"], vec!["--all-changes"]] {
            let out = run(&dir, &[&args[..], &flag].concat(), 1);
            let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["code"], "SB105");
            assert_eq!(rows[0]["change"][side][0]["line"], 7);
            assert_eq!(rows[0]["related_calls"][0]["callee"], "connection.close");
            let advice = rows[0]["advice"].as_str().unwrap();
            for part in [question, "close()", "commit()"] {
                assert!(advice.contains(part));
            }
        }
        run(&dir, &[&args[..], &["--ignore", "SB105"]].concat(), 0);
    }
}

#[test]
fn expanded_reports_lost_requirements_unless_still_enforced() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/removed_requirement");
    let args = [
        "files",
        "before.py",
        "after.py",
        "--fail-on-change",
        "--json",
    ];
    run(&dir, &args, 0);
    run(
        &dir,
        &[
            "files",
            "after.py",
            "before.py",
            "--expanded",
            "--fail-on-change",
        ],
        0,
    );
    let out = run(&dir, &[&args[..], &["--expanded"]].concat(), 1);
    let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["callee"], "send");
    assert_eq!(rows[1]["callee"], "save");
    for row in rows {
        assert!(
            row["advice"]
                .as_str()
                .unwrap()
                .contains("lost one of two requirements")
        );
    }
}

#[test]
fn all_rules_report_boundary_and_call_lines_in_both_formats() {
    for (fixture, code, boundary, before, after) in [
        ("handler", "SB101", 18, 21, 17),
        ("grouped_guards", "SB102", 5, 5, 6),
        ("loop", "SB103", 1, 2, 2),
        ("managers", "SB104", 1, 2, 1),
        ("finally", "SB105", 7, 6, 9),
    ] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/warning")
            .join(fixture);
        let mut args = vec!["files", "before.py", "after.py", "--all-changes"];
        for per_call in [false, true] {
            if per_call {
                args.push("--per-call");
            }
            let text = String::from_utf8(run(&dir, &args, 0).stdout).unwrap();
            assert!(text.contains(&format!("After boundary  after.py:{boundary}  ")));
            assert!(text.contains(&format!("Before  before.py:{before}  ")));
            assert!(text.contains(&format!("After   after.py:{after}  ")));
            let out = run(&dir, &[&args[..], &["--json"]].concat(), 0);
            let items: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
            let item = &items[0];
            assert_eq!(item["code"], code);
            assert_eq!(item["change"]["after"][0]["line"], boundary);
            assert_eq!(item["before"]["line"], before);
            assert_eq!(item["after"]["line"], after);
        }
    }
}

#[test]
fn context_manager_must_preserve_the_translation() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/warning/context_extraction");
    let args = ["files", "before.py", "after.py", "--fail-on-change"];
    run(&dir, &args, 0);
    run(&dir, &[&args[..], &["--expanded"]].concat(), 0);
    run(&dir, &[&args[..], &["--all-changes"]].concat(), 1);
    let temp = tempfile::tempdir().unwrap();
    fs::copy(dir.join("before.py"), temp.path().join("before.py")).unwrap();
    let after = fs::read_to_string(dir.join("after.py")).unwrap();
    for (from, to) in [
        ("FileExistsError", "RuntimeError"),
        ("except ValueError", "except TypeError"),
        ("@contextmanager", "@custom"),
        ("client.put()", "client.put(force=True)"),
        ("yield", "yield from other()"),
        ("self._translate()", "self._other()"),
    ] {
        fs::write(temp.path().join("after.py"), after.replace(from, to)).unwrap();
        let output = run(temp.path(), &args, 1);
        assert!(String::from_utf8_lossy(&output.stdout).contains("SB101"));
    }
    // A copied expression can lose access to the caller's local parameter.
    for file in ["before.py", "after.py"] {
        let source = fs::read_to_string(dir.join(file)).unwrap();
        fs::write(
            temp.path().join(file),
            source.replace("self.path", "client.path"),
        )
        .unwrap();
    }
    run(temp.path(), &args, 1);
}
