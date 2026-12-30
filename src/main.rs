mod analysis;
mod config;
mod revisions;

use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(flatten)]
    options: config::Options,
    #[command(subcommand)]
    input: Input,
    /// Print a JSON array, including [] for a clean comparison.
    #[arg(long, global = true)]
    json: bool,
    /// Print each changed call separately, including its changed boundary lines.
    #[arg(long, global = true)]
    per_call: bool,
    /// Include additional handlers, guard changes and removed filters on *args.
    #[arg(long, global = true, conflicts_with_all = ["focus", "all_changes"])]
    expanded: bool,
    /// Use the broad comparison, including loops and context managers.
    #[arg(long, global = true, conflicts_with = "focus")]
    all_changes: bool,
    /// Experimental shortlist of guard changes. Can miss findings.
    #[arg(long, global = true, conflicts_with = "fail_on_change")]
    focus: bool,
    /// Show comparison coverage on stderr, including unmatched calls on each side.
    #[arg(long, global = true)]
    stats: bool,
    /// Return 1 for review findings. Errors always return 2.
    #[arg(long, global = true)]
    fail_on_change: bool,
}

#[derive(Subcommand)]
enum Input {
    /// Compare two Python files without executing them.
    Files { before: PathBuf, after: PathBuf },
    /// Compare a Git revision with another commit or tracked files on disk.
    Git {
        /// Earlier commit. Defaults to HEAD with --worktree.
        #[arg(long, required_unless_present = "worktree")]
        base: Option<String>,
        /// Later commit. Defaults to HEAD for commit comparisons.
        #[arg(long, conflicts_with = "worktree")]
        head: Option<String>,
        /// Use tracked files on disk, including staged and unstaged edits.
        #[arg(long)]
        worktree: bool,
    },
}
struct Source {
    path: String,
    text: String,
}

impl Source {
    fn read(path: PathBuf) -> Result<Self, String> {
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            path: path.display().to_string(),
            text,
        })
    }
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    let mut config = config::Config::new(cli.options)?;
    let mut report = analysis::Report {
        mode: if cli.all_changes {
            analysis::Mode::All
        } else if cli.focus {
            analysis::Mode::Focus
        } else if cli.expanded {
            analysis::Mode::Expanded
        } else {
            analysis::Mode::Strict
        },
        ..Default::default()
    };
    let disabled = config.no_inline_ignores;
    match cli.input {
        Input::Files { before, after } => {
            let path = after
                .canonicalize()
                .map_err(|e| format!("{}: {e}", after.display()))?;
            let ignored = config.ignored(&path)?;
            if !ignored.all() {
                report.compare(
                    Source::read(before)?,
                    Source::read(after)?,
                    ignored,
                    disabled,
                )?;
            }
        }
        Input::Git {
            base,
            head,
            worktree,
        } => {
            let base = base.as_deref().unwrap_or("HEAD");
            let target = if worktree {
                None
            } else {
                Some(head.as_deref().unwrap_or("HEAD"))
            };
            revisions::compare(base, target, &mut config, |old, new, ignored| {
                report.compare(old, new, ignored, disabled)
            })?;
            let names = report.pending_functions();
            if !names.is_empty() {
                revisions::callers(target, &names, &mut config, |source| {
                    report.check_callers(source)
                })?;
            }
        }
    }

    report.finish_review();
    let groups = report.items(cli.per_call);
    if cli.stats {
        let call_count = report.findings.len();
        let finding_count = groups.len();
        eprintln!(
            "Files compared: {}. Calls paired: {}. Unpaired before: {}. Unpaired after: {}. Findings: {finding_count}. Call findings: {call_count}.",
            report.files,
            report.paired,
            report.before - report.paired,
            report.after - report.paired,
        );
    }
    if cli.json {
        let json = serde_json::to_string_pretty(&groups);
        println!("{}", json.map_err(|e| e.to_string())?);
    } else {
        for group in groups {
            println!("{group}");
        }
    }
    Ok(ExitCode::from(u8::from(
        cli.fail_on_change && !report.findings.is_empty(),
    )))
}

fn main() -> ExitCode {
    run(Cli::parse()).unwrap_or_else(|error| {
        eprintln!("silent-break: {error}");
        ExitCode::from(2)
    })
}
