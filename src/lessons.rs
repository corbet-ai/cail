//! Append-only lesson journal: one JSON line per lesson.
//!
//! An append holds an exclusive lock on `<journal>.lock`, beside the file the
//! journal path resolves to, and is synced to disk (`sync_all`) before the
//! lock is released, so writers never interleave a line. The journal stays a
//! readable JSON-lines file any tool can inspect.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Maximum lesson text length in characters.
pub const MAX_LESSON_CHARS: usize = 2000;

/// One lesson in the journal: `{"kind": "...", "tier": "...",
/// "offer": "account/model/access", "lesson": "...", "by": "...",
/// "order_id": "...", "ts": 0}`, with `tier` and `order_id` omitted when
/// empty. Unknown fields are rejected on read so a typoed writer fails
/// loudly instead of silently dropping data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lesson {
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tier: String,
    pub offer: String,
    pub lesson: String,
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub order_id: String,
    pub ts: u64,
}

impl Lesson {
    /// Build a validated lesson. `ts` is Unix seconds supplied by the caller.
    pub fn new(
        kind: &str,
        tier: &str,
        offer: &str,
        lesson: &str,
        by: &str,
        order_id: &str,
        ts: u64,
    ) -> Result<Self> {
        let lesson = Self {
            kind: kind.to_owned(),
            tier: tier.to_owned(),
            offer: offer.to_owned(),
            lesson: lesson.to_owned(),
            by: by.to_owned(),
            order_id: order_id.to_owned(),
            ts,
        };
        validate(&lesson)?;
        Ok(lesson)
    }
}

/// Validate one lesson, naming the offending field in every error.
pub fn validate(lesson: &Lesson) -> Result<()> {
    if lesson.kind.trim().is_empty() {
        anyhow::bail!("kind must not be empty");
    }
    let segments: Vec<&str> = lesson.offer.split('/').collect();
    if segments.len() != 2 && segments.len() != 3 {
        anyhow::bail!(
            "offer must have shape <account>/<model> or <account>/<model>/<access>, got {:?}",
            lesson.offer
        );
    }
    if segments.iter().any(|s| s.is_empty()) {
        anyhow::bail!(
            "offer must not contain an empty segment, got {:?}",
            lesson.offer
        );
    }
    if lesson.lesson.trim().is_empty() {
        anyhow::bail!("lesson must not be empty");
    }
    if lesson.lesson.chars().count() > MAX_LESSON_CHARS {
        anyhow::bail!("lesson must be at most {MAX_LESSON_CHARS} characters");
    }
    if lesson.by.trim().is_empty() {
        anyhow::bail!("by must not be empty");
    }
    Ok(())
}

/// Append one validated lesson line to `path` under the journal lock,
/// creating parent directories and syncing the file before returning.
pub fn append(path: &Path, lesson: &Lesson) -> Result<()> {
    validate(lesson)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create directory {}", parent.display()))?;
    }
    let mut line = serde_json::to_string(lesson)?;
    line.push('\n');
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let _lock = lock(path)?;
    file.write_all(line.as_bytes())
        .with_context(|| format!("cannot write {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("cannot sync {}", path.display()))?;
    Ok(())
}

/// Lock the journal at `path`, which exists; the lock lasts as long as the
/// returned file. A link and its target share one lock.
fn lock(path: &Path) -> Result<std::fs::File> {
    let mut name = std::fs::canonicalize(path)
        .with_context(|| format!("cannot resolve {}", path.display()))?
        .into_os_string();
    name.push(".lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&name)
        .with_context(|| format!("cannot open lock {}", Path::new(&name).display()))?;
    file.lock()
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(file)
}

/// Read all lessons from `path`; a missing file is an empty list. A
/// malformed line (including an unknown field) or a validation failure
/// errors with the path and line number.
pub fn load(path: &Path) -> Result<Vec<Lesson>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lesson: Lesson = serde_json::from_str(trimmed)
            .with_context(|| format!("{}:{}: malformed JSON line", path.display(), idx + 1))?;
        validate(&lesson)
            .with_context(|| format!("{}:{}: invalid lesson", path.display(), idx + 1))?;
        out.push(lesson);
    }
    Ok(out)
}

/// Count lessons per `(kind, tier, offer)`.
pub fn counts(lessons: &[Lesson]) -> BTreeMap<(String, String, String), usize> {
    let mut out: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for lesson in lessons {
        *out.entry((
            lesson.kind.clone(),
            lesson.tier.clone(),
            lesson.offer.clone(),
        ))
        .or_default() += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(kind: &str, offer: &str, lesson: &str, by: &str) -> Lesson {
        Lesson {
            kind: kind.into(),
            tier: String::new(),
            offer: offer.into(),
            lesson: lesson.into(),
            by: by.into(),
            order_id: String::new(),
            ts: 42,
        }
    }

    #[test]
    fn append_load_roundtrip_and_parent_creation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/lessons.jsonl");
        append(
            &path,
            &Lesson::new("act", "fast", "acc/m1", "check scope", "r1", "", 7).unwrap(),
        )
        .unwrap();
        append(
            &path,
            &Lesson::new("act", "", "acc/m2/a2", "log first", "r2", "o-9", 8).unwrap(),
        )
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        // A non-empty tier is written; empty tier and order_id are omitted.
        let mut lines = text.lines();
        assert!(
            lines.next().unwrap().contains("\"tier\":\"fast\""),
            "{text}"
        );
        let second = lines.next().unwrap();
        assert!(!second.contains("\"tier\""), "{text}");
        assert!(text.contains("\"order_id\":\"o-9\""), "{text}");
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), 2, "{loaded:?}");
        assert_eq!(loaded[0].kind, "act");
        assert_eq!(loaded[0].tier, "fast");
        assert_eq!(loaded[0].ts, 7);
        assert_eq!(loaded[1].order_id, "o-9");
        assert_eq!(loaded[1].ts, 8);
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(&dir.path().join("no-lessons.jsonl")).unwrap();
        assert!(loaded.is_empty());
        assert!(counts(&loaded).is_empty());
    }

    #[test]
    fn validation_rejects_each_bad_field_naming_it() {
        // Empty kind.
        let err = Lesson::new("  ", "", "acc/m1", "text", "r", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("kind"), "{err:#}");
        // Offer with an empty segment.
        let err = Lesson::new("act", "", "a//c", "text", "r", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("offer"), "{err:#}");
        // Offer with a single segment.
        let err = Lesson::new("act", "", "noslash", "text", "r", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("offer"), "{err:#}");
        // Offer with too many segments and with an empty first segment.
        assert!(Lesson::new("act", "", "a/b/c/d", "text", "r", "", 1).is_err());
        assert!(Lesson::new("act", "", "/m1", "text", "r", "", 1).is_err());
        assert!(Lesson::new("act", "", "acc/", "text", "r", "", 1).is_err());
        // Empty lesson.
        let err = Lesson::new("act", "", "acc/m1", "  ", "r", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("lesson"), "{err:#}");
        // Lesson over the character limit (and exactly at it passes).
        let too_long = "x".repeat(MAX_LESSON_CHARS + 1);
        let err = Lesson::new("act", "", "acc/m1", &too_long, "r", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("lesson"), "{err:#}");
        let at_limit = "x".repeat(MAX_LESSON_CHARS);
        assert!(Lesson::new("act", "", "acc/m1", &at_limit, "r", "", 1).is_ok());
        // Empty by.
        let err = Lesson::new("act", "", "acc/m1", "text", " ", "", 1).unwrap_err();
        assert!(format!("{err:#}").contains("by"), "{err:#}");
        // append validates too, and writes nothing on failure.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lessons.jsonl");
        assert!(append(&path, &lesson("", "acc/m1", "text", "r")).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn unknown_field_and_bad_lines_report_path_and_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lessons.jsonl");
        std::fs::write(
            &path,
            "{\"kind\":\"act\",\"offer\":\"acc/m1\",\"lesson\":\"ok\",\"by\":\"r\",\"ts\":1}\n\
             {\"kind\":\"act\",\"offer\":\"acc/m1\",\"lesson\":\"x\",\"by\":\"r\",\"ts\":2,\"bogus\":1}\n",
        )
        .unwrap();
        let err = load(&path).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("lessons.jsonl:2"), "{text}");
        assert!(text.contains("malformed JSON line"), "{text}");

        std::fs::write(&path, "{bad json\n").unwrap();
        let err = load(&path).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("lessons.jsonl:1"), "{text}");

        // Syntactically valid JSON that fails validation names the field too.
        std::fs::write(
            &path,
            "{\"kind\":\"\",\"offer\":\"acc/m1\",\"lesson\":\"x\",\"by\":\"r\",\"ts\":2}\n",
        )
        .unwrap();
        let err = load(&path).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("lessons.jsonl:1"), "{text}");
        assert!(text.contains("kind"), "{text}");
    }

    #[test]
    fn counts_key_by_kind_tier_offer() {
        let lessons = vec![
            lesson("act", "acc/m1", "one", "r"),
            {
                let mut l = lesson("act", "acc/m1", "two", "r");
                l.tier = "fast".into();
                l
            },
            lesson("act", "acc/m1", "three", "r"),
            lesson("rote", "src/m", "four", "r"),
        ];
        let got = counts(&lessons);
        assert_eq!(
            got[&("act".to_string(), String::new(), "acc/m1".to_string())],
            2
        );
        assert_eq!(
            got[&("act".to_string(), "fast".to_string(), "acc/m1".to_string())],
            1
        );
        assert_eq!(
            got[&("rote".to_string(), String::new(), "src/m".to_string())],
            1
        );
        assert_eq!(got.len(), 3);
    }
}
