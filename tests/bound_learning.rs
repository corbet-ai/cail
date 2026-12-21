//! What learning believes. The figures are caiu's: a landing needs the factory's outcome, only
//! bound verdicts count, pieces are slices, and what no row shows is said.

use std::path::Path;
use std::process::{Command, Output};

use caie::{OutcomeEvent, VerdictEvent, append_verdict, record_outcome};
use serde_json::{Value, json};
use tempfile::TempDir;

const BASE: &str = "1111111111111111111111111111111111111111";
const TIP: &str = "2222222222222222222222222222222222222222";
const LANDED: &str = "3333333333333333333333333333333333333333";

/// One passing, winning attempt at the slice by offer `acc/m/a`; its request is `<slice>-r`.
fn run(slice: &str, cost: Option<f64>) -> String {
    let line = json!({"kind": "act", "tier": "fast", "offer": "acc/m/a", "model": "m",
        "order_id": "o-1", "slice_id": slice, "request_id": format!("{slice}-r"),
        "attempt": 1, "pass": true, "seconds": 1.0, "cost": cost, "winner": true});
    format!("{line}\n")
}

fn journals(runs: &[String]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runs.jsonl"), runs.concat()).unwrap();
    dir
}

/// A `LAND` on the slice, on all five fields of a bound verdict or on none.
fn verdict(dir: &Path, slice: &str, bound: bool) {
    let mut event = VerdictEvent::new("LAND", "reviewer", 1).unwrap();
    event.order_id = Some("o-1".into());
    event.slice_id = Some(slice.into());
    event.request_id = Some(format!("{slice}-r"));
    if bound {
        event.base = Some(BASE.into());
        event.tip = Some(TIP.into());
        event.maker = Some("maker".into());
        event.session_id = Some("session".into());
    }
    append_verdict(&dir.join("events.jsonl"), &event).unwrap();
}

/// The factory's report on the slice, written to `file`; `more` adds fields.
fn outcome(dir: &Path, file: &str, slice: &str, landed: bool, more: Value) {
    let mut report = json!({"version": 1, "order_id": "o-1", "slice_id": slice,
        "request_id": format!("{slice}-r")});
    let end = if landed {
        json!({"landed_commit": LANDED})
    } else {
        json!({"not_landed_reason": "the check was red"})
    };
    let fields = report.as_object_mut().unwrap();
    fields.extend(end.as_object().unwrap().clone());
    fields.extend(more.as_object().unwrap().clone());
    let report = OutcomeEvent::from_report(&report.to_string()).unwrap();
    record_outcome(&dir.join(file), &report, 100).unwrap();
}

fn learn(dir: &Path, what: &str, extra: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_cail"))
        .current_dir(dir)
        .args([
            "learn",
            what,
            "--runs",
            "runs.jsonl",
            "--events",
            "events.jsonl",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    output
}

/// The only row of `learn report --json`.
fn row(dir: &Path) -> Value {
    let rows: Value = serde_json::from_slice(&learn(dir, "report", &["--json"]).stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    rows[0].clone()
}

fn suggest(dir: &Path, extra: &[&str]) -> Value {
    let mut args = vec!["--json", "--kind", "act"];
    args.extend(extra);
    serde_json::from_slice(&learn(dir, "suggest", &args).stdout).unwrap()
}

#[test]
fn a_land_verdict_alone_is_no_landing() {
    let dir = journals(&[run("s-1", Some(2.0))]);
    verdict(dir.path(), "s-1", true);
    let row = row(dir.path());
    assert_eq!(row["landed_orders"], 0, "{row}");
    assert_eq!(row["passed_unconfirmed_when_started_here"], 1, "{row}");
    assert_eq!(suggest(dir.path(), &[])["answer"], "not_enough_known");
}

#[test]
fn the_factorys_outcome_makes_the_landing() {
    let dir = journals(&[run("s-1", Some(2.0))]);
    verdict(dir.path(), "s-1", true);
    outcome(dir.path(), "events.jsonl", "s-1", true, json!({}));
    assert_eq!(row(dir.path())["landed_orders"], 1);
    let answer = suggest(dir.path(), &[]);
    assert_eq!(answer["offer"], "acc/m/a", "{answer}");
    assert_eq!(answer["landed_pieces"], 1, "{answer}");
    assert_eq!(answer["cost_per_landed"], 2.0, "{answer}");
}

#[test]
fn unbound_verdicts_are_shown_apart() {
    let dir = journals(&[run("s-1", Some(1.0))]);
    verdict(dir.path(), "s-1", false);
    let row = row(dir.path());
    assert_eq!(row["unbound_verdicts"], 1, "{row}");
    assert_eq!(row["review_rounds_per_order"], 0.0, "{row}");
    assert_eq!(row["passed_unconfirmed_when_started_here"], 0, "{row}");
}

#[test]
fn an_attempt_that_did_not_land_counts_once() {
    let dir = journals(&[run("s-1", Some(1.0))]);
    outcome(dir.path(), "events.jsonl", "s-1", false, json!({}));
    // The factory gives the slice up and sends the report again.
    let closed = json!({"slice_closed": true});
    outcome(dir.path(), "events.jsonl", "s-1", false, closed);
    assert_eq!(row(dir.path())["never_landed"], 1);
}

#[test]
fn outcomes_in_a_file_of_their_own_are_read() {
    let dir = journals(&[run("s-1", Some(1.0))]);
    verdict(dir.path(), "s-1", true);
    outcome(dir.path(), "outcomes.jsonl", "s-1", true, json!({}));
    assert_eq!(suggest(dir.path(), &[])["answer"], "not_enough_known");
    let answer = suggest(dir.path(), &["--outcomes", "outcomes.jsonl"]);
    assert_eq!(answer["answer"], "offer", "{answer}");

    let output = learn(dir.path(), "report", &["--outcomes", "nowhere.jsonl"]);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("nowhere.jsonl is not there"), "{said}");
}

#[test]
fn rounds_and_landings_are_counted_per_slice() {
    let dir = journals(&[run("s-1", Some(1.0)), run("s-2", Some(3.0))]);
    for slice in ["s-1", "s-2"] {
        verdict(dir.path(), slice, true);
        outcome(dir.path(), "events.jsonl", slice, true, json!({}));
    }
    let row = row(dir.path());
    assert_eq!(row["pieces_started_here"], 2, "{row}");
    assert_eq!(row["landed_orders"], 2, "{row}");
    assert_eq!(row["review_rounds_per_order"], 1.0, "{row}");
    assert_eq!(row["cost_per_landed_when_started_here"], 2.0, "{row}");
}

#[test]
fn what_no_row_shows_is_said() {
    let old_run = "{\"kind\":\"act\",\"tier\":\"fast\",\"offer\":\"acc/m/a\",\"model\":\"m\",\
                   \"order_id\":\"o-0\",\"attempt\":1,\"pass\":true,\"seconds\":1.0}\n";
    let dir = journals(&[run("s-1", Some(1.0)), old_run.to_owned()]);
    let old = "{\"order_id\":\"o-0\",\"verdict\":\"FIX\",\"ts\":1}";
    std::fs::write(
        dir.path().join("events.jsonl"),
        format!("{{broken\n{old}\n"),
    )
    .unwrap();

    let said = String::from_utf8(learn(dir.path(), "report", &[]).stderr).unwrap();
    for line in [
        "events.jsonl line 1:",
        "run lines of the old form: 1",
        "event lines of the old form (an old outcome proves no landing): 1",
        "pieces counted by order id, their runs carry no slice id: 1",
    ] {
        assert!(said.contains(line), "{line} not in {said}");
    }
}

#[test]
fn the_printed_report_marks_an_incomplete_figure_and_shows_both_counts() {
    let runs = [
        run("s-1", Some(1.0)),
        run("s-2", None),
        run("s-3", Some(1.0)),
    ];
    let dir = journals(&runs);
    for slice in ["s-1", "s-2"] {
        outcome(dir.path(), "events.jsonl", slice, true, json!({}));
    }
    verdict(dir.path(), "s-3", false);
    outcome(dir.path(), "events.jsonl", "s-3", false, json!({}));

    let text = String::from_utf8(learn(dir.path(), "report", &[]).stdout).unwrap();
    let (header, line) = text.trim_end().split_once('\n').unwrap();
    assert!(
        header.ends_with("cost_per_landed rounds lessons never_landed unbound_verdicts"),
        "{header}"
    );
    assert!(line.contains(" 1.0000(incomplete,left_out=1) "), "{line}");
    assert!(line.ends_with(" 0 1 1"), "{line}");
}
