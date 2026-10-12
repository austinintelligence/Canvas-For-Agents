use crate::academic::{AcademicRuntime, AcademicSnapshot, SnapshotDiff};
use crate::model::ActiveProfile;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::fs;
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;
const SNAPSHOT_TTL_SECONDS: u64 = 24 * 60 * 60;
pub(crate) struct AcademicStore {
    memory: RwLock<Option<AcademicRuntime>>,
    swap_lock: Mutex<()>,
    valid: AtomicBool,
    backend: Backend,
}
#[derive(Deserialize, Serialize)]
struct HostedEnvelope {
    #[serde(default)]
    refresh_sequence: Option<u64>,
    version: i64,
    sealed: String,
}
struct BackendSwap {
    previous: Option<AcademicRuntime>,
    stored: AcademicRuntime,
    accepted: bool,
}
pub(crate) struct AcademicSwap {
    pub(crate) diff: Option<SnapshotDiff>,
    pub(crate) fingerprint: String,
    pub(crate) baseline_advanced: bool,
}
enum Backend {
    Memory,
    Local { path: PathBuf, cipher: XChaCha20Poly1305, aad: String },
    Hosted { client: reqwest::Client, url: String, token: String, key: String, cipher: XChaCha20Poly1305, aad: String },
    Broken(String),
}
impl AcademicStore {
    pub(crate) fn memory() -> Self {
        Self { memory: RwLock::new(None), swap_lock: Mutex::new(()), valid: AtomicBool::new(false), backend: Backend::Memory }
    }
    pub(crate) fn local(profile: &ActiveProfile) -> Self {
        if !env_truthy("CANVAS_DURABLE_SNAPSHOT") {
            return Self::memory();
        }
        let tenant = tenant_key(profile);
        let backend = local_backend(&tenant).unwrap_or_else(Backend::Broken);
        Self { memory: RwLock::new(None), swap_lock: Mutex::new(()), valid: AtomicBool::new(false), backend }
    }
    pub(crate) fn hosted(profile: &ActiveProfile) -> Result<Self, String> {
        // Shared, timeout-bounded Upstash client (validated HTTPS origin) instead of an unbounded per-request client.
        let (client, url, token) = crate::config::hosted_store()?.ok_or_else(|| "hosted academic snapshots need the Upstash store".to_string())?;
        let raw_key = env::var("CREDENTIAL_ENCRYPTION_KEY").map_err(|_| "CREDENTIAL_ENCRYPTION_KEY is not configured".to_string())?;
        let cipher = cipher_from_hex(&raw_key)?;
        let tenant = tenant_key(profile);
        Ok(Self { memory: RwLock::new(None), swap_lock: Mutex::new(()), valid: AtomicBool::new(false), backend: Backend::Hosted { client, url, token, key: format!("canvas:academic:{tenant}"), cipher, aad: format!("canvas.academic-store.v1:{tenant}") } })
    }
    pub(crate) fn is_valid(&self) -> bool {
        self.valid.load(Ordering::Acquire)
    }
    pub(crate) fn invalidate(&self) {
        self.valid.store(false, Ordering::Release);
    }
    pub(crate) async fn begin_refresh(&self) -> Result<Option<u64>, String> {
        let Backend::Hosted { client, url, token, key, .. } = &self.backend else {
            return match &self.backend {
                Backend::Broken(message) => Err(message.clone()),
                _ => Ok(None),
            };
        };
        let sequence_key = format!("{key}:sequence");
        let script = "local value=redis.call('INCR',KEYS[1]); redis.call('EXPIRE',KEYS[1],ARGV[1]); return value";
        let value = redis_command(client, url, token, json!(["EVAL", script, 1, sequence_key, SNAPSHOT_TTL_SECONDS * 7])).await?;
        value.as_u64().filter(|value| *value > 0).map(Some).ok_or_else(|| "academic snapshot store returned an invalid refresh sequence".into())
    }
    pub(crate) async fn load(&self) -> Result<Option<AcademicRuntime>, String> {
        if let Some(runtime) = self.memory.read().await.as_ref() {
            return Ok(Some(runtime.clone()));
        }
        let snapshot = self.load_backend().await?;
        let runtime = snapshot.map(AcademicRuntime::from_snapshot).transpose()?;
        if let Some(runtime) = runtime.as_ref() {
            *self.memory.write().await = Some(runtime.clone());
        }
        Ok(runtime)
    }
    pub(crate) async fn swap(&self, newer: AcademicRuntime) -> Result<AcademicSwap, String> {
        let _guard = self.swap_lock.lock().await;
        let outcome = match &self.backend {
            Backend::Hosted { client, url, token, key, cipher, aad } => hosted_compare_and_swap(client, url, token, key, cipher, aad, newer).await?,
            Backend::Local { .. } => {
                let older = self.load_backend().await?.map(AcademicRuntime::from_snapshot).transpose()?;
                if older.as_ref().is_some_and(|older| runtime_is_at_least(older, &newer)) {
                    BackendSwap { previous: older.clone(), stored: older.expect("checked as present"), accepted: false }
                } else {
                    self.save_local(&newer.snapshot).await?;
                    BackendSwap { previous: older, stored: newer, accepted: true }
                }
            }
            Backend::Memory => {
                let older = self.memory.read().await.clone();
                if older.as_ref().is_some_and(|older| runtime_is_at_least(older, &newer)) { BackendSwap { previous: older.clone(), stored: older.expect("checked as present"), accepted: false } } else { BackendSwap { previous: older, stored: newer, accepted: true } }
            }
            Backend::Broken(message) => return Err(message.clone()),
        };
        let diff = outcome.previous.as_ref().map(|older| older.diff(&outcome.stored));
        let fingerprint = outcome.stored.fingerprint.clone();
        let baseline_advanced = outcome.accepted;
        *self.memory.write().await = Some(outcome.stored);
        self.valid.store(true, Ordering::Release);
        Ok(AcademicSwap { diff, fingerprint, baseline_advanced })
    }
    pub(crate) async fn compare_without_advancing(&self, candidate: AcademicRuntime) -> Result<AcademicSwap, String> {
        let _guard = self.swap_lock.lock().await;
        let current = match &self.backend {
            Backend::Memory => self.memory.read().await.clone(),
            Backend::Broken(message) => return Err(message.clone()),
            _ => self.load_backend().await?.map(AcademicRuntime::from_snapshot).transpose()?,
        };
        let (diff, fingerprint, retained) = match current {
            Some(current) if runtime_is_at_least(&current, &candidate) => {
                let diff = current.diff(&current);
                let fingerprint = current.fingerprint.clone();
                (Some(diff), fingerprint, Some(current))
            }
            Some(current) => (Some(current.diff(&candidate)), candidate.fingerprint.clone(), Some(current)),
            None => (None, candidate.fingerprint.clone(), None),
        };
        if let Some(retained) = retained {
            *self.memory.write().await = Some(retained);
            self.valid.store(!matches!(&self.backend, Backend::Hosted { .. }), Ordering::Release);
        }
        Ok(AcademicSwap { diff, fingerprint, baseline_advanced: false })
    }
    async fn load_backend(&self) -> Result<Option<AcademicSnapshot>, String> {
        match &self.backend {
            Backend::Memory => Ok(None),
            Backend::Broken(message) => Err(message.clone()),
            Backend::Local { path, cipher, aad } => match fs::read_to_string(path).await {
                Ok(sealed) => open(cipher, aad, sealed.trim()).map(Some),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(format!("could not read the academic snapshot: {error}")),
            },
            Backend::Hosted { client, url, token, key, cipher, aad } => {
                let value = redis_command(client, url, token, json!(["GET", key])).await?;
                value.as_str().map(|stored| decode_hosted_snapshot(cipher, aad, stored)).transpose()
            }
        }
    }
    async fn save_local(&self, snapshot: &AcademicSnapshot) -> Result<(), String> {
        let Backend::Local { path, cipher, aad } = &self.backend else {
            return Err("local academic snapshot storage is not configured".to_string());
        };
        let parent = path.parent().ok_or_else(|| "academic snapshot path has no parent".to_string())?;
        fs::create_dir_all(parent).await.map_err(|error| format!("could not create the academic snapshot folder: {error}"))?;
        restrict_directory(parent).await?;
        let temporary = parent.join(format!(".snapshot-{}.tmp", Uuid::new_v4()));
        fs::write(&temporary, seal(cipher, aad, snapshot)?).await.map_err(|error| format!("could not write the academic snapshot: {error}"))?;
        restrict_file(&temporary).await?;
        crate::atomic::replace(&temporary, path).map_err(|error| format!("could not replace the academic snapshot: {error}"))?;
        restrict_file(path).await?;
        Ok(())
    }
}
async fn hosted_compare_and_swap(client: &reqwest::Client, url: &str, token: &str, key: &str, cipher: &XChaCha20Poly1305, aad: &str, newer: AcademicRuntime) -> Result<BackendSwap, String> {
    let newer_version = snapshot_timestamp(&newer.snapshot);
    let envelope = serde_json::to_string(&HostedEnvelope { refresh_sequence: newer.snapshot.refresh_sequence, version: newer_version, sealed: seal(cipher, aad, &newer.snapshot)? }).map_err(|error| format!("could not encode the hosted snapshot envelope: {error}"))?;
    let script = r#"local current=redis.call('GET',KEYS[1]); if ARGV[1]=='' then if current then return 0 end elseif current~=ARGV[1] then return 0 end; redis.call('SET',KEYS[1],ARGV[2],'EX',ARGV[3]); return 1"#;
    for _ in 0..8 {
        let current_value = redis_command(client, url, token, json!(["GET", key])).await?;
        let current_raw = current_value.as_str();
        let current = current_raw.map(|stored| decode_hosted_snapshot(cipher, aad, stored)).transpose()?.map(AcademicRuntime::from_snapshot).transpose()?;
        if current.as_ref().is_some_and(|current| runtime_is_at_least(current, &newer)) {
            return Ok(BackendSwap { previous: current.clone(), stored: current.expect("checked as present"), accepted: false });
        }
        let accepted = redis_command(client, url, token, json!(["EVAL", script, 1, key, current_raw.unwrap_or(""), envelope, SNAPSHOT_TTL_SECONDS])).await?;
        if accepted.as_i64() == Some(1) {
            return Ok(BackendSwap { previous: current, stored: newer, accepted: true });
        }
    }
    Err("academic snapshot store stayed contended; retry the read".to_string())
}
fn decode_hosted_snapshot(cipher: &XChaCha20Poly1305, aad: &str, stored: &str) -> Result<AcademicSnapshot, String> {
    match serde_json::from_str::<HostedEnvelope>(stored) {
        Ok(envelope) => {
            let snapshot = open(cipher, aad, &envelope.sealed)?;
            if snapshot_timestamp(&snapshot) != envelope.version || snapshot.refresh_sequence != envelope.refresh_sequence {
                return Err("stored academic snapshot version is corrupt".to_string());
            }
            Ok(snapshot)
        }
        Err(_) => open(cipher, aad, stored),
    }
}
fn runtime_is_at_least(current: &AcademicRuntime, candidate: &AcademicRuntime) -> bool {
    match (current.snapshot.refresh_sequence, candidate.snapshot.refresh_sequence) {
        (Some(current), Some(candidate)) => current >= candidate,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => snapshot_timestamp(&current.snapshot) >= snapshot_timestamp(&candidate.snapshot),
    }
}
fn snapshot_timestamp(snapshot: &AcademicSnapshot) -> i64 {
    snapshot.captured_at.as_deref().and_then(|captured_at| DateTime::parse_from_rfc3339(captured_at).ok()).and_then(|captured_at| captured_at.timestamp_nanos_opt()).unwrap_or(0)
}
fn local_backend(tenant: &str) -> Result<Backend, String> {
    let data = crate::config::data_dir().ok_or_else(|| "this computer has no application-data directory".to_string())?;
    // The snapshot key lives in the owner-only config folder, apart from the ciphertext in the data folder.
    let key_dir = crate::config::config_dir().ok_or_else(|| "this computer has no config directory".to_string())?.join("keys");
    let key_path = key_dir.join(format!("{tenant}.key"));
    let raw_key = load_or_create_key(&key_dir, &key_path)?;
    Ok(Backend::Local { path: data.join("academic").join(format!("{tenant}.snapshot")), cipher: cipher_from_hex(&raw_key)?, aad: format!("canvas.academic-store.v1:{tenant}") })
}
/// Read the snapshot key, creating it if absent. A new key is written to a private temporary file and
/// linked into place, so a concurrent reader never sees a half-written key, and the first writer wins.
/// An empty or malformed key (an interrupted earlier run) is replaced instead of breaking every start.
fn load_or_create_key(dir: &Path, path: &Path) -> Result<String, String> {
    for _ in 0..3 {
        match std::fs::read_to_string(path) {
            Ok(value) if cipher_from_hex(value.trim()).is_ok() => return Ok(value.trim().to_string()),
            Ok(_) => {
                let _ = std::fs::remove_file(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not read the snapshot key: {error}")),
        }
        let value = random_hex_key();
        let temporary = dir.join(format!(".{}.tmp", Uuid::new_v4()));
        write_owner_only(dir, &temporary, &value).map_err(|error| format!("could not save the snapshot key: {error}"))?;
        let linked = std::fs::hard_link(&temporary, path);
        let _ = std::fs::remove_file(&temporary);
        match linked {
            Ok(()) => return Ok(value),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("could not save the snapshot key: {error}")),
        }
    }
    Err("could not settle on a snapshot key".to_string())
}
fn write_owner_only(dir: &Path, path: &Path, value: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(value.as_bytes())?;
    file.sync_all()
}
fn tenant_key(profile: &ActiveProfile) -> String {
    let mut hasher = Sha256::new();
    hasher.update(profile.base_url.as_bytes());
    hasher.update([0]);
    hasher.update(profile.token.as_bytes());
    hex_digest(hasher.finalize().as_slice())
}
fn seal(cipher: &XChaCha20Poly1305, aad: &str, snapshot: &AcademicSnapshot) -> Result<String, String> {
    let plaintext = serde_json::to_vec(snapshot).map_err(|error| format!("could not encode the academic snapshot: {error}"))?;
    let first = *Uuid::new_v4().as_bytes();
    let second = *Uuid::new_v4().as_bytes();
    let mut nonce = [0_u8; 24];
    nonce[..16].copy_from_slice(&first);
    nonce[16..].copy_from_slice(&second[..8]);
    let ciphertext = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: &plaintext, aad: aad.as_bytes() }).map_err(|_| "could not encrypt the academic snapshot".to_string())?;
    let mut sealed = Vec::with_capacity(nonce.len() + ciphertext.len());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(URL_SAFE_NO_PAD.encode(sealed))
}
fn open(cipher: &XChaCha20Poly1305, aad: &str, sealed: &str) -> Result<AcademicSnapshot, String> {
    let bytes = URL_SAFE_NO_PAD.decode(sealed).map_err(|_| "stored academic snapshot is corrupt".to_string())?;
    if bytes.len() < 40 {
        return Err("stored academic snapshot is corrupt".to_string());
    }
    let plaintext = cipher.decrypt(XNonce::from_slice(&bytes[..24]), Payload { msg: &bytes[24..], aad: aad.as_bytes() }).map_err(|_| "stored academic snapshot cannot be decrypted".to_string())?;
    serde_json::from_slice(&plaintext).map_err(|_| "stored academic snapshot is corrupt".to_string())
}
fn cipher_from_hex(raw: &str) -> Result<XChaCha20Poly1305, String> {
    let raw = raw.trim();
    if raw.len() != 64 {
        return Err("snapshot encryption key must be 64 hexadecimal characters".to_string());
    }
    let mut key = [0_u8; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16).map_err(|_| "snapshot encryption key must be hexadecimal".to_string())?;
    }
    Ok(XChaCha20Poly1305::new(Key::from_slice(&key)))
}
fn random_hex_key() -> String {
    let mut bytes = [0_u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    hex_digest(&bytes)
}
fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
async fn redis_command(client: &reqwest::Client, url: &str, token: &str, command: Value) -> Result<Value, String> {
    let response = client.post(url).bearer_auth(token).json(&command).send().await.map_err(|_| "academic snapshot store is unavailable".to_string())?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|_| "academic snapshot store returned an invalid response".to_string())?;
    if !status.is_success() || body.get("error").is_some() {
        return Err("academic snapshot store rejected the request".to_string());
    }
    Ok(body.get("result").cloned().unwrap_or(Value::Null))
}
fn env_truthy(name: &str) -> bool {
    env::var(name).is_ok_and(|value| matches!(value.trim(), "1" | "true" | "yes" | "on"))
}
async fn restrict_directory(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).await.map_err(|error| format!("could not restrict snapshot folder: {error}"))?;
    }
    Ok(())
}
async fn restrict_file(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await.map_err(|error| format!("could not restrict snapshot file: {error}"))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_keys_survive_races_and_replace_damaged_files() {
        let dir = crate::test_support::TempDir::new();
        let keys = dir.path().join("keys");
        let path = keys.join("t.key");
        let first = load_or_create_key(&keys, &path).unwrap();
        assert_eq!(load_or_create_key(&keys, &path).unwrap(), first, "an existing key is reused");
        std::fs::write(&path, "").unwrap();
        let replaced = load_or_create_key(&keys, &path).unwrap();
        assert!(cipher_from_hex(&replaced).is_ok() && replaced != first, "an empty key is regenerated");
        assert_eq!(std::fs::read_dir(&keys).unwrap().count(), 1, "no temporary files are left behind");
    }
    fn profile(token: &str) -> ActiveProfile {
        ActiveProfile { name: "test".into(), base_url: "https://school.instructure.com".into(), token: token.into(), user: None, timezone: None }
    }
    #[test]
    fn tenant_keys_are_stable_and_secret_separating() {
        let first = tenant_key(&profile("secret-one"));
        assert_eq!(first.len(), 64);
        assert_eq!(first, tenant_key(&profile("secret-one")));
        assert_ne!(first, tenant_key(&profile("secret-two")));
        assert!(!first.contains("secret"));
    }
    #[test]
    fn encrypted_snapshot_roundtrip_binds_tenant_aad() {
        let cipher = cipher_from_hex(&"ab".repeat(32)).unwrap();
        let snapshot = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00Z".into()), ..AcademicSnapshot::default() };
        let sealed = seal(&cipher, "tenant-a", &snapshot).unwrap();
        assert!(!sealed.contains("captured_at"));
        assert_eq!(open(&cipher, "tenant-a", &sealed).unwrap().captured_at, snapshot.captured_at);
        assert!(open(&cipher, "tenant-b", &sealed).is_err());
    }
    #[test]
    fn hosted_envelope_preserves_monotonic_version_and_reads_legacy_ciphertext() {
        let cipher = cipher_from_hex(&"ab".repeat(32)).unwrap();
        let snapshot = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00.123456789Z".into()), refresh_sequence: Some(42), ..AcademicSnapshot::default() };
        let sealed = seal(&cipher, "tenant-a", &snapshot).unwrap();
        let envelope = serde_json::to_string(&HostedEnvelope { refresh_sequence: snapshot.refresh_sequence, version: snapshot_timestamp(&snapshot), sealed: sealed.clone() }).unwrap();
        assert_eq!(decode_hosted_snapshot(&cipher, "tenant-a", &envelope).unwrap(), snapshot);
        assert_eq!(decode_hosted_snapshot(&cipher, "tenant-a", &sealed).unwrap(), snapshot);
    }
    #[tokio::test]
    async fn memory_store_swaps_and_invalidates_without_losing_baseline() {
        let store = AcademicStore::memory();
        let first = AcademicRuntime::from_snapshot(AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00Z".into()), ..AcademicSnapshot::default() }).unwrap();
        assert!(store.swap(first).await.unwrap().diff.is_none());
        assert!(store.is_valid());
        store.invalidate();
        assert!(!store.is_valid());
        assert!(store.load().await.unwrap().is_some());
        let mut changed = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:01Z".into()), ..AcademicSnapshot::default() };
        changed.courses.push(crate::academic::Course { id: "c1".into(), name: "Biology".into(), code: None, active: true });
        let diff = store.swap(AcademicRuntime::from_snapshot(changed).unwrap()).await.unwrap().diff.unwrap();
        assert_eq!(diff.changes.len(), 1);
    }
    #[tokio::test]
    async fn memory_store_rejects_older_snapshot_after_newer_snapshot() {
        let store = AcademicStore::memory();
        let mut newer = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:02Z".into()), ..AcademicSnapshot::default() };
        newer.courses.push(crate::academic::Course { id: "new".into(), name: "New state".into(), code: None, active: true });
        store.swap(AcademicRuntime::from_snapshot(newer).unwrap()).await.unwrap();
        let older = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:01Z".into()), ..AcademicSnapshot::default() };
        let swap = store.swap(AcademicRuntime::from_snapshot(older).unwrap()).await.unwrap();
        assert!(swap.diff.unwrap().changes.is_empty());
        assert!(!swap.baseline_advanced);
        assert_eq!(store.load().await.unwrap().unwrap().fingerprint, swap.fingerprint);
    }
    #[tokio::test]
    async fn refresh_sequence_beats_later_completion_timestamp() {
        let store = AcademicStore::memory();
        let mut newer = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00Z".into()), refresh_sequence: Some(2), ..AcademicSnapshot::default() };
        newer.courses.push(crate::academic::Course { id: "new".into(), name: "New state".into(), code: None, active: true });
        store.swap(AcademicRuntime::from_snapshot(newer).unwrap()).await.unwrap();
        let stale_slow_response = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:10Z".into()), refresh_sequence: Some(1), ..AcademicSnapshot::default() };
        let rejected = store.swap(AcademicRuntime::from_snapshot(stale_slow_response).unwrap()).await.unwrap();
        assert!(!rejected.baseline_advanced);
        assert_eq!(store.load().await.unwrap().unwrap().snapshot.courses[0].id, "new");
    }
    #[tokio::test]
    async fn stale_partial_candidate_cannot_describe_changes_after_newer_baseline() {
        let store = AcademicStore::memory();
        let mut current = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00Z".into()), refresh_sequence: Some(2), ..AcademicSnapshot::default() };
        current.courses.push(crate::academic::Course { id: "c1".into(), name: "Current name".into(), code: None, active: true });
        store.swap(AcademicRuntime::from_snapshot(current).unwrap()).await.unwrap();
        let mut stale_partial = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:10Z".into()), refresh_sequence: Some(1), ..AcademicSnapshot::default() };
        stale_partial.courses.push(crate::academic::Course { id: "c1".into(), name: "Stale name".into(), code: None, active: true });
        stale_partial.source_coverage.partial.insert("courses".into());
        let comparison = store.compare_without_advancing(AcademicRuntime::from_snapshot(stale_partial).unwrap()).await.unwrap();
        assert!(!comparison.baseline_advanced);
        assert!(comparison.diff.unwrap().changes.is_empty());
        assert_eq!(comparison.fingerprint, store.load().await.unwrap().unwrap().fingerprint);
    }
}
