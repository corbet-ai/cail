//! The answer of `cail learn suggest --json`, as `schemas/learn-suggest.schema.json` says it.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const BASE: &str = "1111111111111111111111111111111111111111";
const TIP: &str = "2222222222222222222222222222222222222222";

fn read(path: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn is_an_answer(value: &Value) -> bool {
    jsonschema::validator_for(&read("schemas/learn-suggest.schema.json"))
        .unwrap()
        .is_valid(value)
}

/// One landed piece per entry, all of offer `acc/m/a`, each with the cost it reported.
fn suggest(costs: &[Option<f64>], extra: &[&str]) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let (mut runs, mut events) = (String::new(), String::new());
    for (piece, cost) in costs.iter().enumerate() {
        let ids = json!({"order_id": format!("o-{piece}"), "slice_id": format!("s-{piece}"),
            "request_id": format!("r-{piece}")});
        let line = |more: Value| {
            let mut line = ids.clone();
            line.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            format!("{line}\n")
        };
        runs += &line(
            json!({"kind": "act", "tier": "fast", "offer": "acc/m/a", "model": "m",
            "attempt": 1, "pass": true, "seconds": 1.0, "cost": cost, "winner": true}),
        );
        events += &line(
            json!({"verdict": "LAND", "by": "r", "ts": 1, "base": BASE, "tip": TIP,
            "maker": "maker", "session_id": "session"}),
        );
        events += &line(json!({"version": 1, "event": "outcome", "landed_commit": TIP, "ts": 2}));
    }
    std::fs::write(dir.path().join("runs.jsonl"), runs).unwrap();
    std::fs::write(dir.path().join("events.jsonl"), events).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cail"))
        .current_dir(dir.path())
        .args(["learn", "suggest", "--json", "--kind", "act"])
        .args(["--runs", "runs.jsonl", "--events", "events.jsonl"])
        .args(extra)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let answer = serde_json::from_slice(&output.stdout).unwrap();
    assert!(is_an_answer(&answer), "{answer}");
    answer
}

#[test]
fn an_offer_comes_with_the_landed_pieces_it_rests_on() {
    assert_eq!(
        suggest(&[Some(1.0), Some(2.0)], &["--min-landed", "2"]),
        json!({"version": 1, "answer": "offer", "kind": "act", "tier": "fast", "min_landed": 2,
            "offer": "acc/m/a", "landed_pieces": 2, "cost_per_landed": 1.5,
            "first_pass_rate": 100.0})
    );
}

#[test]
fn not_enough_known_is_an_answer_of_its_own() {
    assert_eq!(
        suggest(&[], &[]),
        json!({"version": 1, "answer": "not_enough_known", "kind": "act", "min_landed": 1})
    );
    assert_eq!(
        suggest(&[Some(1.0)], &["--tier", "slow"]),
        json!({"version": 1, "answer": "not_enough_known", "kind": "act", "tier": "slow",
            "min_landed": 1})
    );
}

#[test]
fn a_landed_piece_of_unknown_cost_does_not_count_towards_enough() {
    let answer = suggest(&[Some(1.0), None], &["--min-landed", "2"]);
    assert_eq!(answer["answer"], "not_enough_known", "{answer}");
    let answer = suggest(&[Some(1.0), None], &[]);
    assert_eq!(answer["landed_pieces"], 1, "{answer}");
}

#[test]
fn the_examples_are_what_they_are_named() {
    for valid in ["valid", "not-enough-known.valid"] {
        assert!(is_an_answer(&read(&format!(
            "examples/learn-suggest.{valid}.json"
        ))));
    }
    assert!(!is_an_answer(&read("examples/learn-suggest.invalid.json")));
}
