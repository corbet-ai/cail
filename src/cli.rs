use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Learning: quality-gate feedback into cost per accepted result, and a lesson journal per kind and tier.
#[derive(Debug, Parser)]
#[command(name = "cail", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Quality-gate feedback and lessons
    Learn(LearnArgs),
}

#[derive(Debug, clap::Args)]
pub struct LearnArgs {
    #[command(subcommand)]
    pub command: LearnCommand,
}

#[derive(Debug, Subcommand)]
pub enum LearnCommand {
    /// Report cost per accepted result per kind, tier, and offer
    Report(ReportArgs),
    /// Suggest a lesson from repeated gate failures
    Suggest(SuggestArgs),
    /// Add a lesson to the journal
    Add(AddArgs),
    /// List lessons from the journal
    List(ListArgs),
    /// Verify the lesson journal
    Verify(VerifyArgs),
}

#[derive(Debug, clap::Args)]
pub struct ReportArgs {
    /// Path to the runs journal
    #[arg(long, default_value = "u/runs.jsonl")]
    pub runs: PathBuf,
    /// Path to the results journal
    #[arg(long, default_value = "b/results.jsonl")]
    pub results: PathBuf,
    /// Path to the events journal (accepted, currently ignored; verdict columns are planned)
    #[arg(long, default_value = "u/events.jsonl")]
    pub events: PathBuf,
    /// Path to the lesson journal (accepted, currently ignored)
    #[arg(long, default_value = "lessons.jsonl")]
    pub lessons: PathBuf,
    /// Emit JSON output
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct SuggestArgs {
    /// Path to the runs journal
    #[arg(long, default_value = "u/runs.jsonl")]
    pub runs: PathBuf,
    /// Path to the results journal
    #[arg(long, default_value = "b/results.jsonl")]
    pub results: PathBuf,
    /// Path to the events journal
    #[arg(long, default_value = "u/events.jsonl")]
    pub events: PathBuf,
    /// Path to the lesson journal
    #[arg(long, default_value = "lessons.jsonl")]
    pub lessons: PathBuf,
    /// Kind to suggest for
    #[arg(long)]
    pub kind: String,
    /// Tier to suggest for
    #[arg(long)]
    pub tier: Option<String>,
    /// Minimum landed count before suggesting
    #[arg(long, default_value_t = 1)]
    pub min_landed: u64,
    /// Emit JSON output
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct AddArgs {
    /// Path to the lesson journal
    #[arg(long)]
    pub lessons: PathBuf,
    /// Kind the lesson applies to
    #[arg(long)]
    pub kind: String,
    /// Tier the lesson applies to
    #[arg(long)]
    pub tier: Option<String>,
    /// Offer the lesson applies to
    #[arg(long)]
    pub offer: String,
    /// Lesson text
    #[arg(long)]
    pub lesson: String,
    /// Author of the lesson
    #[arg(long)]
    pub by: String,
    /// Order id the lesson came from
    #[arg(long)]
    pub order_id: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct ListArgs {
    /// Path to the lesson journal
    #[arg(long)]
    pub lessons: PathBuf,
    /// Filter by kind
    #[arg(long)]
    pub kind: Option<String>,
    /// Filter by offer
    #[arg(long)]
    pub offer: Option<String>,
    /// Emit JSON output
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct VerifyArgs {
    /// Path to the lesson journal
    #[arg(long)]
    pub lessons: PathBuf,
}

pub fn run() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Learn(args) => run_learn(args),
    }
}

fn run_learn(args: LearnArgs) -> ExitCode {
    match args.command {
        LearnCommand::Report(report_args) => run_report(report_args),
        LearnCommand::Suggest(_)
        | LearnCommand::Add(_)
        | LearnCommand::List(_)
        | LearnCommand::Verify(_) => {
            eprintln!("not implemented yet");
            ExitCode::from(2)
        }
    }
}

fn run_report(args: ReportArgs) -> ExitCode {
    // --events and --lessons are accepted and ignored in this slice.
    let rows = match crate::report::summarize(&args.runs, &args.results) {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    if args.json {
        match serde_json::to_string_pretty(&rows) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("{err:#}");
                return ExitCode::from(1);
            }
        }
    } else {
        println!("kind tier offer attempts passed first_pass_rate median_s cost_per_passed_gate");
        for row in &rows {
            let rate = row
                .first_pass_rate
                .map_or_else(|| "-".to_string(), |v| format!("{v:.1}"));
            let cost = row
                .cost_per_passed_gate
                .map_or_else(|| "-".to_string(), |v| format!("{v:.4}"));
            println!(
                "{} {} {} {} {} {} {:.1} {}",
                row.kind,
                row.tier,
                row.offer,
                row.attempts,
                row.total_passed,
                rate,
                row.median_seconds,
                cost
            );
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::Cli;

    #[test]
    fn help_contains_learn() {
        let mut cmd = Cli::command();
        let mut buf = Vec::new();
        cmd.write_long_help(&mut buf).expect("help");
        let help = String::from_utf8(buf).expect("utf8");
        assert!(help.contains("learn"), "help missing learn: {help}");
    }

    #[test]
    fn learn_report_help_contains_runs_and_lessons() {
        let mut cmd = Cli::command();
        let learn = cmd.find_subcommand_mut("learn").expect("learn subcommand");
        let report = learn
            .find_subcommand_mut("report")
            .expect("report subcommand");
        let mut buf = Vec::new();
        report.write_long_help(&mut buf).expect("help");
        let help = String::from_utf8(buf).expect("utf8");
        assert!(help.contains("--runs"), "help missing --runs: {help}");
        assert!(help.contains("--lessons"), "help missing --lessons: {help}");
    }

    #[test]
    fn learn_bogus_is_clap_error() {
        let err = Cli::try_parse_from(["cail", "learn", "bogus"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::InvalidSubcommand);
    }
}
