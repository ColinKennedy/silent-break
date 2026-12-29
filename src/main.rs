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
    let mut report = analysis::Report::default();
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
        }
    }

    if cli.stats {
        eprintln!(
            "Files compared: {}. Calls paired: {}. Unpaired before: {}. Unpaired after: {}. Findings: {}.",
            report.files,
            report.paired,
            report.before - report.paired,
            report.after - report.paired,
            report.findings.len()
        );
    }
    let findings = report.findings;
    if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&findings).map_err(|e| e.to_string())?
        );
    } else {
        for finding in &findings {
            println!("{finding}");
        }
    }
    Ok(ExitCode::from(u8::from(
        cli.fail_on_change && !findings.is_empty(),
    )))
}

fn main() -> ExitCode {
    run(Cli::parse()).unwrap_or_else(|error| {
        eprintln!("silent-break: {error}");
        ExitCode::from(2)
    })
}
