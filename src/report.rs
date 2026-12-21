//! The rows of `learn report`: the figures of `caiu`, with the lesson count of each row.
//!
//! cail reads no run record, verdict or outcome of its own. What a piece cost,
//! whether it landed and which verdicts count is [`caiu::report`]'s word, the
//! same everywhere in the family; cail learns from it.

use std::path::Path;

use anyhow::Result;
use caiu::report::{Summary, SummaryRow, summarize_sources};
use serde::Serialize;

/// One row of `learn report`: caiu's row for one `(kind, tier, offer)`, and
/// how many lessons the journal holds for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub figures: SummaryRow,
    pub lessons: usize,
}

/// caiu's summary of the journals. Outcomes kept in a file of their own are
/// read after the events file, as one journal with it.
pub fn summarize(
    runs: &Path,
    results: &Path,
    events: &Path,
    outcomes: Option<&Path>,
) -> Result<Summary> {
    let mut sources = vec![events];
    sources.extend(outcomes);
    summarize_sources(runs, results, &sources)
}

/// What no row shows, one line each: broken lines, records of the old form and
/// records no row could take.
pub fn left_out(summary: &Summary) -> Vec<String> {
    let mut said: Vec<String> = summary
        .broken_lines
        .iter()
        .map(|b| {
            format!(
                "{} line {}: {}, not counted",
                b.path.display(),
                b.line,
                b.reason
            )
        })
        .collect();
    let by_order_id = summary.rows.iter().map(|r| r.pieces_by_order_id).sum();
    for (count, what) in [
        (summary.old_form_runs, "run lines of the old form"),
        (
            summary.old_form_events,
            "event lines of the old form (an old outcome proves no landing)",
        ),
        (
            by_order_id,
            "pieces counted by order id, their runs carry no slice id",
        ),
        (
            summary.runs_without_piece,
            "review or check runs in no piece",
        ),
        (
            summary.unbound_verdicts_without_row,
            "unbound verdicts in no row",
        ),
        (
            summary.never_landed_without_row,
            "attempts that did not land, in no row",
        ),
        (
            summary.conflicting_landings,
            "requests with landings of different commits",
        ),
    ] {
        if count > 0 {
            said.push(format!("{what}: {count}"));
        }
    }
    for (what, unjoined) in [
        ("verdicts", &summary.unjoined_verdicts),
        ("outcomes", &summary.unjoined_outcomes),
    ] {
        for (reason, count) in unjoined {
            said.push(format!("{what} not counted, {reason}: {count}"));
        }
    }
    said
}
