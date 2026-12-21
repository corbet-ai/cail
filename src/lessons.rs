//! Append-only lesson journal: one JSON line per lesson.
//!
//! An append holds an exclusive lock on `<journal>.lock`, beside the file the
//! journal path resolves to, and is synced to disk (`sync_all`) before the
//! lock is released, so writers never interleave a line. The journal stays a
//! readable JSON-lines file any tool can inspect.
//!
//! A line that cannot be read never stops the others: [`read`] returns it with
//! its number beside the lessons. An unterminated last line is settled by the
//! next append: a torn write is moved to `<journal>.torn`, a whole value gets
//! its newline.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::IgnoredAny;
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
///
/// An unterminated last line is settled first, so the new lesson never joins
/// it: a torn write is moved to `<journal>.torn`, a whole value is completed
/// with its newline. An append that fails leaves the journal as long as it
/// was.
pub fn append(path: &Path, lesson: &Lesson) -> Result<()> {
    validate(lesson)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create directory {}", parent.display()))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    let _lock = lock(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let (whole, tail) = bytes.split_at(
        bytes
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |at| at + 1),
    );
    let mut len = bytes.len() as u64;
    let mut out = Vec::new();
    if is_torn(tail) {
        len = whole.len() as u64;
        set_aside(path, &file, len, tail)?;
    } else if !tail.is_empty() {
        out.push(b'\n');
    }
    serde_json::to_writer(&mut out, lesson)?;
    out.push(b'\n');
    let written = file.write_all(&out).and_then(|()| file.sync_all());
    if written.is_err() {
        // If this fails too, the next append finds a torn line and sets it aside.
        let _ = file.set_len(len);
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}

/// Whether an unterminated last line is a write that never finished: not a
/// whole JSON value, possibly cut inside a character.
fn is_torn(tail: &[u8]) -> bool {
    !tail.trim_ascii().is_empty() && serde_json::from_slice::<IgnoredAny>(tail).is_err()
}

/// Move the torn last line out of the journal, which is `keep` bytes long
/// without it, into `<journal>.torn`.
fn set_aside(path: &Path, journal: &File, keep: u64, torn: &[u8]) -> Result<()> {
    let aside = beside(path, ".torn")?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&aside)
        .and_then(|mut file| {
            file.write_all(torn)?;
            file.write_all(b"\n")?;
            file.sync_all()
        })
        .with_context(|| format!("cannot write {}", aside.display()))?;
    journal
        .set_len(keep)
        .and_then(|()| journal.sync_all())
        .with_context(|| format!("cannot cut {}", path.display()))?;
    eprintln!(
        "warning: {}: {} bytes of an unfinished last line moved to {}",
        path.display(),
        torn.len(),
        aside.display()
    );
    Ok(())
}

/// The file `<journal><suffix>` beside the file the journal path leads to, so
/// that a link and its target agree on it. The journal exists.
fn beside(journal: &Path, suffix: &str) -> Result<PathBuf> {
    let mut name = std::fs::canonicalize(journal)
        .with_context(|| format!("cannot resolve {}", journal.display()))?
        .into_os_string();
    name.push(suffix);
    Ok(PathBuf::from(name))
}

/// Lock the journal at `path`, which exists; the lock lasts as long as the
/// returned file.
fn lock(path: &Path) -> Result<File> {
    let name = beside(path, ".lock")?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&name)
        .with_context(|| format!("cannot open lock {}", name.display()))?;
    file.lock()
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(file)
}

/// What a read of the journal found.
#[derive(Debug, Default)]
pub struct Journal {
    /// The lines that are lessons, in file order.
    pub lessons: Vec<Lesson>,
    /// The lines that are not, in file order.
    pub broken: Vec<BrokenLine>,
}

/// One line that is no lesson.
#[derive(Debug)]
pub struct BrokenLine {
    /// Its number in the file, from 1.
    pub line: usize,
    pub reason: String,
}

/// Read the journal at `path`; a missing file is an empty one. A line that is
/// no lesson (half written, malformed, with an unknown field or a refused
/// value) is returned with its number and does not stop the read.
pub fn read(path: &Path) -> Result<Journal> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err).with_context(|| format!("cannot read {}", path.display())),
    };
    let mut journal = Journal::default();
    for (idx, line) in bytes.split(|&byte| byte == b'\n').enumerate() {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        match parse(line) {
            Ok(lesson) => journal.lessons.push(lesson),
            Err(err) => journal.broken.push(BrokenLine {
                line: idx + 1,
                reason: format!("{err:#}"),
            }),
        }
    }
    Ok(journal)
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
        let loaded = read(&path).unwrap().lessons;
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
        let loaded = read(&dir.path().join("no-lessons.jsonl")).unwrap().lessons;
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
        assert_eq!(journal.lessons.len(), 2);
        let lines: Vec<usize> = journal.broken.iter().map(|b| b.line).collect();
        assert_eq!(lines, [2, 4, 5]);
        assert!(journal.broken[0].reason.contains("bogus"));
        assert!(journal.broken[1].reason.contains("malformed JSON line"));
        assert!(journal.broken[2].reason.contains("kind"));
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
