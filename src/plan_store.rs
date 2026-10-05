use crate::app::AppError;
use crate::model::PlanRecord;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde_json::{Value, json};
use std::env;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
const RECORD_TTL_SECONDS: u64 = 24 * 60 * 60;
const CLAIM_TTL_SECONDS: u64 = 30 * 60;
const SEALED_PLAN_PREFIX: &str = "canvas.plan.sealed.v1:";
#[derive(Clone)]
pub(crate) enum PlanStore {
    Files(PathBuf),
    Upstash { client: reqwest::Client, url: String, token: String, cipher: XChaCha20Poly1305 },
}
pub(crate) enum PlanClaim {
    File(PathBuf),
    Upstash { token: String, owner: String },
}
impl PlanStore {
    pub(crate) fn from_env_or_files(directory: PathBuf) -> Result<Self, AppError> {
        match crate::config::hosted_store().map_err(AppError::Config)? {
            None => Ok(Self::Files(directory)),
            Some((client, url, token)) => Ok(Self::Upstash { client, url, token, cipher: plan_cipher_from_env()? }),
        }
    }
    pub(crate) fn files(directory: PathBuf) -> Self {
        Self::Files(directory)
    }
    pub(crate) fn hosted() -> Result<Self, AppError> {
        let Some((client, url, token)) = crate::config::hosted_store().map_err(AppError::Config)? else {
            return Err(AppError::Config("Hosted Canvas needs its connected Upstash Redis database.".to_string()));
        };
        Ok(Self::Upstash { client, url, token, cipher: plan_cipher_from_env()? })
    }
    pub(crate) async fn save(&self, plan: &PlanRecord) -> Result<(), AppError> {
        match self {
            Self::Files(directory) => save_file(directory, plan).await,
            Self::Upstash { cipher, .. } => {
                let value = seal_plan(cipher, plan)?;
                let result = self.command(json!(["SET", record_key(&plan.token), value, "EX", RECORD_TTL_SECONDS])).await?;
                if result.as_str() != Some("OK") {
                    return Err(AppError::Config("Hosted approval storage did not confirm the durable write.".to_string()));
                }
                Ok(())
            }
        }
    }
    pub(crate) async fn load(&self, token: &str) -> Result<PlanRecord, AppError> {
        validate_token(token)?;
        match self {
            Self::Files(directory) => load_file(directory, token).await,
            Self::Upstash { cipher, .. } => {
                let value = self.command(json!(["GET", record_key(token)])).await?;
                let Some(raw) = value.as_str() else {
                    return Err(AppError::PlanExpired);
                };
                open_plan(cipher, token, raw)
            }
        }
    }
    pub(crate) async fn claim(&self, token: &str) -> Result<PlanClaim, AppError> {
        validate_token(token)?;
        match self {
            Self::Files(directory) => claim_file(directory, token).await.map(PlanClaim::File),
            Self::Upstash { .. } => {
                let owner = Uuid::new_v4().to_string();
                let result = self.command(json!(["SET", claim_key(token), owner, "NX", "EX", CLAIM_TTL_SECONDS])).await?;
                if result.as_str() != Some("OK") {
                    return Err(AppError::PlanBusy);
                }
                Ok(PlanClaim::Upstash { token: token.to_string(), owner })
            }
        }
    }
    pub(crate) async fn release(&self, claim: PlanClaim) {
        match claim {
            PlanClaim::File(path) => {
                let _ = fs::remove_file(path).await;
            }
            PlanClaim::Upstash { token, owner } => {
                let script = "if redis.call('get',KEYS[1])==ARGV[1] then return redis.call('del',KEYS[1]) else return 0 end";
                let _ = self.command(json!(["EVAL", script, 1, claim_key(&token), owner])).await;
            }
        }
    }
    async fn command(&self, command: Value) -> Result<Value, AppError> {
        let Self::Upstash { client, url, token, .. } = self else {
            return Err(AppError::Config("Remote approval storage is not configured.".into()));
        };
        let response = client.post(url).bearer_auth(token).json(&command).send().await?;
        crate::config::hosted_store_result(response).await.map_err(AppError::Config)
    }
}
pub(crate) fn hosted_redis_ready() -> bool {
    crate::config::hosted_store().is_ok_and(|store| store.is_some()) && plan_cipher_from_env().is_ok()
}
fn plan_cipher_from_env() -> Result<XChaCha20Poly1305, AppError> {
    let raw = env::var("CREDENTIAL_ENCRYPTION_KEY").map_err(|_| AppError::Config("CREDENTIAL_ENCRYPTION_KEY is not configured.".to_string()))?;
    cipher_from_hex(&raw)
}
fn cipher_from_hex(raw: &str) -> Result<XChaCha20Poly1305, AppError> {
    let raw = raw.trim();
    if raw.len() != 64 {
        return Err(AppError::Config("CREDENTIAL_ENCRYPTION_KEY must be 64 hexadecimal characters.".to_string()));
    }
    let mut key = [0_u8; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16).map_err(|_| AppError::Config("CREDENTIAL_ENCRYPTION_KEY must be hexadecimal.".to_string()))?;
    }
    Ok(XChaCha20Poly1305::new(Key::from_slice(&key)))
}
fn plan_aad(token: &str) -> String {
    format!("canvas.plan-store.v1:{token}")
}
fn seal_plan(cipher: &XChaCha20Poly1305, plan: &PlanRecord) -> Result<String, AppError> {
    validate_token(&plan.token)?;
    let plaintext = serde_json::to_vec(plan)?;
    let first = *Uuid::new_v4().as_bytes();
    let second = *Uuid::new_v4().as_bytes();
    let mut nonce = [0_u8; 24];
    nonce[..16].copy_from_slice(&first);
    nonce[16..].copy_from_slice(&second[..8]);
    let aad = plan_aad(&plan.token);
    let ciphertext = cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: &plaintext, aad: aad.as_bytes() }).map_err(|_| AppError::Config("Hosted approval record could not be encrypted.".to_string()))?;
    let mut sealed = Vec::with_capacity(nonce.len() + ciphertext.len());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(format!("{SEALED_PLAN_PREFIX}{}", URL_SAFE_NO_PAD.encode(sealed)))
}
fn open_plan(cipher: &XChaCha20Poly1305, token: &str, stored: &str) -> Result<PlanRecord, AppError> {
    validate_token(token)?;
    let Some(sealed) = stored.strip_prefix(SEALED_PLAN_PREFIX) else {
        return Err(invalid_hosted_plan());
    };
    let bytes = URL_SAFE_NO_PAD.decode(sealed).map_err(|_| invalid_hosted_plan())?;
    if bytes.len() < 40 {
        return Err(invalid_hosted_plan());
    }
    let aad = plan_aad(token);
    let plaintext = cipher.decrypt(XNonce::from_slice(&bytes[..24]), Payload { msg: &bytes[24..], aad: aad.as_bytes() }).map_err(|_| invalid_hosted_plan())?;
    let plan: PlanRecord = serde_json::from_slice(&plaintext).map_err(|_| invalid_hosted_plan())?;
    if plan.token != token {
        return Err(invalid_hosted_plan());
    }
    Ok(plan)
}
fn invalid_hosted_plan() -> AppError {
    AppError::Config("Hosted approval record is invalid; prepare the action again.".to_string())
}
fn record_key(token: &str) -> String {
    format!("canvas:plan:{token}")
}
fn claim_key(token: &str) -> String {
    format!("canvas:claim:{token}")
}
async fn save_file(directory: &Path, plan: &PlanRecord) -> Result<(), AppError> {
    fs::create_dir_all(directory).await?;
    restrict_directory(directory).await?;
    let path = directory.join(format!("{}.json", plan.token));
    let temporary = directory.join(format!(".{}.tmp-{}", plan.token, Uuid::new_v4()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary).await?;
    file.write_all(&serde_json::to_vec_pretty(plan)?).await?;
    file.flush().await?;
    file.sync_all().await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600)).await?;
    }
    if let Err(error) = crate::atomic::replace(&temporary, &path) {
        let _ = fs::remove_file(&temporary).await;
        return Err(AppError::Io(error));
    }
    #[cfg(unix)]
    fs::File::open(directory).await?.sync_all().await?;
    Ok(())
}
async fn load_file(directory: &Path, token: &str) -> Result<PlanRecord, AppError> {
    let bytes = fs::read(directory.join(format!("{token}.json"))).await.map_err(|error| if error.kind() == std::io::ErrorKind::NotFound { AppError::PlanExpired } else { AppError::Io(error) })?;
    serde_json::from_slice(&bytes).map_err(AppError::from)
}
async fn claim_file(directory: &Path, token: &str) -> Result<PathBuf, AppError> {
    fs::create_dir_all(directory).await?;
    restrict_directory(directory).await?;
    let path = directory.join(format!(".{token}.claim"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut claimed = None;
    for _ in 0..2 {
        match options.open(&path).await {
            Ok(file) => {
                claimed = Some(file);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let stale = fs::metadata(&path).await.ok().and_then(|metadata| metadata.modified().ok()).is_some_and(|modified| SystemTime::now().duration_since(modified).is_ok_and(|age| age.as_secs() > CLAIM_TTL_SECONDS));
                if stale && fs::remove_file(&path).await.is_ok() {
                    continue;
                }
                return Err(AppError::PlanBusy);
            }
            Err(error) => return Err(AppError::Io(error)),
        }
    }
    let mut file = claimed.ok_or(AppError::PlanBusy)?;
    file.write_all(std::process::id().to_string().as_bytes()).await?;
    file.flush().await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).await?;
    }
    Ok(path)
}
async fn restrict_directory(path: &Path) -> Result<(), AppError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).await?;
    }
    Ok(())
}
fn validate_token(token: &str) -> Result<(), AppError> {
    if token.len() == 22 && token.starts_with("p_") && token[2..].chars().all(|character| character.is_ascii_hexdigit()) {
        return Ok(());
    }
    Err(AppError::InvalidInput("enter the exact plan token returned by plan".to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ActionInput, EntityRef, PlannedAction};
    use std::collections::BTreeMap;
    fn plan(token: &str) -> PlanRecord {
        PlanRecord {
            schema_version: "canvas.plan.v1".into(),
            token: token.into(),
            profile: "hosted".into(),
            base_url: "https://secret-school.instructure.com".into(),
            user_id: "student-123".into(),
            created_at: 1,
            expires_at: 2,
            nonce: "nonce".into(),
            actions: vec![PlannedAction {
                input: ActionInput { op: "message".into(), target: "Counselor".into(), text: Some("private approval text".into()), file: None, url: None, recipients: vec!["recipient-456".into()], set: BTreeMap::new() },
                target: EntityRef { kind: "conversation".into(), id: "target-789".into(), course_id: None, title: "Counselor".into(), endpoint: "/api/v1/conversations".into() },
                before: Value::Null,
                file: None,
            }],
            fingerprint: "fingerprint".into(),
            committed: false,
            uncertain: false,
        }
    }
    #[test]
    fn plan_keys_are_namespaced() {
        assert_eq!(record_key("p_123"), "canvas:plan:p_123");
        assert_eq!(claim_key("p_123"), "canvas:claim:p_123");
    }
    #[test]
    fn only_exact_plan_tokens_validate() {
        assert!(validate_token("p_12345678901234567890").is_ok());
        assert!(validate_token("../p_12345678901234567890").is_err());
    }
    #[test]
    fn hosted_plan_roundtrip_is_encrypted_and_token_bound() {
        let cipher = cipher_from_hex(&"ab".repeat(32)).unwrap();
        let token = "p_12345678901234567890";
        let plan = plan(token);
        let sealed = seal_plan(&cipher, &plan).unwrap();
        assert!(sealed.starts_with(SEALED_PLAN_PREFIX));
        for secret in ["secret-school", "private approval text", "recipient-456", "target-789"] {
            assert!(!sealed.contains(secret));
        }
        assert_eq!(open_plan(&cipher, token, &sealed).unwrap().token, token);
        assert!(open_plan(&cipher, "p_00000000000000000000", &sealed).is_err(), "a different plan token must change the authenticated context");
    }
    #[test]
    fn hosted_plan_rejects_legacy_plaintext() {
        let cipher = cipher_from_hex(&"ab".repeat(32)).unwrap();
        let token = "p_12345678901234567890";
        let plaintext = serde_json::to_string(&plan(token)).unwrap();
        assert!(matches!(open_plan(&cipher, token, &plaintext), Err(AppError::Config(_))));
    }
    #[tokio::test]
    async fn file_claim_allows_only_one_commit_at_a_time() {
        let directory = std::env::temp_dir().join(format!("canvas-plan-claim-{}", Uuid::new_v4()));
        let store = PlanStore::files(directory.clone());
        let token = "p_12345678901234567890";
        let first = store.claim(token).await.expect("first claim");
        assert!(matches!(store.claim(token).await, Err(AppError::PlanBusy)));
        store.release(first).await;
        let second = store.claim(token).await.expect("released claim");
        store.release(second).await;
        std::fs::remove_dir_all(directory).expect("remove test directory");
    }
}
