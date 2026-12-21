//! Per-kind, tier, and offer attempt rows over the run and eval journals,
//! joined with the reviewer verdicts and attempt outcomes of the events journal
//! (read through `caie`).
//!
//! Reads are read-only: missing files yield no entries, and a malformed
//! line of the run or eval journal errors with its path and line number. A
//! broken line of the events journal is named on standard error and left out,
//! and lines of the old form are said there. In-flight intent lines
//! collapse with their completed twin, `start_failed` lines are excluded
//! from every count, and a `null` cost is unknown (never summed as 0.0).
//! Each order is attributed to its winning attempt's offer, and a `null`
//! attempt cost makes the order's total cost incomplete.
//!
//! Learning believes a verdict only when it is bound to a commit and an attempt
//! (`caie` says what that takes); unbound ones are counted apart. An order
//! landed when its latest bound verdict (max `ts`, ties by file order) is `LAND`
//! and the factory does not report that attempt as never landed. However often
//! the factory reports an attempt, it counts once (`caie::counting_outcomes`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use caie::Event;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct Entry {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    bucket: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    offer: Option<String>,
    #[serde(default)]
    order_id: Option<String>,
    model: String,
    #[serde(default)]
    cost: Option<f64>,
    /// `None` on eval rows; those count as attempt 1.
    #[serde(default)]
    attempt: Option<u8>,
    pass: bool,
    seconds: f64,
    /// True on the attempt `cai` selected for the order; it attributes the
    /// order (and its verdicts) to this offer.
    #[serde(default)]
    winner: bool,
    #[serde(default)]
    inflight: bool,
    #[serde(default)]
    error: Option<serde_json::Value>,
}

/// Aggregated statistics for one `(kind, tier, offer)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SummaryRow {
    pub kind: String,
    pub tier: String,
    pub offer: String,
    pub account: String,
    pub model: String,
    pub attempts: usize,
    pub total_passed: usize,
    pub first_attempts: usize,
    pub first_passes: usize,
    /// Percent passing on attempt 1 only; `None` when no first attempt exists.
    pub first_pass_rate: Option<f64>,
    pub median_seconds: f64,
    /// Sum of reported costs; `None` when no counted attempt reported a cost.
    pub total_cost: Option<f64>,
    pub cost_known_attempts: usize,
    /// Mean reported cost per gate-passing attempt; `None` when no pass reported a cost.
    pub cost_per_passed_gate: Option<f64>,
    /// Orders attributed to this offer whose latest verdict is `LAND`.
    pub landed_orders: usize,
    /// Mean total order cost over landed orders with complete cost; `None`
    /// when no landed order has a complete cost.
    pub cost_per_landed_order: Option<f64>,
    /// Landed orders with a fully reported cost: the ones that figure is computed over.
    pub costed_landed_orders: usize,
    /// Bound verdicts (`LAND` and `FIX`) per order, averaged over this
    /// offer's orders; `0.0` when it has no orders.
    pub review_rounds_per_order: f64,
    /// Attempts on this offer's orders that the factory reports as never landed.
    pub never_landed: usize,
    /// Verdicts on this offer's orders that name no commit; they count nowhere else.
    pub unbound_verdicts: usize,
    /// Lessons in the lesson journal for this `(kind, tier, offer)`;
    /// `0` until the CLI joins the journal onto the rows.
    pub lessons: usize,
}

fn read_jsonl(path: &Path, out: &mut Vec<Entry>) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: Entry = serde_json::from_str(trimmed)
            .with_context(|| format!("{}:{}: malformed JSON line", path.display(), idx + 1))?;
        out.push(entry);
    }
    Ok(())
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.total_cmp(b));
    let n = values.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

fn is_start_failed(e: &Entry) -> bool {
    e.error
        .as_ref()
        .and_then(|v| v.get("kind"))
        .and_then(|v| v.as_str())
        == Some("start_failed")
}

fn entry_offer_key(e: &Entry) -> String {
    e.offer
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}/{}",
                e.account
                    .clone()
                    .or_else(|| e.source.clone())
                    .unwrap_or_else(|| "unknown".into()),
                e.model
            )
        })
}

/// The row an entry belongs to: `kind` (else `bucket`, else `unknown`),
/// `tier` (else empty), and the offer key.
fn entry_row_key(e: &Entry) -> (String, String, String) {
    let kind = e
        .kind
        .clone()
        .or(e.bucket.clone())
        .unwrap_or_else(|| "unknown".into());
    let tier = e.tier.clone().unwrap_or_default();
    (kind, tier, entry_offer_key(e))
}

/// Aggregate `runs` and `results` by `(kind, tier, offer)`, joining the
/// verdicts and outcomes in `events` (which may be missing).
///
/// In-flight intent lines collapse with the completed line of the same
/// `(order_id, attempt, offer)`; a lone in-flight line counts once.
/// `start_failed` lines never shadow a completed line and are excluded
/// from every count. First-pass rate is scoped to `attempt == 1` only
/// (eval rows without `attempt` count as attempt 1).
///
/// Order join: an order is attributed to its winning attempt's offer,
/// else the first-seen non-`start_failed` offer. Its total cost sums the
/// completed attempts' reported costs and is incomplete when any of them
/// reported none (`null` is never summed as `0.0`). The latest bound verdict
/// (max `ts`, ties by file order) decides landed, so a later `FIX`
/// overrides an earlier `LAND`; a `LAND` whose attempt never landed does not
/// land the order. A never-landed attempt counts once against the order it names.
/// Landed counts, landed cost, review rounds, never-landed
/// attempts and unbound verdicts attach to the attributed offer.
pub fn summarize_with_events(
    runs: &Path,
    results: &Path,
    events: &Path,
) -> Result<Vec<SummaryRow>> {
    let journal = caie::load_events(events)?;
    say_left_out(events, &journal);
    summarize_journal(runs, results, journal)
}

/// Name on standard error what of the events journal at `path` is not of today's form.
fn say_left_out(path: &Path, journal: &[Event]) {
    let mut old = 0;
    for event in journal {
        match event {
            Event::Broken(broken) => eprintln!(
                "warning: {} line {}: {}, not counted",
                path.display(),
                broken.line,
                broken.reason
            ),
            Event::OldVerdict(_) | Event::OldOutcome(_) => old += 1,
            Event::Verdict(_) | Event::Outcome(_) => {}
        }
    }
    if old > 0 {
        eprintln!("note: {}: lines of the old form: {old}", path.display());
    }
}

fn summarize_journal(runs: &Path, results: &Path, events: Vec<Event>) -> Result<Vec<SummaryRow>> {
    let mut raw_entries = Vec::new();
    read_jsonl(runs, &mut raw_entries)?;
    read_jsonl(results, &mut raw_entries)?;
    let mut verdicts = Vec::new();
    for event in &events {
        if let Event::Verdict(verdict) | Event::OldVerdict(verdict) = event {
            verdicts.push(verdict);
        }
    }
    // One per request, and none where a landing was recorded.
    let never_landed: Vec<_> = caie::counting_outcomes(&events)
        .into_values()
        .filter(|outcome| outcome.landed_commit.is_none())
        .collect();

    let has_completed: HashSet<(String, u8, String)> = raw_entries
        .iter()
        .filter(|e| !e.inflight && !is_start_failed(e))
        .filter_map(|e| {
            e.order_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|id| (id.to_owned(), e.attempt.unwrap_or(1), entry_offer_key(e)))
        })
        .collect();
    let entries: Vec<Entry> = raw_entries
        .into_iter()
        .filter(|e| {
            !(e.inflight
                && e.order_id.as_deref().is_some_and(|id| {
                    has_completed.contains(&(
                        id.to_owned(),
                        e.attempt.unwrap_or(1),
                        entry_offer_key(e),
                    ))
                }))
        })
        .collect();

    /// Per-order join state: attributed `(kind, tier, offer)`, summed known
    /// cost, whether any completed attempt reported no cost, bound verdict
    /// rounds, what the latest bound verdict says, never-landed attempts and
    /// unbound verdicts. The row key matters as much as the offer: one offer
    /// can run in several kinds or tiers.
    #[derive(Default)]
    struct OrderAgg {
        row: (String, String, String),
        cost: Option<f64>,
        cost_incomplete: bool,
        rounds: usize,
        latest_ts: u64,
        landed: bool,
        never_landed: usize,
        unbound: usize,
    }
    let mut orders: BTreeMap<String, OrderAgg> = BTreeMap::new();
    for e in &entries {
        let Some(order_id) = e.order_id.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let agg = orders.entry(order_id.to_owned()).or_default();
        // The winning attempt's row attributes the order; otherwise the
        // first-seen non-start_failed row stands.
        if e.winner || (agg.row.2.is_empty() && !is_start_failed(e)) {
            agg.row = entry_row_key(e);
        }
        if !is_start_failed(e) && !e.inflight {
            match e.cost {
                Some(c) => agg.cost = Some(agg.cost.unwrap_or(0.0) + c),
                None => agg.cost_incomplete = true,
            }
        }
    }
    // Only a bound verdict judges. The latest one (max ts; ties broken by file
    // order) decides landed: a later FIX overrides an earlier LAND.
    let failed: HashSet<&str> = never_landed
        .iter()
        .map(|outcome| outcome.request_id.as_str())
        .collect();
    for v in &verdicts {
        // A review outside a job belongs to no order.
        let Some(order_id) = &v.order_id else {
            continue;
        };
        let agg = orders.entry(order_id.clone()).or_default();
        if !v.is_bound() {
            agg.unbound += 1;
            continue;
        }
        agg.rounds += 1;
        if v.ts >= agg.latest_ts {
            agg.latest_ts = v.ts;
            agg.landed =
                v.verdict == "LAND" && !v.request_id.as_deref().is_some_and(|r| failed.contains(r));
        }
    }
    // An outcome names its order, so it counts even where no verdict line was written.
    for outcome in &never_landed {
        orders
            .entry(outcome.order_id.clone())
            .or_default()
            .never_landed += 1;
    }

    // Attach order-level verdict aggregates to the attributed (kind, tier,
    // offer) row: (landed orders, summed complete cost, cost-known landed
    // orders), (verdict rounds, orders) for review rounds per order, and
    // (never-landed attempts, unbound verdicts).
    type RowKey = (String, String, String);
    let mut landed_by_row: BTreeMap<RowKey, (usize, f64, usize)> = BTreeMap::new();
    let mut rounds_by_row: BTreeMap<RowKey, (usize, usize)> = BTreeMap::new();
    let mut apart_by_row: BTreeMap<RowKey, (usize, usize)> = BTreeMap::new();
    for agg in orders.values() {
        if agg.row.2.is_empty() {
            continue;
        }
        let r = rounds_by_row.entry(agg.row.clone()).or_default();
        r.0 += agg.rounds;
        r.1 += 1;
        let apart = apart_by_row.entry(agg.row.clone()).or_default();
        apart.0 += agg.never_landed;
        apart.1 += agg.unbound;
        if agg.landed {
            let l = landed_by_row.entry(agg.row.clone()).or_default();
            l.0 += 1;
            if !agg.cost_incomplete
                && let Some(c) = agg.cost
            {
                l.1 += c;
                l.2 += 1;
            }
        }
    }

    #[derive(Default)]
    struct Acc {
        attempts: usize,
        total_passed: usize,
        first_attempts: usize,
        first_passes: usize,
        secs: Vec<f64>,
        cost_sum: f64,
        cost_known: usize,
        passed_cost_sum: f64,
        passed_cost_known: usize,
        account: String,
        model: String,
    }

    let mut groups: BTreeMap<(String, String, String), Acc> = BTreeMap::new();
    for e in entries {
        if is_start_failed(&e) {
            continue;
        }
        let (kind, tier, offer) = entry_row_key(&e);
        let account = e
            .account
            .clone()
            .or_else(|| e.source.clone())
            .unwrap_or_else(|| "unknown".into());
        let slot = groups.entry((kind, tier, offer)).or_default();
        slot.account = account;
        slot.model = e.model.clone();
        slot.attempts += 1;
        if e.pass {
            slot.total_passed += 1;
            if let Some(c) = e.cost {
                slot.passed_cost_sum += c;
                slot.passed_cost_known += 1;
            }
        }
        if let Some(c) = e.cost {
            slot.cost_sum += c;
            slot.cost_known += 1;
        }
        if e.attempt.unwrap_or(1) == 1 {
            slot.first_attempts += 1;
            if e.pass {
                slot.first_passes += 1;
            }
        }
        slot.secs.push(e.seconds);
    }

    Ok(groups
        .into_iter()
        .map(|((kind, tier, offer), acc)| {
            let key = (kind.clone(), tier.clone(), offer.clone());
            let landed = landed_by_row.get(&key).copied().unwrap_or_default();
            let rounds = rounds_by_row.get(&key).copied().unwrap_or_default();
            let apart = apart_by_row.get(&key).copied().unwrap_or_default();
            SummaryRow {
                kind,
                tier,
                offer,
                account: acc.account,
                model: acc.model,
                attempts: acc.attempts,
                total_passed: acc.total_passed,
                first_attempts: acc.first_attempts,
                first_passes: acc.first_passes,
                first_pass_rate: (acc.first_attempts > 0)
                    .then(|| (acc.first_passes as f64 / acc.first_attempts as f64) * 100.0),
                median_seconds: median(acc.secs),
                total_cost: (acc.cost_known > 0).then_some(acc.cost_sum),
                cost_known_attempts: acc.cost_known,
                cost_per_passed_gate: (acc.passed_cost_known > 0)
                    .then(|| acc.passed_cost_sum / acc.passed_cost_known as f64),
                landed_orders: landed.0,
                costed_landed_orders: landed.2,
                cost_per_landed_order: (landed.2 > 0).then(|| landed.1 / landed.2 as f64),
                review_rounds_per_order: if rounds.1 > 0 {
                    rounds.0 as f64 / rounds.1 as f64
                } else {
                    0.0
                },
                never_landed: apart.0,
                unbound_verdicts: apart.1,
                lessons: 0,
            }
        })
        .collect())
}

/// Summary without verdict events: every row has zero landed orders and no
/// landed cost, as when the events journal is missing.
pub fn summarize(runs: &Path, results: &Path) -> Result<Vec<SummaryRow>> {
    summarize_journal(runs, results, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_lines(path: &Path, lines: &[&str]) {
        let mut text = String::new();
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        std::fs::write(path, text).expect("write fixture");
    }

    #[test]
    fn inflight_collapses_with_completed_twin_and_lone_inflight_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":2,"pass":true,"seconds":7.0,"cost":1.5}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":2,"inflight":true,"pass":false,"seconds":0.0,"cost":null}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-2","model":"m1","attempt":1,"inflight":true,"pass":false,"seconds":4.0,"cost":null}"#,
            ],
        );
        let rows = summarize(&runs, &missing).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].attempts, 2, "{rows:?}");
        assert_eq!(rows[0].total_passed, 1, "{rows:?}");
    }

    #[test]
    fn start_failed_lines_are_excluded_from_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":1,"pass":false,"seconds":0.0,"cost":null,"error":{"kind":"start_failed"}}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":1,"pass":true,"seconds":3.0,"cost":1.0}"#,
            ],
        );
        let rows = summarize(&runs, &missing).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].attempts, 1, "{rows:?}");
        assert_eq!(rows[0].total_passed, 1, "{rows:?}");
    }

    #[test]
    fn eval_lines_without_attempt_count_as_attempt_one() {
        let dir = tempfile::tempdir().unwrap();
        let results = dir.path().join("results.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &results,
            &[
                r#"{"bucket":"rote","source":"s1","model":"a","pass":true,"seconds":11.0,"cost":4.0}"#,
            ],
        );
        let rows = summarize(&missing, &results).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].kind, "rote", "{rows:?}");
        assert_eq!(rows[0].offer, "s1/a", "{rows:?}");
        assert_eq!(rows[0].attempts, 1, "{rows:?}");
        assert_eq!(rows[0].first_attempts, 1, "{rows:?}");
        assert_eq!(rows[0].first_passes, 1, "{rows:?}");
        assert_eq!(rows[0].first_pass_rate, Some(100.0), "{rows:?}");
    }

    #[test]
    fn median_and_cost_per_passed_gate_use_known_costs_only() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":1,"pass":false,"seconds":5.0,"cost":0.5}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-1","model":"m1","attempt":2,"pass":true,"seconds":7.0,"cost":1.5}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-2","model":"m1","attempt":1,"pass":true,"seconds":9.0,"cost":null}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m2/a2","order_id":"o-3","model":"m2","attempt":1,"pass":true,"seconds":3.0,"cost":null}"#,
            ],
        );
        let rows = summarize(&runs, &missing).unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        let a = rows.iter().find(|r| r.offer == "acc/m1/a1").unwrap();
        assert_eq!(a.attempts, 3, "{a:?}");
        assert_eq!(a.median_seconds, 7.0, "{a:?}");
        assert_eq!(a.total_cost, Some(2.0), "{a:?}");
        assert_eq!(a.cost_known_attempts, 2, "{a:?}");
        // Null-cost pass does not count as 0.0: mean is 1.5 / 1, not 1.5 / 2.
        assert_eq!(a.cost_per_passed_gate, Some(1.5), "{a:?}");
        let b = rows.iter().find(|r| r.offer == "acc/m2/a2").unwrap();
        assert_eq!(b.total_cost, None, "{b:?}");
        assert_eq!(b.cost_per_passed_gate, None, "{b:?}");
    }

    #[test]
    fn missing_files_yield_empty_report() {
        let dir = tempfile::tempdir().unwrap();
        let rows = summarize(
            &dir.path().join("no-runs.jsonl"),
            &dir.path().join("no-results.jsonl"),
        )
        .unwrap();
        assert!(rows.is_empty(), "{rows:?}");
    }

    #[test]
    fn latest_verdict_wins_and_equal_ts_breaks_by_file_order() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let events = dir.path().join("events.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-fix-after-land","model":"m1","attempt":1,"pass":true,"seconds":1.0,"cost":1.0}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-land-after-fix","model":"m1","attempt":1,"pass":true,"seconds":1.0,"cost":1.0}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-tie","model":"m1","attempt":1,"pass":true,"seconds":1.0,"cost":1.0}"#,
            ],
        );
        write_lines(
            &events,
            &[
                r#"{"order_id":"o-fix-after-land","verdict":"LAND","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-fix-after-land"}"#,
                r#"{"order_id":"o-fix-after-land","verdict":"FIX","by":"r","ts":20,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-fix-after-land"}"#,
                r#"{"order_id":"o-land-after-fix","verdict":"FIX","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-land-after-fix"}"#,
                r#"{"order_id":"o-land-after-fix","verdict":"LAND","by":"r","ts":20,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-land-after-fix"}"#,
                // Equal ts: the later line in the file wins, here FIX over LAND.
                r#"{"order_id":"o-tie","verdict":"LAND","by":"r","ts":30,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-tie"}"#,
                r#"{"order_id":"o-tie","verdict":"FIX","by":"r","ts":30,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-tie"}"#,
            ],
        );
        let rows = summarize_with_events(&runs, &missing, &events).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!(row.landed_orders, 1, "{row:?}");
        // Six verdicts over three orders: two rounds per order on average.
        assert_eq!(row.review_rounds_per_order, 2.0, "{row:?}");
    }

    #[test]
    fn null_cost_landed_order_is_excluded_from_cost_per_landed_order() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let events = dir.path().join("events.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                // One known cost and one null cost: incomplete, so not counted.
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-mix","model":"m1","attempt":1,"pass":false,"seconds":1.0,"cost":0.5}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-mix","model":"m1","attempt":2,"pass":true,"seconds":2.0,"cost":null}"#,
            ],
        );
        write_lines(
            &events,
            &[
                r#"{"order_id":"o-mix","verdict":"LAND","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-mix"}"#,
            ],
        );
        let rows = summarize_with_events(&runs, &missing, &events).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].landed_orders, 1, "{rows:?}");
        assert_eq!(rows[0].cost_per_landed_order, None, "{rows:?}");
    }

    #[test]
    fn verdicts_attribute_to_winning_offer_not_first_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let events = dir.path().join("events.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/loser","order_id":"o-1","model":"m1","attempt":1,"pass":false,"seconds":1.0,"cost":0.5,"winner":false}"#,
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m2/winner","order_id":"o-1","model":"m2","attempt":2,"pass":true,"seconds":2.0,"cost":1.5,"winner":true}"#,
            ],
        );
        write_lines(
            &events,
            &[
                r#"{"order_id":"o-1","verdict":"FIX","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-1"}"#,
                r#"{"order_id":"o-1","verdict":"LAND","by":"r","ts":20,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-1"}"#,
            ],
        );
        let rows = summarize_with_events(&runs, &missing, &events).unwrap();
        let winner = rows.iter().find(|r| r.offer == "acc/m2/winner").unwrap();
        let loser = rows.iter().find(|r| r.offer == "acc/m1/loser").unwrap();
        assert_eq!(winner.landed_orders, 1, "{winner:?}");
        // Order cost sums both attempts (0.5 + 1.5), attributed to the winner.
        assert_eq!(winner.cost_per_landed_order, Some(2.0), "{winner:?}");
        assert_eq!(winner.review_rounds_per_order, 2.0, "{winner:?}");
        assert_eq!(loser.landed_orders, 0, "{loser:?}");
        assert_eq!(loser.review_rounds_per_order, 0.0, "{loser:?}");
    }

    #[test]
    fn same_offer_in_two_kinds_and_tiers_keeps_landed_and_rounds_separate() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        let events = dir.path().join("events.jsonl");
        let missing = dir.path().join("missing.jsonl");
        write_lines(
            &runs,
            &[
                // One offer, two kinds: act lands, rote does not.
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-act","model":"m1","attempt":1,"pass":true,"seconds":1.0,"cost":2.0,"winner":true}"#,
                r#"{"kind":"rote","tier":"fast","account":"acc","offer":"acc/m1/a1","order_id":"o-rote","model":"m1","attempt":1,"pass":false,"seconds":1.0,"cost":4.0,"winner":true}"#,
                // One offer, two tiers of act: fast lands, slow does not.
                r#"{"kind":"act","tier":"fast","account":"acc","offer":"acc/m2/a2","order_id":"o-fast","model":"m2","attempt":1,"pass":true,"seconds":1.0,"cost":1.0,"winner":true}"#,
                r#"{"kind":"act","tier":"slow","account":"acc","offer":"acc/m2/a2","order_id":"o-slow","model":"m2","attempt":1,"pass":true,"seconds":1.0,"cost":8.0,"winner":true}"#,
            ],
        );
        write_lines(
            &events,
            &[
                r#"{"order_id":"o-act","verdict":"LAND","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-act"}"#,
                r#"{"order_id":"o-rote","verdict":"FIX","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-rote"}"#,
                r#"{"order_id":"o-fast","verdict":"LAND","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-fast"}"#,
                r#"{"order_id":"o-slow","verdict":"FIX","by":"r","ts":10,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-slow"}"#,
                // The slow tier gets a second review round only.
                r#"{"order_id":"o-slow","verdict":"FIX","by":"r","ts":20,"base":"1111111111111111111111111111111111111111","tip":"2222222222222222222222222222222222222222","maker":"m","session_id":"s","request_id":"req-o-slow"}"#,
            ],
        );
        let rows = summarize_with_events(&runs, &missing, &events).unwrap();
        let row = |kind: &str, tier: &str, offer: &str| {
            rows.iter()
                .find(|r| r.kind == kind && r.tier == tier && r.offer == offer)
                .unwrap_or_else(|| panic!("no {kind}/{tier}/{offer} in {rows:?}"))
                .clone()
        };
        let act = row("act", "fast", "acc/m1/a1");
        assert_eq!(act.landed_orders, 1, "{act:?}");
        assert_eq!(act.cost_per_landed_order, Some(2.0), "{act:?}");
        assert_eq!(act.review_rounds_per_order, 1.0, "{act:?}");
        let rote = row("rote", "fast", "acc/m1/a1");
        assert_eq!(rote.landed_orders, 0, "{rote:?}");
        assert_eq!(rote.cost_per_landed_order, None, "{rote:?}");
        assert_eq!(rote.review_rounds_per_order, 1.0, "{rote:?}");
        let fast = row("act", "fast", "acc/m2/a2");
        assert_eq!(fast.landed_orders, 1, "{fast:?}");
        assert_eq!(fast.review_rounds_per_order, 1.0, "{fast:?}");
        let slow = row("act", "slow", "acc/m2/a2");
        assert_eq!(slow.landed_orders, 0, "{slow:?}");
        assert_eq!(slow.cost_per_landed_order, None, "{slow:?}");
        assert_eq!(slow.review_rounds_per_order, 2.0, "{slow:?}");
    }

    #[test]
    fn a_malformed_events_line_does_not_fail_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let events = dir.path().join("events.jsonl");
        std::fs::write(
            &events,
            "{\"order_id\":\"o-1\",\"verdict\":\"LAND\",\"ts\":1}\n{oops}\n",
        )
        .unwrap();
        let rows = summarize_with_events(
            &dir.path().join("missing.jsonl"),
            &dir.path().join("missing.jsonl"),
            &events,
        )
        .unwrap();
        assert!(rows.is_empty(), "{rows:?}");
    }

    #[test]
    fn malformed_line_reports_path_and_line() {
        let dir = tempfile::tempdir().unwrap();
        let runs = dir.path().join("runs.jsonl");
        std::fs::write(&runs, "{not json}\n").unwrap();
        let err = summarize(&runs, &dir.path().join("missing.jsonl")).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("runs.jsonl:1"), "{text}");
        assert!(text.contains("malformed JSON line"), "{text}");
    }
}
