//! Per-kind, tier, and offer attempt rows over the run and eval journals.
//!
//! Reads are read-only: missing files yield no entries, and a malformed
//! line errors with its path and line number. In-flight intent lines
//! collapse with their completed twin, `start_failed` lines are excluded
//! from every count, and a `null` cost is unknown (never summed as 0.0).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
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
    // Retained for the verdict join in the next slice; unused until then.
    #[serde(default)]
    #[allow(dead_code)]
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

/// Aggregate `runs` and `results` by `(kind, tier, offer)`.
///
/// In-flight intent lines collapse with the completed line of the same
/// `(order_id, attempt, offer)`; a lone in-flight line counts once.
/// `start_failed` lines never shadow a completed line and are excluded
/// from every count. First-pass rate is scoped to `attempt == 1` only
/// (eval rows without `attempt` count as attempt 1).
pub fn summarize(runs: &Path, results: &Path) -> Result<Vec<SummaryRow>> {
    let mut raw_entries = Vec::new();
    read_jsonl(runs, &mut raw_entries)?;
    read_jsonl(results, &mut raw_entries)?;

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
        let kind = e
            .kind
            .clone()
            .or(e.bucket.clone())
            .unwrap_or_else(|| "unknown".into());
        let tier = e.tier.clone().unwrap_or_default();
        let account = e
            .account
            .clone()
            .or_else(|| e.source.clone())
            .unwrap_or_else(|| "unknown".into());
        let offer = e
            .offer
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{account}/{}", e.model));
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
        .map(|((kind, tier, offer), acc)| SummaryRow {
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
        })
        .collect())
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
