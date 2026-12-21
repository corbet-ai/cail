//! What learning believes: verdicts bound to a commit, and the factory's word that an attempt
//! never landed.

use std::path::{Path, PathBuf};
use std::process::Command;

use caie::{OutcomeEvent, VerdictEvent, append_verdict, record_outcome};
use cail::report::{SummaryRow, summarize_with_events};
use cail::suggest::suggest;

const BASE: &str = "1111111111111111111111111111111111111111";
const TIP: &str = "2222222222222222222222222222222222222222";
const LANDED: &str = "3333333333333333333333333333333333333333";

/// One passing, winning attempt of `order` by offer `acc/<model>/a`.
fn run(order: &str, model: &str, cost: f64) -> String {
    format!(
        "{{\"kind\":\"act\",\"tier\":\"fast\",\"account\":\"acc\",\"offer\":\"acc/{model}/a\",\"order_id\":\"{order}\",\"model\":\"{model}\",\"attempt\":1,\"pass\":true,\"seconds\":1.0,\"cost\":{cost},\"winner\":true}}\n"
    )
}

fn journals(dir: &Path, runs: &[String]) -> (PathBuf, PathBuf, PathBuf) {
    let path = dir.join("runs.jsonl");
    std::fs::write(&path, runs.concat()).unwrap();
    (path, dir.join("no-results.jsonl"), dir.join("events.jsonl"))
}

/// A `LAND` as a reviewer writes it: with `reviewed` (request, tip) on all five fields of a
/// bound verdict, without it on none.
fn verdict(events: &Path, order: &str, reviewed: Option<(&str, &str)>, ts: u64) {
    let mut event = VerdictEvent::new("LAND", "reviewer", ts).unwrap();
    event.order_id = Some(order.into());
    event.slice_id = Some(format!("{order}-s1"));
    event.request_id = Some(format!("{order}-ids-only-{ts}"));
    if let Some((request, tip)) = reviewed {
        event.base = Some(BASE.into());
        event.tip = Some(tip.into());
        event.maker = Some("maker".into());
        event.session_id = Some("session".into());
        event.request_id = Some(request.into());
    }
    append_verdict(events, &event).unwrap();
}

/// The factory's report on `request` of `order`, reviewed `LAND` at `tip`.
fn outcome(events: &Path, order: &str, request: &str, tip: &str, landed: bool) {
    let end = if landed {
        format!("\"landed_commit\":\"{LANDED}\"")
    } else {
        "\"not_landed_reason\":\"the check was red\"".to_owned()
    };
    let report = format!(
        "{{\"version\":1,\"order_id\":\"{order}\",\"slice_id\":\"{order}-s1\",\"request_id\":\"{request}\",\"review\":{{\"verdict\":\"LAND\",\"base\":\"{BASE}\",\"tip\":\"{tip}\"}},{end}}}"
    );
    record_outcome(events, &OutcomeEvent::from_report(&report).unwrap(), 100).unwrap();
}

fn row<'a>(rows: &'a [SummaryRow], model: &str) -> &'a SummaryRow {
    let offer = format!("acc/{model}/a");
    rows.iter().find(|row| row.offer == offer).unwrap()
}

#[test]
fn only_bound_verdicts_count_and_unbound_ones_are_shown_apart() {
    let dir = tempfile::tempdir().unwrap();
    let runs = [run("o-1", "bound", 5.0), run("o-2", "unbound", 1.0)];
    let (runs, results, events) = journals(dir.path(), &runs);
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    verdict(&events, "o-2", None, 2);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    let bound = row(&rows, "bound");
    assert_eq!((bound.landed_orders, bound.unbound_verdicts), (1, 0));
    let unbound = row(&rows, "unbound");
    assert_eq!((unbound.landed_orders, unbound.unbound_verdicts), (0, 1));
    assert_eq!(unbound.review_rounds_per_order, 0.0);
    assert_eq!(unbound.cost_per_landed_order, None);
    // The cheaper offer has nothing but unbound praise.
    let choice = suggest(&rows, "act", None, 1).unwrap().unwrap();
    assert_eq!(choice.offer, "acc/bound/a");
}

#[test]
fn an_old_verdict_with_base_and_tip_only_teaches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    std::fs::write(
        &events,
        format!(
            "{{\"order_id\":\"o-1\",\"verdict\":\"LAND\",\"ts\":1,\"base\":\"{BASE}\",\"tip\":\"{TIP}\",\"request_id\":\"r-1\"}}\n"
        ),
    )
    .unwrap();

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].unbound_verdicts), (0, 1));
}

#[test]
fn an_attempt_that_never_landed_is_not_landed_despite_land() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    outcome(&events, "o-1", "r-1", TIP, false);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].never_landed), (0, 1));
    assert_eq!(rows[0].cost_per_landed_order, None);
    assert!(suggest(&rows, "act", None, 1).unwrap().is_none());
}

#[test]
fn a_later_attempt_that_lands_still_lands_the_order() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    let second = "4444444444444444444444444444444444444444";
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    outcome(&events, "o-1", "r-1", TIP, false);
    verdict(&events, "o-1", Some(("r-2", second)), 2);
    outcome(&events, "o-1", "r-2", second, true);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].never_landed), (1, 1));
}

#[test]
fn an_attempt_that_never_landed_counts_without_any_verdict_line() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    outcome(&events, "o-1", "r-1", TIP, false);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].never_landed), (0, 1));
}

#[test]
fn outcomes_of_other_attempts_do_not_undo_a_landing() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    outcome(&events, "o-1", "r-1", TIP, true);
    // Another attempt at the same order, and one at another order.
    outcome(&events, "o-1", "r-2", TIP, false);
    outcome(&events, "o-9", "r-9", TIP, false);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].never_landed), (1, 1));
}

#[test]
fn a_request_reported_twice_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    outcome(&events, "o-1", "r-1", TIP, false);
    // The factory gives the slice up and sends the report again.
    let closed = r#"{"version":1,"order_id":"o-1","slice_id":"o-1-s1","request_id":"r-1","not_landed_reason":"gave up","slice_closed":true}"#;
    record_outcome(&events, &OutcomeEvent::from_report(closed).unwrap(), 101).unwrap();

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!(rows[0].never_landed, 1);
}

#[test]
fn a_landing_recorded_after_a_report_that_did_not_land_counts() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    outcome(&events, "o-1", "r-1", TIP, false);
    outcome(&events, "o-1", "r-1", TIP, true);

    let rows = summarize_with_events(&runs, &results, &events).unwrap();
    assert_eq!((rows[0].landed_orders, rows[0].never_landed), (1, 0));
}

#[test]
fn a_broken_line_is_named_and_the_report_still_comes() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    let old = "{\"order_id\":\"o-0\",\"verdict\":\"FIX\",\"ts\":1}";
    std::fs::write(&events, format!("{{broken\n{old}\n")).unwrap();
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);

    let output = Command::new(env!("CARGO_BIN_EXE_cail"))
        .args(["learn", "report", "--json", "--runs"])
        .arg(&runs)
        .arg("--results")
        .arg(&results)
        .arg("--events")
        .arg(&events)
        .arg("--lessons")
        .arg(dir.path().join("lessons.jsonl"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("events.jsonl line 1:"), "{said}");
    assert!(said.contains("lines of the old form: 1"), "{said}");
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows[0]["landed_orders"], 1);
}

#[test]
fn the_report_prints_both_counts() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = journals(dir.path(), &[run("o-1", "m", 1.0)]);
    verdict(&events, "o-1", Some(("r-1", TIP)), 1);
    verdict(&events, "o-1", None, 2);
    outcome(&events, "o-1", "r-1", TIP, false);

    let output = Command::new(env!("CARGO_BIN_EXE_cail"))
        .args(["learn", "report", "--runs"])
        .arg(&runs)
        .arg("--results")
        .arg(&results)
        .arg("--events")
        .arg(&events)
        .arg("--lessons")
        .arg(dir.path().join("lessons.jsonl"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let (header, line) = text.trim_end().split_once('\n').unwrap();
    assert!(
        header.ends_with("lessons never_landed unbound_verdicts"),
        "{header}"
    );
    assert!(line.ends_with(" 0 1 1"), "{line}");
}
