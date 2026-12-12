struct Sto {
    p: Option<P>,
    f: P,
}
impl Sto {
    fn stamp(&self) -> Option<std::time::SystemTime> {
        self.p
            .iter()
            .chain([&self.f])
            .filter_map(|d| fs::metadata(d.join("snapshot.json")).ok()?.modified().ok())
            .max()
    }
    fn open(n: &str) -> Sto {
        Sto {
            p: sdir(n),
            f: fdir(n),
        }
    }
    fn ds(&self) -> impl Iterator<Item = &Path> {
        self.p
            .as_deref()
            .into_iter()
            .chain(Some(self.f.as_path()).filter(|d| own(d)))
    }
    fn load(&self, b: &str) -> Sn {
        self.ds()
            .filter_map(|d| fs::read(d.join("snapshot.json")).ok())
            .filter_map(|x| serde_json::from_slice::<Sn>(&x).ok())
            .filter(|s| s.v == VER && s.b == b)
            .enumerate()
            .max_by_key(|(i, s)| {
                (
                    s.src.values().map(|s| s.at).max().unwrap_or(0),
                    std::cmp::Reverse(*i),
                )
            })
            .map(|x| x.1)
            .unwrap_or_else(|| Sn {
                v: VER,
                b: b.into(),
                ..Default::default()
            })
    }
    fn save(&self, s: &Sn) -> R<Option<X>> {
        let x = serde_json::to_vec(s)?;
        Ok(self
            .ds()
            .all(|d| wo(&d.join("snapshot.json"), &x).is_err())
            .then(|| "snapshot not saved (read-only folders); answers not cached".into()))
    }
    fn lock(&self) -> Option<fs::File> {
        self.ds().find_map(|d| {
            fs::create_dir_all(d).ok()?;
            rs(d, 0o700);
            let f = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(d.join("sync.lock"))
                .ok()?;
            f.lock().ok()?;
            Some(f)
        })
    }
    fn wd(&self) -> R<P> {
        self.ds()
            .find(|d| {
                fs::create_dir_all(d).is_ok() && {
                    rs(d, 0o700);
                    let p = d.join(".probe");
                    fs::write(&p, b"").is_ok() && fs::remove_file(p).is_ok()
                }
            })
            .map(Into::into)
            .ok_or_else(|| it("No writable state folder."))
    }
    fn clear(&self) {
        for d in self.ds() {
            let _ = fs::remove_file(d.join("snapshot.json"));
            if let Ok(entries) = fs::read_dir(d) {
                for ent in entries.flatten() {
                    let name = ent.file_name().to_string_lossy().into_owned();
                    if name.len() == 64
                        && name.bytes().all(|b| b.is_ascii_hexdigit())
                        && ent.file_type().is_ok_and(|t| t.is_dir())
                    {
                        for leaf in [
                            "snapshot.json",
                            "reads.sqlite",
                            "reads.sqlite-journal",
                            "reads.sqlite-wal",
                            "reads.sqlite-shm",
                        ] {
                            let _ = fs::remove_file(ent.path().join(leaf));
                        }
                    }
                }
            }
        }
    }
}
fn own(d: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let pa = d.parent();
        for p in pa.into_iter().chain([d]) {
            if !p.exists() && fs::create_dir(p).is_ok() {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o700));
            }
        }
        let pr = std::env::temp_dir().join(f!(".canvas-uid-{}", rh(6)));
        let me = fs::File::create(&pr)
            .ok()
            .and_then(|f| f.metadata().ok())
            .map(|m| m.uid());
        let _ = fs::remove_file(&pr);
        let Some(me) = me else { return false };
        let ok = |p: &Path| {
            fs::symlink_metadata(p)
                .is_ok_and(|m| m.is_dir() && m.uid() == me && m.mode() & 0o077 == 0)
        };
        ok(d) && pa.is_none_or(ok)
    }
    #[cfg(not(unix))]
    {
        let _ = fs::create_dir_all(d);
        true
    }
}
