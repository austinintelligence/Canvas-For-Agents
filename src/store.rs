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

    /// The state folder, then the temp fallback, but only folders this user owns (a shared /tmp
    /// must never let another account plant or read a snapshot).
    fn candidates(&self) -> impl Iterator<Item = &Path> {
        self.primary.as_deref().into_iter().chain(std::iter::once(self.fallback.as_path()).filter(|dir| owned_private(dir)))
    }

    /// The newest snapshot for this Canvas origin, or an empty one.
    pub fn load(&self, base_url: &str) -> Snapshot {
        self.candidates().filter_map(|dir| fs::read(dir.join(FILE)).ok()).filter_map(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok()).filter(|snap| snap.schema == SCHEMA && snap.base_url == base_url).enumerate().max_by_key(|(index, snap)| (snap.sources.values().map(|s| s.at).max().unwrap_or(0), std::cmp::Reverse(*index))).map(|(_, snap)| snap).unwrap_or_else(|| Snapshot {
            schema: SCHEMA,
            base_url: base_url.to_string(),
            ..Default::default()
        })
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

/// Create the folder if needed (owner-only), then confirm this user owns it and nobody else can enter.
fn owned_private(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let parent = dir.parent();
        for path in parent.into_iter().chain([dir]) {
            if !path.exists() && fs::create_dir(path).is_ok() {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
            }
        }
        // Our uid: the owner of a file we just created ourselves.
        let probe = std::env::temp_dir().join(format!(".canvas-uid-{}", crate::util::random_hex(6)));
        let me = fs::File::create(&probe).ok().and_then(|f| f.metadata().ok()).map(|m| m.uid());
        let _ = fs::remove_file(&probe);
        let Some(me) = me else { return false };
        let private = |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.uid() == me && m.mode() & 0o077 == 0);
        private(dir) && parent.is_none_or(private)
    }
    #[cfg(not(unix))]
    {
        let _ = fs::create_dir_all(dir);
        true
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
