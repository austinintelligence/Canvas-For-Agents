//! The local snapshot: one typed JSON file per profile, replaced atomically, plus a lock that makes
//! concurrent `canvas` processes share one sync instead of each calling Canvas.
use crate::err::Result;
use crate::model::{SCHEMA, Snapshot};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

pub struct Store {
    primary: Option<PathBuf>,
    fallback: PathBuf,
}

const FILE: &str = "snapshot.json";

impl Store {
    pub fn open(profile: &str) -> Self {
        Self { primary: crate::config::state_dir(profile), fallback: crate::config::fallback_state_dir(profile) }
    }

    #[cfg(test)]
    pub fn at(dir: &Path) -> Self {
        Self { primary: Some(dir.join("primary")), fallback: dir.join("fallback") }
    }

    fn candidates(&self) -> impl Iterator<Item = &Path> {
        self.primary.as_deref().into_iter().chain(std::iter::once(self.fallback.as_path()))
    }

    /// The newest snapshot for this Canvas origin, or an empty one.
    pub fn load(&self, base_url: &str) -> Snapshot {
        self.candidates().filter_map(|dir| fs::read(dir.join(FILE)).ok()).filter_map(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok()).filter(|snap| snap.schema == SCHEMA && snap.base_url == base_url).max_by_key(|snap| snap.sources.values().map(|s| s.at).max().unwrap_or(0)).unwrap_or_else(|| Snapshot { schema: SCHEMA, base_url: base_url.to_string(), ..Default::default() })
    }

    /// Save to the state folder, or to the temp fallback when the state folder is read-only
    /// (for example inside Codex's default sandbox). Returns a warning when nothing could be saved.
    pub fn save(&self, snap: &Snapshot) -> Result<Option<String>> {
        let bytes = serde_json::to_vec(snap)?;
        for dir in self.candidates() {
            if crate::config::write_owner_only(&dir.join(FILE), &bytes).is_ok() {
                return Ok(None);
            }
        }
        Ok(Some("could not save the local snapshot (read-only folders); answers will not be cached".into()))
    }

    /// Exclusive lock held during a sync. Other processes wait, then reuse the fresh snapshot.
    pub fn lock(&self) -> Option<File> {
        for dir in self.candidates() {
            if fs::create_dir_all(dir).is_err() {
                continue;
            }
            crate::config::restrict(dir, 0o700);
            if let Ok(file) = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("sync.lock"))
                && file.lock().is_ok()
            {
                return Some(file);
            }
        }
        None
    }

    pub fn dir(&self) -> PathBuf {
        self.primary.clone().unwrap_or_else(|| self.fallback.clone())
    }

    /// Writable folder for plans and the audit log (state folder, else the temp fallback).
    pub fn writable_dir(&self) -> Result<PathBuf> {
        for dir in self.candidates() {
            if fs::create_dir_all(dir).is_ok() {
                crate::config::restrict(dir, 0o700);
                let probe = dir.join(".probe");
                if fs::write(&probe, b"").is_ok() {
                    let _ = fs::remove_file(probe);
                    return Ok(dir.to_path_buf());
                }
            }
        }
        Err(crate::err::Error::internal("No writable folder for Canvas state."))
    }

    pub fn clear(&self) {
        for dir in self.candidates() {
            let _ = fs::remove_file(dir.join(FILE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SourceState;
    use crate::util::TempDir;

    #[test]
    fn snapshots_round_trip_and_ignore_other_schools() {
        let dir = TempDir::new();
        let store = Store::at(dir.path());
        let mut snap = store.load("https://a.test");
        assert!(snap.courses.is_empty());
        snap.sources.insert("courses".into(), SourceState { at: 5, ..Default::default() });
        assert!(store.save(&snap).unwrap().is_none());
        assert_eq!(store.load("https://a.test").sources["courses"].at, 5);
        assert!(store.load("https://b.test").sources.is_empty(), "another Canvas origin never sees this data");
        let _lock = store.lock().expect("lock");
    }
}
