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
            "{\"kind\":\"act\",\"tier\":\"fast\",\"account\":\"acc\",\"offer\":\"acc/m1/a1\",\"order_id\":\"o-1\",\"model\":\"m1\",\"attempt\":1,\"pass\":true,\"seconds\":3.0,\"cost\":2.0,\"winner\":true}\n",
            "{\"kind\":\"act\",\"tier\":\"fast\",\"account\":\"acc\",\"offer\":\"acc/m2/a2\",\"order_id\":\"o-2\",\"model\":\"m2\",\"attempt\":1,\"pass\":true,\"seconds\":4.0,\"cost\":1.0,\"winner\":true}\n",
        ),
    )
    .unwrap();
    std::fs::write(
        &events,
        concat!(
            "{\"order_id\":\"o-1\",\"verdict\":\"LAND\",\"by\":\"r1\",\"ts\":10,\"base\":\"1111111111111111111111111111111111111111\",\"tip\":\"2222222222222222222222222222222222222222\",\"maker\":\"m\",\"session_id\":\"s\",\"request_id\":\"req-o-1\"}\n",
            "{\"order_id\":\"o-2\",\"verdict\":\"LAND\",\"by\":\"r1\",\"ts\":20,\"base\":\"1111111111111111111111111111111111111111\",\"tip\":\"2222222222222222222222222222222222222222\",\"maker\":\"m\",\"session_id\":\"s\",\"request_id\":\"req-o-2\"}\n",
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

#[test]
fn escalate_json_names_cheaper_offer() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let mut args = escalate_args(&runs, &results, &events, &lessons, "acc/m1/a1");
    args.push("--json".to_string());
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate: {err}");
    let value: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(value["kind"], "act", "{out}");
    assert_eq!(value["tier"], "fast", "{out}");
    assert_eq!(value["from"], "acc/m1/a1", "{out}");
    assert_eq!(value["offer"], "acc/m2/a2", "{out}");
    assert_eq!(value["cost_per_landed_order"], 1.0, "{out}");
    assert_eq!(value["landed_orders"], 1, "{out}");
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
         cost_per_landed_order=1.0000 landed=1 first_pass_rate=100.0%"
    );
}

#[test]
fn escalate_nothing_cheaper_is_null_and_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let mut args = escalate_args(&runs, &results, &events, &lessons, "acc/m2/a2");
    args.push("--json".to_string());
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate json: {err}");
    assert_eq!(out.trim(), "null");

    let args = escalate_args(&runs, &results, &events, &lessons, "acc/m2/a2");
    let (ok, out, err) = run_owned(&args);
    assert!(ok, "escalate human: {err}");
    assert_eq!(
        out.trim(),
        "no cheaper proven offer for kind act from acc/m2/a2"
    );
}

#[test]
fn escalate_missing_journals_is_null_and_malformed_lessons_fails() {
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
        "no cheaper proven offer for kind act from acc/m1/a1"
    );
    let mut json_args = args.clone();
    json_args.push("--json".to_string());
    let (ok, out, err) = run_owned(&json_args);
    assert!(ok, "missing journals json: {err}");
    assert_eq!(out.trim(), "null");

    std::fs::write(&lessons, "{bad json\n").unwrap();
    let (ok, _out, err) = run_owned(&args);
    assert!(!ok, "malformed lessons must fail escalate");
    assert!(err.contains("malformed JSON line"), "{err}");
}
