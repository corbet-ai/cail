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

fn fixture(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let runs = dir.join("runs.jsonl");
    let events = dir.join("events.jsonl");
    let results = dir.join("no-results.jsonl");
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

fn add(
    lessons: &Path,
    kind: &str,
    tier: &str,
    offer: &str,
    lesson: &str,
    order: &str,
) -> (bool, String, String) {
    run(&[
        "learn",
        "add",
        "--lessons",
        &path_str(lessons),
        "--kind",
        kind,
        "--tier",
        tier,
        "--offer",
        offer,
        "--lesson",
        lesson,
        "--by",
        "reviewer",
        "--order-id",
        order,
    ])
}

#[test]
fn add_list_verify_and_filters() {
    let dir = tempfile::tempdir().unwrap();
    let lessons = dir.path().join("lessons.jsonl");

    // Missing file: list is empty and exits 0, verify reports zero.
    let (ok, out, _err) = run(&["learn", "list", "--lessons", &path_str(&lessons)]);
    assert!(ok && out.trim().is_empty(), "list missing: {out}");
    let (ok, out, _err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(ok && out.contains("lessons ok: 0"), "verify missing: {out}");

    let (ok, out, err) = add(
        &lessons,
        "act",
        "fast",
        "acc/m1/a1",
        "check scope first",
        "o-1",
    );
    assert!(ok, "add: {err}");
    assert!(
        out.contains("lesson recorded for kind=act offer=acc/m1/a1"),
        "{out}"
    );
    let (ok, _out, err) = add(&lessons, "act", "fast", "acc/m1/a1", "second note", "o-2");
    assert!(ok, "add: {err}");
    let (ok, _out, err) = add(
        &lessons,
        "act",
        "fast",
        "acc/m2/a2",
        "other offer note",
        "o-3",
    );
    assert!(ok, "add: {err}");
    let (ok, _out, err) = add(&lessons, "rote", "", "src/mm", "rote note", "o-4");
    assert!(ok, "add: {err}");

    let text = std::fs::read_to_string(&lessons).unwrap();
    assert_eq!(text.lines().count(), 4, "{text}");

    let (ok, out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(ok, "verify: {err}");
    assert!(out.contains("lessons ok: 4"), "{out}");

    // Filter by offer: exactly the two acc/m1/a1 lines.
    let (ok, out, err) = run(&[
        "learn",
        "list",
        "--lessons",
        &path_str(&lessons),
        "--offer",
        "acc/m1/a1",
    ]);
    assert!(ok, "list: {err}");
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.contains("check scope first"), "{out}");
    assert!(out.contains("second note"), "{out}");

    // Filter by kind.
    let (ok, out, err) = run(&[
        "learn",
        "list",
        "--lessons",
        &path_str(&lessons),
        "--kind",
        "rote",
    ]);
    assert!(ok, "list: {err}");
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.contains("rote note"), "{out}");

    // JSON list parses to two objects for the offer filter.
    let (ok, out, err) = run(&[
        "learn",
        "list",
        "--json",
        "--lessons",
        &path_str(&lessons),
        "--offer",
        "acc/m1/a1",
    ]);
    assert!(ok, "list json: {err}");
    let value: serde_json::Value = serde_json::from_str(&out).expect("json");
    let arr = value.as_array().expect("array");
    assert_eq!(arr.len(), 2, "{out}");
    assert_eq!(arr[0]["offer"], "acc/m1/a1");
    assert_eq!(arr[0]["kind"], "act");
    assert!(arr[0]["ts"].is_number(), "{out}");

    // Invalid adds exit non-zero and name the field.
    let (ok, _out, err) = add(&lessons, "act", "fast", "acc/m1/a1", "", "o-1");
    assert!(!ok, "empty lesson must fail");
    assert!(err.contains("lesson"), "{err}");
    let (ok, _out, err) = add(&lessons, "act", "fast", "noslash", "text", "o-1");
    assert!(!ok, "single-segment offer must fail");
    assert!(err.contains("offer"), "{err}");
}

#[test]
fn verify_rejects_malformed_and_unknown_field_with_path_line() {
    let dir = tempfile::tempdir().unwrap();
    let lessons = dir.path().join("lessons.jsonl");
    add(&lessons, "act", "fast", "acc/m1/a1", "ok note", "o-1");
    std::fs::write(
        &lessons,
        concat!(
            "{\"kind\":\"act\",\"tier\":\"fast\",\"offer\":\"acc/m1/a1\",\"lesson\":\"ok note\",\"by\":\"reviewer\",\"order_id\":\"o-1\",\"ts\":1}\n",
            "{\"kind\":\"act\",\"tier\":\"fast\",\"offer\":\"acc/m1/a1\",\"lesson\":\"ok note\",\"by\":\"reviewer\",\"order_id\":\"o-1\",\"ts\":1,\"bogus\":1}\n",
        ),
    )
    .unwrap();
    let (ok, _out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(!ok, "unknown field must fail verify");
    assert!(err.contains(&path_str(&lessons)), "{err}");
    assert!(err.contains("line 2 is damaged"), "{err}");

    std::fs::write(&lessons, "{bad json\n").unwrap();
    let (ok, _out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(!ok, "malformed line must fail verify");
    assert!(err.contains("line 1 is damaged"), "{err}");
    assert!(err.contains("malformed JSON line"), "{err}");
}

#[test]
fn report_counts_lessons_and_suggest_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let (runs, results, events) = fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    add(&lessons, "act", "fast", "acc/m1/a1", "first", "o-1");
    add(&lessons, "act", "fast", "acc/m1/a1", "second", "o-2");
    add(&lessons, "act", "fast", "acc/m2/a2", "third", "o-3");

    let (ok, out, err) = run(&[
        "learn",
        "report",
        "--json",
        "--runs",
        &path_str(&runs),
        "--results",
        &path_str(&results),
        "--events",
        &path_str(&events),
        "--lessons",
        &path_str(&lessons),
    ]);
    assert!(ok, "report: {err}");
    let rows: serde_json::Value = serde_json::from_str(&out).expect("report json");
    let arr = rows.as_array().expect("rows");
    assert_eq!(arr.len(), 2, "{out}");
    let by_offer: std::collections::HashMap<&str, &serde_json::Value> = arr
        .iter()
        .map(|r| (r["offer"].as_str().unwrap(), r))
        .collect();
    let a = by_offer["acc/m1/a1"];
    assert_eq!(a["lessons"], 2, "{a}");
    // Slice-03 fields are unchanged.
    assert_eq!(a["attempts"], 1, "{a}");
    assert_eq!(a["landed_orders"], 1, "{a}");
    assert_eq!(a["cost_per_landed_when_started_here"], 2.0, "{a}");
    assert_eq!(a["review_rounds_per_order"], 1.0, "{a}");
    let b = by_offer["acc/m2/a2"];
    assert_eq!(b["lessons"], 1, "{b}");
    assert_eq!(b["cost_per_landed_when_started_here"], 1.0, "{b}");

    // Human report carries the lessons column.
    let (ok, out, err) = run(&[
        "learn",
        "report",
        "--runs",
        &path_str(&runs),
        "--results",
        &path_str(&results),
        "--events",
        &path_str(&events),
        "--lessons",
        &path_str(&lessons),
    ]);
    assert!(ok, "report human: {err}");
    let mut lines = out.lines();
    let headers: Vec<&str> = lines.next().expect("header").split_whitespace().collect();
    let offer_col = headers
        .iter()
        .position(|&h| h == "offer")
        .expect("offer column");
    let lessons_col = headers
        .iter()
        .position(|&h| h == "lessons")
        .expect("lessons column");
    let human_lessons: std::collections::HashMap<&str, &str> = lines
        .map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(cols.len(), headers.len(), "{out}");
            (cols[offer_col], cols[lessons_col])
        })
        .collect();
    assert_eq!(human_lessons.len(), 2, "{out}");
    assert_eq!(human_lessons["acc/m1/a1"], "2", "{out}");
    assert_eq!(human_lessons["acc/m2/a2"], "1", "{out}");

    // Suggest picks the same winner (cheapest proven).
    let (ok, out, err) = run(&[
        "learn",
        "suggest",
        "--kind",
        "act",
        "--runs",
        &path_str(&runs),
        "--results",
        &path_str(&results),
        "--events",
        &path_str(&events),
        "--lessons",
        &path_str(&lessons),
    ]);
    assert!(ok, "suggest: {err}");
    assert!(out.contains("offer=acc/m2/a2"), "{out}");
}

#[test]
fn add_waits_for_the_journal_lock_also_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let journal = real.join("lessons.jsonl");
    std::fs::write(&journal, "").unwrap();
    let link = dir.path().join("lessons.jsonl");
    std::os::unix::fs::symlink(&journal, &link).unwrap();

    for named in [&journal, &link] {
        let held = std::fs::File::create(real.join("lessons.jsonl.lock")).unwrap();
        held.lock().unwrap();
        let before = std::fs::read_to_string(&journal).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_cail"))
            .args(["learn", "add", "--kind", "act", "--offer", "acc/m1"])
            .args(["--lesson", "short brief", "--by", "r1", "--lessons"])
            .arg(named)
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(child.try_wait().unwrap().is_none(), "did not wait");
        assert_eq!(std::fs::read_to_string(&journal).unwrap(), before);
        held.unlock().unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(
            std::fs::read_to_string(&journal).unwrap().lines().count(),
            before.lines().count() + 1
        );
    }
}

/// Run one reading command over the fixture's journals and `lessons`.
fn over_fixture(dir: &Path, lessons: &Path, command: &[&str]) -> (bool, String, String) {
    let (runs, results, events) = (
        path_str(&dir.join("runs.jsonl")),
        path_str(&dir.join("no-results.jsonl")),
        path_str(&dir.join("events.jsonl")),
    );
    let lessons = path_str(lessons);
    let mut args = vec!["learn"];
    args.extend_from_slice(command);
    args.extend(["--runs", &runs, "--results", &results, "--events", &events]);
    args.extend(["--lessons", &lessons]);
    run(&args)
}

const READING: [&[&str]; 6] = [
    &["report"],
    &["report", "--json"],
    &["suggest", "--kind", "act"],
    &["suggest", "--kind", "act", "--json"],
    &["escalate", "--kind", "act", "--failed-offer", "acc/m1/a1"],
    &[
        "escalate",
        "--kind",
        "act",
        "--failed-offer",
        "acc/m1/a1",
        "--json",
    ],
];

const GOOD: &str =
    r#"{"kind":"act","tier":"fast","offer":"acc/m1/a1","lesson":"short brief","by":"r1","ts":1}"#;

#[test]
fn a_broken_lesson_line_is_named_and_counted_and_the_answer_stays() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let lessons = dir.path().join("lessons.jsonl");
    let unknown = GOOD.replace("\"ts\":1", "\"ts\":1,\"bogus\":1");
    let refused = GOOD.replace("\"act\"", "\"\"");
    let damaged = "line 2 is damaged";
    let unfinished = "unfinished last line ignored";
    for (tail, warning) in [
        // Half written, and cut inside a character.
        (b"{\"kind\":\"ac".to_vec(), unfinished),
        (b"{\"kind\":\"act\",\"lesson\":\"\xc3".to_vec(), unfinished),
        // Finished lines that are no lesson.
        (b"{bad json\n".to_vec(), damaged),
        (format!("{unknown}\n").into_bytes(), damaged),
        (format!("{refused}\n").into_bytes(), damaged),
        (b"\xff\xfe\n".to_vec(), damaged),
    ] {
        for command in READING {
            std::fs::write(&lessons, format!("{GOOD}\n")).unwrap();
            let (ok, clean, err) = over_fixture(dir.path(), &lessons, command);
            assert!(ok && !err.contains("not read"), "{command:?}: {err}");

            let mut bytes = format!("{GOOD}\n").into_bytes();
            bytes.extend_from_slice(&tail);
            std::fs::write(&lessons, &bytes).unwrap();
            let (ok, out, err) = over_fixture(dir.path(), &lessons, command);
            assert!(ok, "{command:?} {tail:?}: {err}");
            if command.contains(&"--json") && command[0] != "report" {
                // The answer itself says that a line was not read.
                let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
                let (mut answer, clean) = (parse(&out), parse(&clean));
                let count = answer.as_object_mut().unwrap().remove("lessons_not_read");
                assert_eq!(count, Some(1.into()), "{command:?}: {out}");
                assert_eq!(answer, clean, "{command:?} {tail:?}");
            } else {
                assert_eq!(out, clean, "{command:?} {tail:?}");
            }
            assert!(err.contains(warning), "{command:?}: {err}");
            assert!(
                err.contains("1 lesson line(s) not read"),
                "{command:?}: {err}"
            );
            // Reading changes nothing.
            assert_eq!(std::fs::read(&lessons).unwrap(), bytes);
        }
        let (ok, _out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
        assert!(!ok, "verify must fail on {tail:?}");
        assert!(err.contains(warning), "{err}");
        let (ok, out, err) = run(&["learn", "list", "--lessons", &path_str(&lessons)]);
        assert!(ok, "list: {err}");
        assert_eq!(out.lines().count(), 1, "{out}");
        assert!(err.contains(warning), "{err}");
    }
}

#[test]
fn add_sets_a_torn_line_aside_and_keeps_the_new_lesson() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let journal = real.join("lessons.jsonl");
    let link = dir.path().join("lessons.jsonl");
    std::os::unix::fs::symlink(&journal, &link).unwrap();
    std::fs::write(&journal, format!("{GOOD}\n{{\"kind\":\"ac")).unwrap();

    let (ok, _out, err) = add(&link, "act", "fast", "acc/m2/a2", "log first", "o-1");
    assert!(ok, "add: {err}");
    assert!(err.contains("lessons.jsonl.torn"), "{err}");
    assert_eq!(
        std::fs::read_to_string(real.join("lessons.jsonl.torn")).unwrap(),
        "{\"kind\":\"ac\n"
    );
    let text = std::fs::read_to_string(&journal).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert_eq!(text.lines().next(), Some(GOOD));
    let (ok, out, err) = run(&["learn", "verify", "--lessons", &path_str(&journal)]);
    assert!(ok && out.contains("lessons ok: 2"), "{out}{err}");
}

#[test]
fn add_finishes_a_whole_line_that_lacks_its_newline() {
    let dir = tempfile::tempdir().unwrap();
    let lessons = dir.path().join("lessons.jsonl");
    std::fs::write(&lessons, GOOD).unwrap();

    let (ok, _out, err) = add(&lessons, "act", "fast", "acc/m2/a2", "log first", "o-1");
    assert!(ok, "add: {err}");
    let text = std::fs::read_to_string(&lessons).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(!dir.path().join("lessons.jsonl.torn").exists());
    let (ok, out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(ok && out.contains("lessons ok: 2"), "{out}{err}");
}

#[test]
fn whitespace_offer_rejected_and_control_chars_stay_single_line() {
    let dir = tempfile::tempdir().unwrap();
    let lessons = dir.path().join("lessons.jsonl");

    let (ok, _out, err) = add(&lessons, "act", "fast", " / ", "text", "o-1");
    assert!(!ok, "whitespace-only offer segments must fail");
    assert!(err.contains("offer"), "{err}");

    let (ok, _out, err) = add(
        &lessons,
        "act",
        "fast",
        "acc/m1/a1",
        "ok\n0 act fast a/b x forged",
        "o-1",
    );
    assert!(ok, "add newline lesson: {err}");
    let (ok, _out, err) = add(
        &lessons,
        "act",
        "fast",
        "acc/m2/a2",
        "line\rwith\x1besc",
        "o-2",
    );
    assert!(ok, "add control lesson: {err}");

    let (ok, out, err) = run(&["learn", "list", "--lessons", &path_str(&lessons)]);
    assert!(ok, "list: {err}");
    assert_eq!(out.lines().count(), 2, "{out:?}");
    assert!(!out.contains('\r'), "{out:?}");
    assert!(!out.contains('\x1b'), "{out:?}");

    let (ok, out, err) = run(&["learn", "list", "--json", "--lessons", &path_str(&lessons)]);
    assert!(ok, "list json: {err}");
    let arr: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(arr[0]["lesson"], "ok\n0 act fast a/b x forged");
    assert_eq!(arr[1]["lesson"], "line\rwith\x1besc");

    let (ok, out, err) = run(&["learn", "verify", "--lessons", &path_str(&lessons)]);
    assert!(ok && out.contains("lessons ok: 2"), "{out}{err}");

    let (ok, out, err) = add(&lessons, "act\nforged", "fast", "acc/m1/a1", "note", "o-3");
    assert!(ok, "add kind newline: {err}");
    assert_eq!(out.lines().count(), 1, "{out:?}");
}
