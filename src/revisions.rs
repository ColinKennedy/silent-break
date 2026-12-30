//! Read blobs from the two commits without checking out or importing either tree.
use crate::{
    Source,
    config::{self, Config, Ignored},
};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{Command, Stdio},
};

fn git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    String::from_utf8(output.stdout).map_err(|e| format!("expected UTF-8 from git: {e}"))
}

fn resolve(revision: &str) -> Result<String, String> {
    let id = git(&[
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{revision}^{{commit}}"),
    ])
    .map_err(|e| format!("cannot resolve {revision:?}: {e}"))?;
    Ok(id.trim().to_owned())
}

// One request at a time keeps the pipe bounded and avoids a Git process per blob.
fn read_blob(input: &mut impl Write, output: &mut impl BufRead, id: &str) -> io::Result<String> {
    writeln!(input, "{id}")?;
    input.flush()?;
    let mut header = String::new();
    output.read_line(&mut header)?;
    let size = header
        .trim_end()
        .strip_prefix(&format!("{id} blob "))
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or_else(|| io::Error::other(format!("unexpected git cat-file header: {header:?}")))?;
    let mut bytes = vec![0; size];
    output.read_exact(&mut bytes)?;
    let mut end = [0];
    output.read_exact(&mut end)?;
    if end[0] != b'\n' {
        return Err(io::Error::other("invalid git blob delimiter"));
    }
    String::from_utf8(bytes).map_err(io::Error::other)
}
pub fn compare(
    base: &str,
    head: Option<&str>,
    config: &mut Config,
    mut review: impl FnMut(Source, Source, Ignored) -> Result<(), String>,
) -> Result<(), String> {
    let base = resolve(base)?;
    let head = head.map(resolve).transpose()?;
    let mut args = vec![
        "diff",
        "--raw",
        "-z",
        "--no-abbrev",
        "--no-ext-diff",
        "--no-textconv",
        "--find-renames",
        "--diff-filter=MR",
        &base,
    ];
    args.extend(head.as_deref());
    args.extend(["--", ":(top,glob)**/*.py", ":(top,glob)**/*.pyw"]);
    let changes = git(&args)?;
    if changes.is_empty() {
        return Ok(());
    }
    let root = config::root()?;
    let mut child = Command::new("git")
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git cat-file: {e}"))?;
    let mut input = child.stdin.take().expect("piped stdin");
    let mut output = BufReader::new(child.stdout.take().expect("piped stdout"));
    let result = review_changes(
        &changes,
        |path| config.ignored(&root.join(path)),
        &mut review,
        |id, path| {
            if head.is_none() && id.bytes().all(|c| c == b'0') {
                let mut source = Source::read(root.join(path))?;
                source.path = path.to_owned();
                return Ok(source);
            }
            let text =
                read_blob(&mut input, &mut output, id).map_err(|e| format!("{path}: {e}"))?;
            Ok(Source {
                path: path.to_owned(),
                text,
            })
        },
    );
    drop(input);
    drop(output);
    let status = child.wait().map_err(|e| e.to_string())?;
    result?;
    if !status.success() {
        return Err(format!("git cat-file: {status}"));
    }
    Ok(())
}

/// Only inspect tracked caller candidates when a new guard needs evidence.
pub fn callers(
    head: Option<&str>,
    names: &[String],
    config: &mut Config,
    mut inspect: impl FnMut(Source),
) -> Result<(), String> {
    let root = config::root()?;
    let revision = head.map(resolve).transpose()?;
    let mut command = Command::new("git");
    command
        .current_dir(&root)
        .args(["grep", "-lz", "-F", "--no-textconv"]);
    for name in names {
        command.arg("-e").arg(name);
    }
    command
        .args(revision.iter())
        .args(["--", ":(glob)**/*.py", ":(glob)**/*.pyw"]);
    let output = command.output().map_err(|e| format!("git grep: {e}"))?;
    if output.status.code() == Some(1) {
        return Ok(());
    }
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let paths = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    for entry in paths.split_terminator('\0') {
        let path = if revision.is_some() {
            entry
                .split_once(':')
                .ok_or("missing revision in git grep output")?
                .1
        } else {
            entry
        };
        if config.ignored(&root.join(path))?.all() {
            continue;
        }
        let text = if revision.is_some() {
            git(&["cat-file", "blob", entry])?
        } else {
            std::fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"))?
        };
        if text.contains("except") {
            inspect(Source {
                path: path.to_owned(),
                text,
            });
        }
    }
    Ok(())
}

fn review_changes(
    changes: &str,
    mut policy: impl FnMut(&str) -> Result<Ignored, String>,
    review: &mut impl FnMut(Source, Source, Ignored) -> Result<(), String>,
    mut blob: impl FnMut(&str, &str) -> Result<Source, String>,
) -> Result<(), String> {
    let mut fields = changes.split_terminator('\0');
    while let Some(header) = fields.next() {
        let words: Vec<_> = header.split_whitespace().collect();
        let [old_mode, new_mode, old, new, status] = words[..] else {
            return Err(format!("unexpected git diff header: {header:?}"));
        };
        let before = fields.next().ok_or("missing base path")?;
        let after = if status.starts_with('R') {
            fields.next().ok_or("missing head path")?
        } else {
            before
        };
        // Exclude symlinks, submodules and mode-only changes.
        if old_mode.starts_with(":100") && new_mode.starts_with("100") && old != new {
            let ignored = policy(after)?;
            if !ignored.all() {
                review(blob(old, before)?, blob(new, after)?, ignored)?;
            }
        }
    }
    Ok(())
}
