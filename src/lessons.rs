//! Append-only lesson journal: one JSON line per lesson.
//!
//! The file is written and read by `cfrgl::journal`, the writer our journals
//! share: writers and readers take turns through `<journal>.lock`, an append is
//! on the disk when it returns, a line that cannot be read is named and never
//! stops the others, and an unfinished last line is moved to `<journal>.torn`
//! by the next append. The journal stays a readable JSON-lines file any tool
//! can inspect.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use cfrgl::journal::{Contents, Journal};
use serde::{Deserialize, Serialize};

/// Maximum lesson text length in characters.
pub const MAX_LESSON_CHARS: usize = 2000;

/// One lesson in the journal: `{"kind": "...", "tier": "...",
/// "offer": "account/model/access", "lesson": "...", "by": "...",
/// "order_id": "...", "ts": 0}`, with `tier` and `order_id` omitted when
/// empty. A line with an unknown field is refused on read, so a typoed writer
/// is noticed instead of silently dropping data.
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
    if segments.iter().any(|s| s.trim().is_empty()) {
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

/// Append one validated lesson line to `path`, creating parent directories.
/// The new lesson never joins an unfinished last line.
pub fn append(path: &Path, lesson: &Lesson) -> Result<()> {
    validate(lesson)?;
    Journal::state(path).append(serde_json::to_vec(lesson)?)?;
    Ok(())
}

/// Read the journal at `path`; a missing file is an empty one. A line that is
/// no lesson (half written, malformed, with an unknown field or a refused
/// value) is left out, named on standard error, and does not stop the read.
pub fn read(path: &Path) -> Result<Contents<Lesson>> {
    Ok(Journal::state(path).read(parse)?)
}

/// How many lines a read left out: damaged ones and an unfinished last one.
pub fn left_out(contents: &Contents<Lesson>) -> usize {
    contents.damaged.len() + usize::from(contents.unfinished > 0)
}

fn parse(line: &[u8]) -> Result<Lesson> {
    let lesson: Lesson = serde_json::from_slice(line).context("malformed JSON line")?;
    validate(&lesson).context("invalid lesson")?;
    Ok(lesson)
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
        let loaded = read(&path).unwrap().records;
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
        let loaded = read(&dir.path().join("no-lessons.jsonl")).unwrap().records;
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
    fn every_bad_line_is_named_and_the_good_ones_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lessons.jsonl");
        let good =
            "{\"kind\":\"act\",\"offer\":\"acc/m1\",\"lesson\":\"ok\",\"by\":\"r\",\"ts\":1}";
        std::fs::write(
            &path,
            format!(
                "{good}\n{}\n\n{{bad json\n{}\n{good}\n",
                good.replace("\"ts\":1", "\"ts\":2,\"bogus\":1"),
                good.replace("\"act\"", "\"\""),
            ),
        )
        .unwrap();
        let journal = read(&path).unwrap();
        assert_eq!(journal.records.len(), 2);
        assert_eq!(left_out(&journal), 3);
        let lines: Vec<usize> = journal.damaged.iter().map(|b| b.line).collect();
        assert_eq!(lines, [2, 4, 5]);
        assert!(journal.damaged[0].reason.contains("bogus"));
        assert!(journal.damaged[1].reason.contains("malformed JSON line"));
        assert!(journal.damaged[2].reason.contains("kind"));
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

    #[test]
    fn validation_rejects_whitespace_only_offer_segments() {
        for bad_offer in [" / ", "acc/ ", " /m1", "a/ /c"] {
            let err = Lesson::new("act", "", bad_offer, "text", "r", "", 1)
                .expect_err(&format!("{bad_offer:?} should be rejected"));
            assert!(
                format!("{err:#}").contains("offer"),
                "{bad_offer:?}: {err:#}"
            );
        }
    }
}
