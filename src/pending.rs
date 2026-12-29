//! Remembers requests whose outcome is not known, so they are not billed twice.
//!
//! A record is written before the first provider is contacted and removed once the
//! outcome is certain. If the process is killed in between, the record stays. Records
//! hold no prompt, only a fingerprint.

use crate::util::{Fail, Kind, Res, file_error, new_id, now_unix};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub started_unix: u64,
    pub operation: String,
    /// `in_flight` or `uncertain`
    pub status: String,
    #[serde(default)]
    pub provider: Option<String>,
}

pub struct Pending {
    path: PathBuf,
    pub record: Record,
    /// Earlier uncertain records that the user chose to repeat.
    repeated: Vec<PathBuf>,
}

fn dir(state: &Path) -> PathBuf {
    state.join("pending")
}

impl Pending {
    pub fn begin(state: &Path, fingerprint: &str, operation: &str, allow: bool) -> Res<Pending> {
        let dir = dir(state);
        let mut path = dir.join(format!("{fingerprint}.json"));
        let earlier: Vec<(PathBuf, Option<Record>)> = list(state)
            .into_iter()
            .filter(|(p, _)| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(fingerprint))
            })
            .collect();
        if let Some((first, _)) = earlier.first() {
            if !allow {
                return Err(blocked(first));
            }
            // The earlier request stays on record until this one delivers an image.
            path = dir.join(format!("{fingerprint}-{}.json", new_id()));
        }
        let fail = |e: std::io::Error| file_error(format!("cannot write {}: {e}", path.display()));
        std::fs::create_dir_all(&dir).map_err(fail)?;
        let pending = Pending {
            record: Record {
                id: new_id(),
                started_unix: now_unix(),
                operation: operation.into(),
                status: "in_flight".into(),
                provider: None,
            },
            path: path.clone(),
            repeated: earlier
                .into_iter()
                .filter(|(_, r)| r.as_ref().is_none_or(|r| r.status != "in_flight"))
                .map(|(p, _)| p)
                .collect(),
        };
        match std::fs::File::create_new(&path) {
            Ok(mut file) => file.write_all(&pending.bytes()).map_err(fail)?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(blocked(&path)),
            Err(e) => return Err(fail(e)),
        }
        Ok(pending)
    }

    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&self.record).unwrap_or_default()
    }

    fn write(&self) -> Res<()> {
        crate::config::write_atomic(&self.path, &self.bytes())
    }

    pub fn uncertain(&mut self, provider: &str) {
        self.record.status = "uncertain".into();
        self.record.provider = Some(provider.into());
        // The in-flight record already blocks repeats, so a failed update is harmless.
        let _ = self.write();
    }

    /// This request is settled. Earlier ones keep their records.
    pub fn finish(self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// An image arrived, which also settles the earlier attempts the user repeated.
    pub fn delivered(self) {
        for path in &self.repeated {
            let _ = std::fs::remove_file(path);
        }
        self.finish();
    }
}

fn blocked(path: &Path) -> Fail {
    let record = read(path);
    let (id, age, status) = match &record {
        Some(r) => (
            r.id.as_str(),
            format!("{}s ago", now_unix().saturating_sub(r.started_unix)),
            r.status.as_str(),
        ),
        None => ("unknown", "at an unknown time".into(), "uncertain"),
    };
    let mut fail = Fail::new(
        Kind::Duplicate,
        format!(
            "an identical request was started {age} and its outcome is not known ({status}). It \
             may still be running or may already have been billed. Check for the result first; \
             repeat with --allow-duplicate only if the user accepts a possible second charge."
        ),
    );
    fail.extra = json!({ "pending_id": id });
    fail
}

fn read(path: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn list(state: &Path) -> Vec<(PathBuf, Option<Record>)> {
    let Ok(entries) = std::fs::read_dir(dir(state)) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let record = read(&p);
            (p, record)
        })
        .collect();
    found.sort_by_key(|(_, r)| r.as_ref().map(|r| r.started_unix));
    found
}

/// Removes one record by id, or all of them. Returns how many were removed.
pub fn clear(state: &Path, id: Option<&str>) -> Res<usize> {
    let mut removed = 0;
    for (path, record) in list(state) {
        if id.is_none_or(|id| record.as_ref().is_some_and(|r| r.id == id)) {
            std::fs::remove_file(&path)
                .map_err(|e| file_error(format!("cannot remove {}: {e}", path.display())))?;
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_until_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let first = Pending::begin(dir.path(), "abc", "generate", false).unwrap();
        let err = Pending::begin(dir.path(), "abc", "generate", false)
            .err()
            .unwrap();
        assert_eq!(err.kind, Kind::Duplicate);
        assert!(Pending::begin(dir.path(), "other", "generate", false).is_ok());
        // A repeat that fails for certain must not unblock the unresolved first request.
        let repeat = Pending::begin(dir.path(), "abc", "generate", true).unwrap();
        repeat.finish();
        assert!(Pending::begin(dir.path(), "abc", "generate", false).is_err());
        // Another run still in flight keeps its record even if this one delivers.
        let repeat = Pending::begin(dir.path(), "abc", "generate", true).unwrap();
        repeat.delivered();
        assert!(Pending::begin(dir.path(), "abc", "generate", false).is_err());
        first.finish();
        let mut again = Pending::begin(dir.path(), "abc", "generate", false).unwrap();
        again.uncertain("gpt");
        assert!(Pending::begin(dir.path(), "abc", "generate", false).is_err());
        let repeat = Pending::begin(dir.path(), "abc", "generate", true).unwrap();
        repeat.delivered();
        let mut again = Pending::begin(dir.path(), "abc", "generate", false).unwrap();
        again.uncertain("gpt");
        assert_eq!(clear(dir.path(), Some("nope")).unwrap(), 0);
        assert_eq!(clear(dir.path(), None).unwrap(), 2);
    }
}
