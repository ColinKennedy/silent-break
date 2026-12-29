mod analysis;
mod revisions;

use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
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
    /// Compare a commit with tracked files on disk, including staged and unstaged edits.
    Worktree {
        #[arg(long, default_value = "HEAD")]
        base: String,
    },
    /// Compare committed Python files in the current repository.
    Git {
        #[arg(long)]
        base: String,
        #[arg(long, default_value = "HEAD")]
        head: String,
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
    let mut report = analysis::Report::default();
    match cli.input {
        Input::Files { before, after } => {
            report.compare(Source::read(before)?, Source::read(after)?)?;
        }
        Input::Worktree { base } => {
            revisions::compare(&base, None, |old, new| report.compare(old, new))?;
        }
        Input::Git { base, head } => {
            revisions::compare(&base, Some(&head), |old, new| report.compare(old, new))?;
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
