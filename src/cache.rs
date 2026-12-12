//! Disposable bounded cache. Authority stays with the source snapshot and live checks.
use super::*;
use rusqlite::{Connection, params};

#[derive(Default)]
pub(crate) struct Memo {
    conn: Mutex<Option<Connection>>,
    pub(crate) file: Option<P>,
    pub(crate) generation: X,
    pub(crate) fresh: bool,
    pub(crate) ttl: i64,
    pub(crate) oldest: std::sync::atomic::AtomicI64,
}

impl Memo {
    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
        let mut slot = self.conn.lock().ok()?;
        if slot.is_none() {
            let db = if let Some(path) = &self.file {
                if !path.parent()?.is_dir() {
                    return None;
                }
                Connection::open(path).ok()?
            } else {
                Connection::open_in_memory().ok()?
            };
            db.busy_timeout(Du::from_millis(100)).ok()?;
            db.execute_batch("PRAGMA trusted_schema=OFF;
                PRAGMA cache_size=-512;
                PRAGMA synchronous=NORMAL;
                PRAGMA max_page_count=2048;
                CREATE TABLE IF NOT EXISTS memo(k TEXT PRIMARY KEY, t INTEGER NOT NULL, data BLOB NOT NULL);
                CREATE INDEX IF NOT EXISTS stamp ON memo(t);").ok()?;
            *slot = Some(db);
        }
        f(slot.as_ref()?).ok()
    }
    pub fn read(&self, tag: &str, load: impl FnOnce() -> R<J>) -> R<J> {
        if self.ttl == 0 || self.generation.is_empty() {
            return load();
        }
        let key = sh(f!("{}:{tag}", self.generation).as_bytes());
        let now = ns();
        if !self.fresh
            && let Some((t, bytes)) = self.with(|db| {
                db.query_row(
                    "SELECT t,data FROM memo WHERE k=?1 AND t BETWEEN ?2 AND ?3",
                    params![key, now - self.ttl, now],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)),
                )
            })
        {
            if bytes.is_empty() && now - t < 60 {
                return Err(e(K::Pd, "Access unavailable (cached)"));
            }
            if let Ok(v) = serde_json::from_slice(&bytes) {
                self.oldest.fetch_min(t, Relaxed);
                return Ok(v);
            }
        }
        let mut r = load();
        let bytes = match &mut r {
            Ok(v) => {
                sv(v);
                serde_json::to_vec(v)?
            }
            Err(x) if matches!(x.k, K::Pd | K::Nf) => vec![],
            _ => return r,
        };
        if bytes.len() <= 256 * 1024 {
            self.with(|db|{
                db.execute("DELETE FROM memo WHERE t<?1 OR k IN (SELECT k FROM memo ORDER BY t DESC LIMIT -1 OFFSET 255)",[now-300])?;
                db.execute("INSERT OR REPLACE INTO memo(k,t,data) VALUES(?1,?2,?3)",params![key,now,bytes])
            });
        }
        r
    }
}

impl Sto {
    pub(crate) fn bound(name: &str, base: &str, token: &str) -> Self {
        let mut st = Self::open(name);
        let key = sh(f!("v3\0{name}\0{base}\0{token}").as_bytes());
        st.p = st.p.map(|p| p.join(&key));
        st.f = st.f.join(key);
        st
    }
}
