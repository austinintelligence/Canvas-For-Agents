//! Loopback HTTP adapter. Only the operator's credential broker supplies Canvas grants.
use super::*;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(De)]
#[serde(deny_unknown_fields)]
struct Grant {
    key_sha256: X,
    origin: X,
    subject: X,
    oauth_token: X,
    expires_at: i64,
}
struct Account {
    grant: Grant,
    school: Arc<traffic::Budget>,
    session: Mutex<Option<(Instant, Engine)>>,
    queue: Arc<Semaphore>,
}
struct Gateway {
    accounts: M<X, Arc<Account>>,
    workers: Arc<Semaphore>,
    resident: Mutex<M<X, Instant>>,
    config: P,
    revision: std::time::SystemTime,
}
impl Gateway {
    fn load(config: &Path) -> R<Self> {
        let meta = config.metadata()?;
        if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
            return Err(us("Invalid operator configuration"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(us("Grant file must be private (0600)"));
            }
        }
        let grants: Vec<Grant> =
            serde_json::from_slice(&fs::read(config)?).map_err(|_| us("Invalid grant records"))?;
        let mut accounts = M::new();
        let mut schools = M::new();
        for mut grant in grants {
            let origin = nb(&grant.origin)?;
            if !isid(&grant.subject)
                || grant.oauth_token.len() < 8
                || grant.expires_at <= ns()
                || grant.key_sha256.len() != 64
                || !grant.key_sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || accounts.contains_key(&grant.key_sha256)
                || (!origin.starts_with("https://") && !cfg!(debug_assertions))
            {
                return Err(us("Invalid, duplicate or expired grant"));
            }
            grant.origin = origin.clone();
            let school = schools
                .entry(origin)
                .or_insert_with(|| traffic::Budget::new(4, Du::from_millis(100)))
                .clone();
            accounts.insert(
                grant.key_sha256.clone(),
                Arc::new(Account {
                    grant,
                    school,
                    session: Mutex::default(),
                    queue: Arc::new(Semaphore::new(3)),
                }),
            );
        }
        if accounts.is_empty() {
            return Err(us("No grants configured"));
        }
        Ok(Self {
            accounts,
            workers: Arc::new(Semaphore::new(16)),
            resident: Mutex::default(),
            config: config.into(),
            revision: meta.modified()?,
        })
    }
    fn unchanged(&self) -> bool {
        fs::metadata(&self.config).and_then(|m| m.modified()).ok() == Some(self.revision)
    }
    fn admit(&self, key: &str) -> bool {
        let mut resident = self.resident.lock().unwrap();
        if !resident.contains_key(key) && resident.len() >= 128 {
            let mut keys: Vec<_> = resident.iter().map(|(k, v)| (*v, k.clone())).collect();
            keys.sort();
            for (_, k) in keys {
                if let Ok(mut slot) = self.accounts[&k].session.try_lock() {
                    *slot = None;
                    resident.remove(&k);
                    break;
                }
            }
            if resident.len() >= 128 {
                return false;
            }
        }
        resident.insert(key.into(), Instant::now());
        true
    }
    fn reap(&self) {
        let mut resident = self.resident.lock().unwrap();
        resident.retain(|key, time| {
            let a = &self.accounts[key];
            if (time.elapsed() > Du::from_secs(300)
                || a.grant.expires_at <= ns()
                || !self.unchanged())
                && let Ok(mut slot) = a.session.try_lock()
            {
                *slot = None;
                return false;
            }
            true
        })
    }
}
async fn read(
    State(g): State<Arc<Gateway>>,
    headers: HeaderMap,
    Json(request): Json<J>,
) -> Result<Response, StatusCode> {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|t| t.strip_prefix("Bearer "))
        .filter(|t| (32..=512).contains(&t.len()))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let key = sh(token.as_bytes());
    let a = g
        .accounts
        .get(&key)
        .cloned()
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let queued = a
        .queue
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let worker = g
        .workers
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let reply = tokio::task::spawn_blocking(move || {
        let _holds = (queued, worker);
        let mut slot = a.session.lock().unwrap();
        if !g.admit(&key) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        if !g.unchanged() || a.grant.expires_at <= ns() {
            *slot = None;
            return Err(StatusCode::UNAUTHORIZED);
        }
        if slot.is_none() {
            let mut engine = Engine::new(&a.grant.origin, a.grant.oauth_token.clone())
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            let mut c = Cl::new(&a.grant.origin, a.grant.oauth_token.clone())
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            c.budget = a.school.clone();
            c.tr = false;
            engine.x.cl = Some(c);
            *slot = Some((
                Instant::now()
                    .checked_sub(Du::from_secs(61))
                    .unwrap_or_else(Instant::now),
                engine,
            ));
        }
        let (last, en) = slot.as_mut().unwrap();
        if en.x.s.u.is_none() || last.elapsed() >= Du::from_secs(60) {
            let Ok(profile) = user(en.x.cl.as_ref().unwrap()) else {
                *slot = None;
                return Err(StatusCode::BAD_GATEWAY);
            };
            if profile.id != a.grant.subject {
                *slot = None;
                return Err(StatusCode::FORBIDDEN);
            }
            en.x.s.u = Some(profile);
            en.x.s.src.insert(
                "user".into(),
                Ss {
                    at: ns(),
                    ..Default::default()
                },
            );
            *last = Instant::now()
        }
        let response = en.execute(request);
        if !g.unchanged() || a.grant.expires_at <= ns() {
            *slot = None;
            return Err(StatusCode::UNAUTHORIZED);
        }
        if response["error"] == "auth_invalid" {
            *slot = None;
        }
        Ok(response)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok((
        [
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        Json(reply),
    )
        .into_response())
}
pub(crate) fn serve(config: &Path, port: u16) -> R<X> {
    let g = Arc::new(Gateway::load(config)?);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async move {
            let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
            eprintln!("Listening on {}", listener.local_addr()?);
            let janitor = g.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Du::from_secs(30)).await;
                    janitor.reap()
                }
            });
            let router = Router::new()
                .route("/health", get(|| async { "ready" }))
                .route("/v1/read", post(read))
                .layer(DefaultBodyLimit::max(65536))
                .with_state(g);
            axum::serve(listener, router).await?;
            Ok(X::new())
        })
}
