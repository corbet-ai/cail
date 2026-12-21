use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cail"))
        .args(args)
        .output()
        .expect("run cail");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn run_owned(args: &[String]) -> (bool, String, String) {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&refs)
}

fn fixture(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let runs = dir.join("runs.jsonl");
    let events = dir.join("events.jsonl");
    let results = dir.join("no-results.jsonl");
    // Two landed offers in kind `act`: `acc/m1/a1` costs 2.0, `acc/m2/a2`
    // costs 1.0 (one order each).
    std::fs::write(
        &runs,
        concat!(
            "{\"kind\":\"act\",\"tier\":\"fast\",\"account\":\"acc\",\"offer\":\"acc/m1/a1\",\"order_id\":\"o-1\",\"slice_id\":\"s-1\",\"request_id\":\"req-o-1\",\"model\":\"m1\",\"attempt\":1,\"pass\":true,\"seconds\":3.0,\"cost\":2.0,\"winner\":true}\n",
            "{\"kind\":\"act\",\"tier\":\"fast\",\"account\":\"acc\",\"offer\":\"acc/m2/a2\",\"order_id\":\"o-2\",\"slice_id\":\"s-2\",\"request_id\":\"req-o-2\",\"model\":\"m2\",\"attempt\":1,\"pass\":true,\"seconds\":4.0,\"cost\":1.0,\"winner\":true}\n",
        ),
    )
    .unwrap();
    std::fs::write(
        &events,
        concat!(
            "{\"order_id\":\"o-1\",\"slice_id\":\"s-1\",\"verdict\":\"LAND\",\"by\":\"r1\",\"ts\":10,\"base\":\"1111111111111111111111111111111111111111\",\"tip\":\"2222222222222222222222222222222222222222\",\"maker\":\"m\",\"session_id\":\"s\",\"request_id\":\"req-o-1\"}\n",
            "{\"version\":1,\"event\":\"outcome\",\"order_id\":\"o-1\",\"slice_id\":\"s-1\",\"request_id\":\"req-o-1\",\"landed_commit\":\"3333333333333333333333333333333333333333\",\"ts\":10}\n",
            "{\"order_id\":\"o-2\",\"slice_id\":\"s-2\",\"verdict\":\"LAND\",\"by\":\"r1\",\"ts\":20,\"base\":\"1111111111111111111111111111111111111111\",\"tip\":\"2222222222222222222222222222222222222222\",\"maker\":\"m\",\"session_id\":\"s\",\"request_id\":\"req-o-2\"}\n",
            "{\"version\":1,\"event\":\"outcome\",\"order_id\":\"o-2\",\"slice_id\":\"s-2\",\"request_id\":\"req-o-2\",\"landed_commit\":\"3333333333333333333333333333333333333333\",\"ts\":20}\n",
        ),
    )
    .unwrap();
    (runs, results, events)
}

fn escalate_args(
    runs: &Path,
    results: &Path,
    events: &Path,
    lessons: &Path,
    failed: &str,
) -> Vec<String> {
    [
        "learn",
        "escalate",
        "--kind",
        "act",
        "--failed-offer",
        failed,
        "--runs",
        &path_str(runs),
        "--results",
        &path_str(results),
        "--events",
        &path_str(events),
        "--lessons",
        &path_str(lessons),
    ]
    .map(str::to_string)
    .to_vec()
}

/// The file at `path` below the package root, as JSON.
fn read(path: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn is_an_answer(value: &Value) -> bool {
    jsonschema::validator_for(&read("schemas/learn-escalate.schema.json"))
        .unwrap()
        .is_valid(value)
}

/// What `args --json` answers, checked against the schema.
fn answered(args: &[String]) -> Value {
    let mut args = args.to_vec();
    args.push("--json".to_string());
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate json: {err}");
    let answer = serde_json::from_str(&out).expect("json");
    assert!(is_an_answer(&answer), "{out}");
    answer
}

#[test]
fn escalate_json_names_cheaper_offer() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let args = escalate_args(&runs, &results, &events, &lessons, "acc/m1/a1");
    assert_eq!(
        answered(&args),
        json!({"version": 1, "answer": "offer", "kind": "act", "tier": "fast", "min_landed": 1,
            "from": "acc/m1/a1", "offer": "acc/m2/a2", "landed_pieces": 1,
            "cost_per_landed": 1.0, "cost_incomplete": false, "cost_unknown_pieces": 0,
            "first_pass_rate": 100.0, "from_cost_unknown": false,
            "from_cost_unknown_pieces": 0})
    );
}

#[test]
fn escalate_examples_are_what_they_are_named() {
    for valid in ["valid", "none-cheaper.valid", "from-unknown.valid"] {
        assert!(is_an_answer(&read(&format!(
            "examples/learn-escalate.{valid}.json"
        ))));
    }
    assert!(!is_an_answer(&read("examples/learn-escalate.invalid.json")));
}

#[test]
fn escalate_human_line_shape() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let args = escalate_args(&runs, &results, &events, &lessons, "acc/m1/a1");
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate: {err}");
    assert_eq!(
        out.trim(),
        "escalate kind=act tier=fast from=acc/m1/a1 to=acc/m2/a2 \
         cost_per_landed=1.0000 landed=1 first_pass_rate=100.0%"
    );
}

#[test]
fn escalate_nothing_cheaper_says_so_and_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let args = escalate_args(&runs, &results, &events, &lessons, "acc/m2/a2");
    assert_eq!(
        answered(&args),
        json!({"version": 1, "answer": "none_cheaper", "kind": "act", "min_landed": 1,
            "from": "acc/m2/a2", "from_cost_unknown": false, "from_cost_unknown_pieces": 0})
    );

    let args = escalate_args(&runs, &results, &events, &lessons, "acc/m2/a2");
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate human: {err}");
    assert_eq!(
        out.trim(),
        "no cheaper proven offer for kind act from acc/m2/a2"
    );
}

#[test]
fn escalate_without_journals_knows_too_little_also_beside_a_broken_lesson() {
    let dir = tempfile::tempdir().unwrap();
    let lessons = dir.path().join("lessons.jsonl");
    let args = escalate_args(
        &dir.path().join("runs.jsonl"),
        &dir.path().join("results.jsonl"),
        &dir.path().join("events.jsonl"),
        &lessons,
        "acc/m1/a1",
    );
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "missing journals: {err}");
    assert_eq!(
        out.trim(),
        "no cheaper proven offer for kind act from acc/m1/a1 from_cost=unknown, left_out=0"
    );
    assert_eq!(
        answered(&args),
        json!({"version": 1, "answer": "not_enough_known", "kind": "act", "min_landed": 1,
            "from": "acc/m1/a1", "from_cost_unknown": true, "from_cost_unknown_pieces": 0})
    );

    std::fs::write(&lessons, "{bad json\n").unwrap();
    let (ok, again, err) = run_owned(&args);
    assert!(ok, "a broken lesson line must not fail escalate: {err}");
    assert_eq!(again, out);
    assert!(err.contains("line 1 is damaged"), "{err}");
}
