use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::report::Row;
use caiu::report::Summary;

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
    /// Suggest the cheapest proven offer for a kind (and optional tier)
    ///
    /// An offer is proven once it has a cost per landed piece computed over at
    /// least --min-landed landed pieces. The cheapest such offer is named, one
    /// with a complete figure before any with an incomplete one; ties go to
    /// fewer attempts, then to the lexicographically smallest offer. --json
    /// prints a versioned answer, `offer` or `not_enough_known`; the human
    /// output prints `no proven offer yet for kind <kind>`. Both exit 0.
    Suggest(SuggestArgs),
    /// Name a cheaper proven offer to retry a failed offer on
    ///
    /// The failed offer's own best-known cost per landed piece is the bar
    /// (under the same --kind/--tier filter); only a candidate strictly cheaper
    /// than that bar qualifies, and the failed offer itself is never returned.
    /// When the failed offer has no row, or its cost is unknown, any proven
    /// candidate qualifies. Ties go to fewer attempts, then to the
    /// lexicographically smallest offer, as in `suggest`. --json prints a
    /// versioned answer, `offer`, `not_enough_known` or `none_cheaper`; with
    /// nothing qualifying the human output prints
    /// `no cheaper proven offer for kind <kind> from <offer>`. Both exit 0.
    Escalate(EscalateArgs),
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
    /// Path to the events journal with verdicts and outcomes
    #[arg(long, default_value = "u/events.jsonl")]
    pub events: PathBuf,
    /// Path to outcomes kept in a file of their own, read with the events journal
    #[arg(long)]
    pub outcomes: Option<PathBuf>,
    /// Path to the lesson journal (counted per row)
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
    /// Path to the events journal with verdicts and outcomes
    #[arg(long, default_value = "u/events.jsonl")]
    pub events: PathBuf,
    /// Path to outcomes kept in a file of their own, read with the events journal
    #[arg(long)]
    pub outcomes: Option<PathBuf>,
    /// Path to the lesson journal (its broken lines are named)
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
pub struct EscalateArgs {
    /// Path to the runs journal
    #[arg(long, default_value = "u/runs.jsonl")]
    pub runs: PathBuf,
    /// Path to the results journal
    #[arg(long, default_value = "b/results.jsonl")]
    pub results: PathBuf,
    /// Path to the events journal with verdicts and outcomes
    #[arg(long, default_value = "u/events.jsonl")]
    pub events: PathBuf,
    /// Path to outcomes kept in a file of their own, read with the events journal
    #[arg(long)]
    pub outcomes: Option<PathBuf>,
    /// Path to the lesson journal (its broken lines are named)
    #[arg(long, default_value = "lessons.jsonl")]
    pub lessons: PathBuf,
    /// Kind the failed offer belongs to
    #[arg(long)]
    pub kind: String,
    /// Tier to stay within
    #[arg(long)]
    pub tier: Option<String>,
    /// Offer that failed and should be retried elsewhere
    #[arg(long)]
    pub failed_offer: String,
    /// Minimum landed count before an offer is proven
    #[arg(long, default_value_t = 1)]
    pub min_landed: u64,
    /// Emit JSON output
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, clap::Args)]
pub struct AddArgs {
    /// Path to the lesson journal
    #[arg(long, default_value = "lessons.jsonl")]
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
    #[arg(long, default_value = "lessons.jsonl")]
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
    #[arg(long, default_value = "lessons.jsonl")]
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
        LearnCommand::Suggest(suggest_args) => run_suggest(suggest_args),
        LearnCommand::Escalate(escalate_args) => run_escalate(escalate_args),
        LearnCommand::Add(add_args) => run_add(add_args),
        LearnCommand::List(list_args) => run_list(list_args),
        LearnCommand::Verify(verify_args) => run_verify(verify_args),
    }
}

fn now_unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn run_add(args: AddArgs) -> ExitCode {
    let lesson = crate::lessons::Lesson {
        kind: args.kind,
        tier: args.tier.unwrap_or_default(),
        offer: args.offer,
        lesson: args.lesson,
        by: args.by,
        order_id: args.order_id.unwrap_or_default(),
        ts: now_unix_seconds(),
    };
    if let Err(err) = crate::lessons::append(&args.lessons, &lesson) {
        eprintln!("{err:#}");
        return ExitCode::from(1);
    }
    println!(
        "lesson recorded for kind={} offer={}",
        lesson.kind, lesson.offer
    );
    ExitCode::SUCCESS
}

fn run_list(args: ListArgs) -> ExitCode {
    let lessons = match readable_lessons(&args.lessons) {
        Ok(lessons) => lessons,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    let filtered: Vec<&crate::lessons::Lesson> = lessons
        .iter()
        .filter(|l| args.kind.as_deref().is_none_or(|k| l.kind == k))
        .filter(|l| args.offer.as_deref().is_none_or(|o| l.offer == o))
        .collect();
    if args.json {
        match serde_json::to_string_pretty(&filtered) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("{err:#}");
                return ExitCode::from(1);
            }
        }
    } else {
        for lesson in filtered {
            println!(
                "{} {} {} {} {} {}",
                lesson.ts, lesson.kind, lesson.tier, lesson.offer, lesson.by, lesson.lesson
            );
        }
    }
    ExitCode::SUCCESS
}

fn run_verify(args: VerifyArgs) -> ExitCode {
    let journal = match crate::lessons::read(&args.lessons) {
        Ok(journal) => journal,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    if journal.broken.is_empty() {
        println!("lessons ok: {}", journal.lessons.len());
        return ExitCode::SUCCESS;
    }
    for broken in &journal.broken {
        eprintln!(
            "{}:{}: {}",
            args.lessons.display(),
            broken.line,
            broken.reason
        );
    }
    ExitCode::from(1)
}

/// The lessons that can be read. Each line that cannot is named on standard
/// error, followed by their number.
fn readable_lessons(path: &std::path::Path) -> Result<Vec<crate::lessons::Lesson>, anyhow::Error> {
    let journal = crate::lessons::read(path)?;
    for broken in &journal.broken {
        eprintln!(
            "warning: {}: line {} is not read: {}",
            path.display(),
            broken.line,
            broken.reason
        );
    }
    if !journal.broken.is_empty() {
        eprintln!(
            "warning: {}: {} lesson line(s) not read",
            path.display(),
            journal.broken.len()
        );
    }
    Ok(journal.lessons)
}

/// caiu's figures for the journals, with standard error told what no row shows.
fn figures(
    runs: &std::path::Path,
    results: &std::path::Path,
    events: &std::path::Path,
    outcomes: Option<&std::path::Path>,
) -> Result<Summary, anyhow::Error> {
    // Without its outcomes every landing reads as unconfirmed: a named file
    // that is not there must not pass for one without any.
    if let Some(named) = outcomes.filter(|path| !path.exists()) {
        eprintln!("warning: {} is not there: read as empty", named.display());
    }
    let summary = crate::report::summarize(runs, results, events, outcomes)?;
    for line in crate::report::left_out(&summary) {
        eprintln!("note: {line}");
    }
    Ok(summary)
}

fn with_lessons(
    rows: Vec<caiu::report::SummaryRow>,
    lessons_path: &std::path::Path,
) -> Result<Vec<Row>, anyhow::Error> {
    let lessons = readable_lessons(lessons_path)?;
    let counts = crate::lessons::counts(&lessons);
    Ok(rows
        .into_iter()
        .map(|figures| {
            let key = (
                figures.kind.clone(),
                figures.tier.clone(),
                figures.offer.clone(),
            );
            let lessons = counts.get(&key).copied().unwrap_or(0);
            Row { figures, lessons }
        })
        .collect())
}

fn run_report(args: ReportArgs) -> ExitCode {
    let rows = figures(
        &args.runs,
        &args.results,
        &args.events,
        args.outcomes.as_deref(),
    )
    .and_then(|summary| with_lessons(summary.rows, &args.lessons));
    let rows = match rows {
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
        println!(
            "kind tier offer attempts passed first_pass_rate median_s \
             cost_per_passed_gate landed started open passed_unconfirmed \
             cost_per_landed rounds lessons never_landed unbound_verdicts"
        );
        for row in &rows {
            println!("{}", table_line(row));
        }
    }
    ExitCode::SUCCESS
}

/// One row of the printed report. A figure that leaves pieces out says so.
fn table_line(row: &Row) -> String {
    let r = &row.figures;
    let or_dash = |value: Option<f64>, places: usize| {
        value.map_or_else(|| "-".to_string(), |v| format!("{v:.places$}"))
    };
    let mut landed_cost = or_dash(r.cost_per_landed_when_started_here, 4);
    if r.cost_per_landed_when_started_here_incomplete {
        let left_out = r.closed_pieces_cost_unknown_started_here;
        landed_cost.push_str(&format!("(incomplete,left_out={left_out})"));
    }
    format!(
        "{} {} {} {} {} {} {:.1} {} {} {} {} {} {} {:.2} {} {} {}",
        r.kind,
        r.tier,
        r.offer,
        r.attempts,
        r.total_passed,
        or_dash(r.first_pass_rate, 1),
        r.median_seconds,
        or_dash(r.cost_per_passed_gate, 4),
        r.landed_orders,
        r.pieces_started_here,
        r.open_pieces_started_here,
        r.passed_unconfirmed_when_started_here,
        landed_cost,
        r.review_rounds_per_order,
        row.lessons,
        r.never_landed,
        r.unbound_verdicts
    )
}

fn run_suggest(args: SuggestArgs) -> ExitCode {
    // The lessons do not affect the choice: a broken line is only named.
    if let Err(err) = readable_lessons(&args.lessons) {
        eprintln!("{err:#}");
        return ExitCode::from(1);
    }
    let rows = match figures(
        &args.runs,
        &args.results,
        &args.events,
        args.outcomes.as_deref(),
    ) {
        Ok(summary) => summary.rows,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    let min_landed = usize::try_from(args.min_landed).unwrap_or(usize::MAX);
    let suggestion =
        match crate::suggest::suggest(&rows, &args.kind, args.tier.as_deref(), min_landed) {
            Ok(suggestion) => suggestion,
            Err(err) => {
                eprintln!("{err:#}");
                return ExitCode::from(1);
            }
        };
    if args.json {
        let value = crate::suggest::answer(
            &args.kind,
            args.tier.as_deref(),
            min_landed,
            suggestion.as_ref(),
        );
        match serde_json::to_string_pretty(&value) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("{err:#}");
                return ExitCode::from(1);
            }
        }
    } else {
        match suggestion {
            Some(s) => {
                let rate = s
                    .first_pass_rate
                    .map_or_else(|| "-".to_string(), |v| format!("{v:.1}%"));
                println!(
                    "suggest kind={} tier={} offer={} cost_per_landed={:.4} landed={} first_pass_rate={}{}",
                    s.kind,
                    s.tier,
                    s.offer,
                    s.cost_per_landed,
                    s.landed_pieces,
                    rate,
                    incomplete_mark(s.cost_unknown_pieces)
                );
            }
            None => println!("no proven offer yet for kind {}", args.kind),
        }
    }
    ExitCode::SUCCESS
}

/// Said at the end of a printed line whose figure leaves pieces out.
fn incomplete_mark(cost_unknown_pieces: usize) -> String {
    if cost_unknown_pieces > 0 {
        format!(" incomplete, unknown_cost={cost_unknown_pieces}")
    } else {
        String::new()
    }
}

fn run_escalate(args: EscalateArgs) -> ExitCode {
    // The lessons do not affect the choice: a broken line is only named.
    if let Err(err) = readable_lessons(&args.lessons) {
        eprintln!("{err:#}");
        return ExitCode::from(1);
    }
    let rows = match figures(
        &args.runs,
        &args.results,
        &args.events,
        args.outcomes.as_deref(),
    ) {
        Ok(summary) => summary.rows,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    let min_landed = usize::try_from(args.min_landed).unwrap_or(usize::MAX);
    let escalation = match crate::suggest::escalate(
        &rows,
        &args.kind,
        args.tier.as_deref(),
        &args.failed_offer,
        min_landed,
    ) {
        Ok(escalation) => escalation,
        Err(err) => {
            eprintln!("{err:#}");
            return ExitCode::from(1);
        }
    };
    if args.json {
        let value = crate::suggest::escalation_answer(
            &rows,
            &args.kind,
            args.tier.as_deref(),
            min_landed,
            &args.failed_offer,
            escalation.as_ref(),
        );
        match serde_json::to_string_pretty(&value) {
            Ok(text) => println!("{text}"),
            Err(err) => {
                eprintln!("{err:#}");
                return ExitCode::from(1);
            }
        }
    } else {
        match escalation {
            Some(e) => {
                let rate = e
                    .first_pass_rate
                    .map_or_else(|| "-".to_string(), |v| format!("{v:.1}%"));
                println!(
                    "escalate kind={} tier={} from={} to={} cost_per_landed={:.4} landed={} first_pass_rate={}{}",
                    e.kind,
                    e.tier,
                    e.from,
                    e.offer,
                    e.cost_per_landed,
                    e.landed_pieces,
                    rate,
                    incomplete_mark(e.cost_unknown_pieces)
                );
            }
            None => println!(
                "no cheaper proven offer for kind {} from {}",
                args.kind, args.failed_offer
            ),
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
