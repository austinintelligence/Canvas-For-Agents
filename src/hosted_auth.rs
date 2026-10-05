use crate::canvas::CanvasSession;
use crate::config::{hosted_store, hosted_store_result, normalize_base_url};
use crate::model::ActiveProfile;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use url::Url;
use uuid::Uuid;
const FLOW_TTL: u64 = 10 * 60;
const CODE_TTL: u64 = 5 * 60;
const ACCESS_TTL: u64 = 60 * 60;
const REFRESH_TTL: u64 = 30 * 24 * 60 * 60;
const REFRESH_REPLAY_TTL: u64 = 24 * 60 * 60;
const REFRESH_INFLIGHT_TTL: u64 = 60;
const MAX_FORM_BYTES: usize = 16 * 1024;
#[derive(Clone)]
pub struct HostedAuth {
    redis: Redis,
    cipher: XChaCha20Poly1305,
    base: String,
    default_canvas_url: String,
}
#[derive(Clone)]
struct Redis {
    client: reqwest::Client,
    url: String,
    token: String,
}
struct RotationKeys {
    grant: String,
    old_access: String,
    new_access: String,
    new_refresh: String,
    refresh_lock: String,
    used_refresh: String,
}
#[derive(Debug)]
pub struct AuthError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}
#[derive(Debug)]
pub struct WebResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    pub location: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct PendingFlow {
    client_id: String,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    resource: String,
    scope: String,
}
#[derive(Clone, Deserialize, Serialize)]
struct CanvasCredential {
    base_url: String,
    token: String,
    user: Option<String>,
    timezone: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct AuthorizationCode {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    resource: String,
    scope: String,
    credential: CanvasCredential,
}
#[derive(Deserialize, Serialize)]
struct SessionRecord {
    client_id: String,
    resource: String,
    scope: String,
    credential: CanvasCredential,
}
#[derive(Deserialize, Serialize)]
struct TokenRecord {
    schema_version: String,
    grant_id: String,
    session: SessionRecord,
    access_hash: String,
    refresh_hash: String,
}
impl HostedAuth {
    pub fn from_env() -> Result<Self, AuthError> {
        let (client, url, token) = hosted_store().map_err(|error| config_error(&error))?.ok_or_else(|| config_error("Upstash Redis is not connected"))?;
        let key = parse_hex_key(&env::var("CREDENTIAL_ENCRYPTION_KEY").map_err(|_| config_error("CREDENTIAL_ENCRYPTION_KEY is not configured"))?)?;
        let base = public_base_url()?;
        Ok(Self { redis: Redis { client, url, token }, cipher: XChaCha20Poly1305::new(Key::from_slice(&key)), default_canvas_url: env::var("CANVAS_DEFAULT_BASE_URL").unwrap_or_default(), base })
    }
    pub fn resource_metadata(&self) -> Value {
        json!({
            "resource": self.base,
            "authorization_servers": [self.base],
            "scopes_supported": ["canvas"],
            "resource_documentation": format!("{}/", self.base)
        })
    }
    pub fn authorization_metadata(&self) -> Value {
        json!({
            "issuer": self.base,
            "authorization_response_iss_parameter_supported": true,
            "authorization_endpoint": format!("{}/oauth/authorize", self.base),
            "token_endpoint": format!("{}/oauth/token", self.base),
            "revocation_endpoint": format!("{}/oauth/revoke", self.base),
            "client_id_metadata_document_supported": true,
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported": ["none"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": ["canvas"]
        })
    }
    pub fn challenge(&self) -> String {
        format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\", scope=\"canvas\"", self.base)
    }
    pub async fn authorize_get(&self, query: &str) -> WebResponse {
        let result = async {
            let form = parse_form(query)?;
            let client_id = required(&form, "client_id")?;
            let redirect_uri = required(&form, "redirect_uri")?;
            if !valid_client_id(client_id) || !valid_redirect(redirect_uri) {
                return Err(input_error("unsupported OpenAI OAuth client or callback"));
            }
            if required(&form, "response_type")? != "code" || required(&form, "code_challenge_method")? != "S256" {
                return Err(input_error("authorization code with PKCE S256 is required"));
            }
            let resource = required(&form, "resource")?;
            if resource != self.base {
                return Err(input_error("resource does not match this Canvas server"));
            }
            let scope = form.get("scope").cloned().unwrap_or_else(|| "canvas".to_string());
            if !scope.split_whitespace().any(|value| value == "canvas") {
                return Err(input_error("canvas scope is required"));
            }
            let flow_id = opaque_token();
            self.redis.set_json(&format!("canvas:oauth:flow:{flow_id}"), &PendingFlow { client_id: client_id.to_string(), redirect_uri: redirect_uri.to_string(), state: form.get("state").cloned().unwrap_or_default(), code_challenge: required(&form, "code_challenge")?.to_string(), resource: resource.to_string(), scope }, FLOW_TTL).await?;
            Ok(self.setup_page(&flow_id, &self.default_canvas_url, None))
        }
        .await;
        match result {
            Ok(response) => response,
            Err(error) => authorization_error_redirect(&self.base, query, error),
        }
    }
    pub async fn authorize_post(&self, bytes: &[u8]) -> WebResponse {
        let result = async {
            if bytes.len() > MAX_FORM_BYTES {
                return Err(input_error("setup form is too large"));
            }
            let form = parse_form(std::str::from_utf8(bytes).map_err(|_| input_error("invalid form"))?)?;
            let flow_id = required(&form, "flow_id")?;
            let flow_key = format!("canvas:oauth:flow:{flow_id}");
            let _: PendingFlow = self.redis.get_json(&flow_key).await?.ok_or_else(|| input_error("this setup link expired; return to ChatGPT and connect again"))?;
            let raw_base = required(&form, "base_url")?;
            let raw_token = required(&form, "access_token")?;
            let base_url = match normalize_base_url(raw_base) {
                Ok(value) => value,
                Err(error) => return Ok(self.setup_page(flow_id, raw_base, Some(&error.to_string()))),
            };
            if raw_token.trim().is_empty() || raw_token.len() > 4096 {
                return Ok(self.setup_page(flow_id, &base_url, Some("Enter a valid Canvas access token.")));
            }
            let session = match CanvasSession::new_public_hosted(&base_url, raw_token).await {
                Ok(value) => value,
                Err(error) => return Ok(self.setup_page(flow_id, &base_url, Some(&error.to_string()))),
            };
            let user = match session.current_user().await {
                Ok(value) => value,
                Err(_) => {
                    return Ok(self.setup_page(flow_id, &base_url, Some("Canvas rejected that URL or token. Create a new access token in Canvas and try again.")));
                }
            };
            let credential = CanvasCredential { base_url, token: raw_token.to_string(), user: user.get("name").and_then(Value::as_str).map(ToOwned::to_owned), timezone: user.get("time_zone").or_else(|| user.get("timezone")).and_then(Value::as_str).map(ToOwned::to_owned) };
            let flow: PendingFlow = self.redis.get_del(&flow_key).await?.map(|value| serde_json::from_str(&value).map_err(|_| config_error("stored authorization state is corrupt"))).transpose()?.ok_or_else(|| input_error("this setup link was already used or expired; connect again"))?;
            let code = opaque_token();
            let record = AuthorizationCode { client_id: flow.client_id, redirect_uri: flow.redirect_uri.clone(), code_challenge: flow.code_challenge, resource: flow.resource, scope: flow.scope, credential };
            let sealed = self.seal(&record)?;
            self.redis.set(&format!("canvas:oauth:code:{}", token_hash(&code)), &sealed, CODE_TTL).await?;
            authorization_success_redirect(&self.base, &flow.redirect_uri, &code, &flow.state)
        }
        .await;
        match result {
            Ok(response) => response,
            Err(error) => oauth_error(error),
        }
    }
    pub async fn token(&self, bytes: &[u8]) -> WebResponse {
        let result = async {
            if bytes.len() > MAX_FORM_BYTES {
                return Err(input_error("token request is too large"));
            }
            let form = parse_form(std::str::from_utf8(bytes).map_err(|_| input_error("invalid form"))?)?;
            match required(&form, "grant_type")? {
                "authorization_code" => {
                    let code = required(&form, "code")?;
                    let key = format!("canvas:oauth:code:{}", token_hash(code));
                    let sealed = self.redis.get_del(&key).await?.ok_or_else(|| input_error("authorization code is invalid or expired"))?;
                    let record: AuthorizationCode = self.open(&sealed)?;
                    if required(&form, "client_id")? != record.client_id || required(&form, "redirect_uri")? != record.redirect_uri || required(&form, "resource")? != record.resource {
                        return Err(input_error("authorization code binding does not match"));
                    }
                    let verifier = required(&form, "code_verifier")?;
                    let actual = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
                    if !constant_time_eq(actual.as_bytes(), record.code_challenge.as_bytes()) {
                        return Err(input_error("PKCE verification failed"));
                    }
                    self.issue_initial_tokens(SessionRecord { client_id: record.client_id, resource: record.resource, scope: record.scope, credential: record.credential }).await
                }
                "refresh_token" => {
                    let refresh = required(&form, "refresh_token")?;
                    let refresh_hash = token_hash(refresh);
                    let refresh_key = format!("canvas:oauth:refresh:{refresh_hash}");
                    let refresh_lock = format!("canvas:oauth:refresh-lock:{refresh_hash}");
                    let refresh_owner = opaque_token();
                    let Some(sealed) = self.redis.get(&refresh_key).await? else {
                        let _ = self.redis.claim_refresh(&refresh_key, &refresh_lock, "", &refresh_owner).await?;
                        if let Some(grant_id) = self.redis.get(&format!("canvas:oauth:used-refresh:{refresh_hash}")).await? {
                            self.redis.del(&format!("canvas:oauth:grant:{grant_id}")).await?;
                            return Err(invalid_grant_error("refresh token reuse detected; reconnect required"));
                        }
                        return Err(invalid_grant_error("refresh token is invalid or expired"));
                    };
                    let record = self.open_token_record(&sealed).map_err(|_| invalid_grant_error("hosted session changed; reconnect required"))?;
                    if !constant_time_eq(refresh_hash.as_bytes(), record.refresh_hash.as_bytes()) {
                        return Err(invalid_grant_error("refresh token binding does not match"));
                    }
                    if required(&form, "client_id")? != record.session.client_id || required(&form, "resource")? != record.session.resource {
                        return Err(invalid_grant_error("refresh token binding does not match"));
                    }
                    if !self.redis.claim_refresh(&refresh_key, &refresh_lock, &sealed, &refresh_owner).await? {
                        self.redis.revoke_grant(&format!("canvas:oauth:grant:{}", record.grant_id), &format!("canvas:oauth:access:{}", record.access_hash), &format!("canvas:oauth:refresh:{}", record.refresh_hash)).await?;
                        return Err(invalid_grant_error("refresh token was reused or revoked; reconnect required"));
                    }
                    let grant_id = record.grant_id.clone();
                    let access_hash = record.access_hash.clone();
                    let result = self.rotate_tokens(record, refresh_hash.clone(), refresh_owner).await;
                    if result.is_err() {
                        let _ = self.redis.revoke_grant(&format!("canvas:oauth:grant:{grant_id}"), &format!("canvas:oauth:access:{access_hash}"), &format!("canvas:oauth:refresh:{refresh_hash}")).await;
                    }
                    result
                }
                _ => Err(input_error("unsupported grant_type")),
            }
        }
        .await;
        match result {
            Ok(value) => json_web(200, value),
            Err(error) => oauth_error(error),
        }
    }
    pub async fn revoke(&self, bytes: &[u8]) -> WebResponse {
        let result = async {
            if bytes.len() > MAX_FORM_BYTES {
                return Err(input_error("revocation request is too large"));
            }
            let form = parse_form(std::str::from_utf8(bytes).map_err(|_| input_error("invalid form"))?)?;
            let token = required(&form, "token")?;
            let hash = token_hash(token);
            let sealed = match self.redis.get(&format!("canvas:oauth:access:{hash}")).await? {
                Some(record) => Some(record),
                None => self.redis.get(&format!("canvas:oauth:refresh:{hash}")).await?,
            };
            if let Some(sealed) = sealed {
                match self.open_token_record(&sealed) {
                    Ok(record) => {
                        self.redis.revoke_grant(&format!("canvas:oauth:grant:{}", record.grant_id), &format!("canvas:oauth:access:{}", record.access_hash), &format!("canvas:oauth:refresh:{}", record.refresh_hash)).await?;
                    }
                    Err(_) => {
                        self.redis.del(&format!("canvas:oauth:access:{hash}")).await?;
                        self.redis.del(&format!("canvas:oauth:refresh:{hash}")).await?;
                    }
                }
            } else if self.redis.revoke_refresh_trace(&format!("canvas:oauth:used-refresh:{hash}"), &format!("canvas:oauth:refresh-lock:{hash}")).await? {
            } else {
                self.redis.del(&format!("canvas:oauth:access:{hash}")).await?;
                self.redis.del(&format!("canvas:oauth:refresh:{hash}")).await?;
            }
            Ok(WebResponse { status: 200, content_type: "application/json", body: "{}".to_string(), location: None })
        }
        .await;
        result.unwrap_or_else(oauth_error)
    }
    pub async fn profile_for_access_token(&self, token: &str) -> Result<ActiveProfile, AuthError> {
        if token.len() > 512 {
            return Err(AuthError { status: 401, code: "invalid_token", message: "invalid access token".to_string() });
        }
        let sealed = self.redis.get(&format!("canvas:oauth:access:{}", token_hash(token))).await?.ok_or_else(|| AuthError { status: 401, code: "invalid_token", message: "access token is invalid or expired".to_string() })?;
        let record = self.open_token_record(&sealed)?;
        if !constant_time_eq(token_hash(token).as_bytes(), record.access_hash.as_bytes()) || record.session.resource != self.base || !record.session.scope.split_whitespace().any(|scope| scope == "canvas") || self.redis.get(&format!("canvas:oauth:grant:{}", record.grant_id)).await?.as_deref() != Some("active") {
            return Err(AuthError { status: 401, code: "invalid_token", message: "access token has the wrong audience or scope".to_string() });
        }
        Ok(ActiveProfile { name: "hosted".to_string(), base_url: record.session.credential.base_url, token: record.session.credential.token, user: record.session.credential.user, timezone: record.session.credential.timezone })
    }
    async fn issue_initial_tokens(&self, record: SessionRecord) -> Result<Value, AuthError> {
        let grant_id = opaque_token();
        self.issue_tokens(record, grant_id, None).await
    }
    async fn rotate_tokens(&self, record: TokenRecord, consumed_refresh_hash: String, refresh_owner: String) -> Result<Value, AuthError> {
        let old_access_hash = record.access_hash.clone();
        self.issue_tokens(record.session, record.grant_id, Some((old_access_hash, consumed_refresh_hash, refresh_owner))).await
    }
    async fn issue_tokens(&self, record: SessionRecord, grant_id: String, rotation: Option<(String, String, String)>) -> Result<Value, AuthError> {
        let access_token = opaque_token();
        let refresh_token = opaque_token();
        let scope = record.scope.clone();
        let access_hash = token_hash(&access_token);
        let refresh_hash = token_hash(&refresh_token);
        let sealed = self.seal(&TokenRecord { schema_version: "canvas.oauth-token.v2".to_string(), grant_id: grant_id.clone(), session: record, access_hash: access_hash.clone(), refresh_hash: refresh_hash.clone() })?;
        let grant_key = format!("canvas:oauth:grant:{grant_id}");
        let access_key = format!("canvas:oauth:access:{access_hash}");
        let refresh_key = format!("canvas:oauth:refresh:{refresh_hash}");
        match rotation {
            Some((old_access_hash, consumed_refresh_hash, refresh_owner)) => {
                let rotation_keys = RotationKeys { grant: grant_key.clone(), old_access: format!("canvas:oauth:access:{old_access_hash}"), new_access: access_key.clone(), new_refresh: refresh_key.clone(), refresh_lock: format!("canvas:oauth:refresh-lock:{consumed_refresh_hash}"), used_refresh: format!("canvas:oauth:used-refresh:{consumed_refresh_hash}") };
                let rotated = self.redis.rotate_token_pair(&rotation_keys, &sealed, &refresh_owner, &grant_id).await?;
                if !rotated {
                    self.redis.revoke_grant(&grant_key, &format!("canvas:oauth:access:{old_access_hash}"), &format!("canvas:oauth:refresh:{consumed_refresh_hash}")).await?;
                    return Err(invalid_grant_error("OAuth grant was revoked; reconnect required"));
                }
            }
            None => {
                self.redis.create_token_pair(&grant_key, &access_key, &refresh_key, &sealed).await?;
            }
        }
        Ok(json!({
            "access_token": access_token,
            "token_type": "Bearer",
            "expires_in": ACCESS_TTL,
            "refresh_token": refresh_token,
            "scope": scope
        }))
    }
    fn seal<T: Serialize>(&self, value: &T) -> Result<String, AuthError> {
        let plaintext = serde_json::to_vec(value).map_err(|_| config_error("could not encode credential"))?;
        let first = *Uuid::new_v4().as_bytes();
        let second = *Uuid::new_v4().as_bytes();
        let mut nonce = [0u8; 24];
        nonce[..16].copy_from_slice(&first);
        nonce[16..].copy_from_slice(&second[..8]);
        let ciphertext = self.cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: &plaintext, aad: self.base.as_bytes() }).map_err(|_| config_error("could not encrypt credential"))?;
        let mut sealed = Vec::with_capacity(nonce.len() + ciphertext.len());
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        Ok(URL_SAFE_NO_PAD.encode(sealed))
    }
    fn open<T: DeserializeOwned>(&self, sealed: &str) -> Result<T, AuthError> {
        let bytes = URL_SAFE_NO_PAD.decode(sealed).map_err(|_| config_error("stored credential is corrupt"))?;
        if bytes.len() < 40 {
            return Err(config_error("stored credential is corrupt"));
        }
        let plaintext = self.cipher.decrypt(XNonce::from_slice(&bytes[..24]), Payload { msg: &bytes[24..], aad: self.base.as_bytes() }).map_err(|_| config_error("stored credential cannot be decrypted"))?;
        serde_json::from_slice(&plaintext).map_err(|_| config_error("stored credential is corrupt"))
    }
    fn open_token_record(&self, sealed: &str) -> Result<TokenRecord, AuthError> {
        let record: TokenRecord = self.open(sealed)?;
        if record.schema_version != "canvas.oauth-token.v2" {
            return Err(config_error("stored OAuth grant needs reconnection"));
        }
        Ok(record)
    }
    fn setup_page(&self, flow_id: &str, base_url: &str, error: Option<&str>) -> WebResponse {
        let error = error.map(|message| format!("<p class=error>{}</p>", escape_html(message))).unwrap_or_default();
        WebResponse {
            status: 200,
            content_type: "text/html; charset=utf-8",
            location: None,
            body: format!(
                r#"<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Connect Canvas for Agents</title><style>:root{{color-scheme:light dark;font:16px system-ui,sans-serif}}body{{margin:0;display:grid;min-height:100vh;place-items:center;background:#111;color:#eee}}main{{width:min(440px,calc(100% - 40px));padding:28px;border:1px solid #444;border-radius:16px;background:#1b1b1b}}h1{{font-size:24px;margin:0 0 8px}}p{{color:#bbb;line-height:1.45}}label{{display:block;margin:18px 0 6px;font-weight:650}}input{{box-sizing:border-box;width:100%;padding:12px;border:1px solid #555;border-radius:9px;background:#111;color:#fff;font:inherit}}button{{width:100%;margin-top:22px;padding:12px;border:0;border-radius:9px;background:#e13b2d;color:#fff;font:700 16px system-ui;cursor:pointer}}small{{display:block;margin-top:16px;color:#999;line-height:1.4}}.error{{padding:10px;border-radius:8px;background:#4a1717;color:#ffd3d3}}</style><main><h1>Connect Canvas for Agents</h1><p>Enter the same Canvas address and personal access token used by the local app. The token is verified directly with Canvas, encrypted, and never shown to ChatGPT.</p>{error}<form method=post action="/oauth/authorize" autocomplete=off><input type=hidden name=flow_id value="{}"><label for=base_url>Canvas URL</label><input id=base_url name=base_url type=url required placeholder="https://your-school.instructure.com" value="{}" spellcheck=false><label for=access_token>Canvas API token</label><input id=access_token name=access_token type=password required autocomplete=new-password placeholder="Paste token here"><button type=submit>Connect Canvas</button></form><small>Do not paste this token into a chat. You can revoke it from Canvas at any time.</small></main></html>"#,
                escape_html(flow_id),
                escape_html(base_url)
            ),
        }
    }
}
impl Redis {
    async fn command(&self, command: Value) -> Result<Value, AuthError> {
        let response = self.client.post(&self.url).bearer_auth(&self.token).json(&command).send().await.map_err(|_| config_error("credential store is unavailable"))?;
        hosted_store_result(response).await.map_err(|error| config_error(&error))
    }
    async fn set(&self, key: &str, value: &str, ttl: u64) -> Result<(), AuthError> {
        let result = self.command(json!(["SET", key, value, "EX", ttl])).await?;
        if result.as_str() != Some("OK") {
            return Err(config_error("credential store did not confirm the write"));
        }
        Ok(())
    }
    async fn create_token_pair(&self, grant_key: &str, access_key: &str, refresh_key: &str, value: &str) -> Result<(), AuthError> {
        let script = "redis.call('SET',KEYS[1],'active','EX',ARGV[2]); redis.call('SET',KEYS[2],ARGV[1],'EX',ARGV[3]); redis.call('SET',KEYS[3],ARGV[1],'EX',ARGV[2]); return 'OK'";
        let result = self.command(json!(["EVAL", script, 3, grant_key, access_key, refresh_key, value, REFRESH_TTL, ACCESS_TTL])).await?;
        if result.as_str() != Some("OK") {
            return Err(config_error("credential store did not confirm the token grant"));
        }
        Ok(())
    }
    async fn rotate_token_pair(&self, keys: &RotationKeys, value: &str, refresh_owner: &str, grant_id: &str) -> Result<bool, AuthError> {
        let script = "if redis.call('GET',KEYS[1]) ~= 'active' or redis.call('GET',KEYS[5]) ~= ARGV[4] then return 0 end; redis.call('SET',KEYS[6],ARGV[5],'EX',ARGV[6]); redis.call('DEL',KEYS[5],KEYS[2]); redis.call('SET',KEYS[3],ARGV[1],'EX',ARGV[2]); redis.call('SET',KEYS[4],ARGV[1],'EX',ARGV[3]); redis.call('EXPIRE',KEYS[1],ARGV[3]); return 1";
        let result = self.command(json!(["EVAL", script, 6, keys.grant, keys.old_access, keys.new_access, keys.new_refresh, keys.refresh_lock, keys.used_refresh, value, ACCESS_TTL, REFRESH_TTL, refresh_owner, grant_id, REFRESH_REPLAY_TTL])).await?;
        match result.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(config_error("credential store did not confirm the token rotation")),
        }
    }
    async fn claim_refresh(&self, refresh_key: &str, refresh_lock_key: &str, expected: &str, owner: &str) -> Result<bool, AuthError> {
        let script = "local value=redis.call('GET',KEYS[1]); if not value or value~=ARGV[1] then if redis.call('EXISTS',KEYS[2])==1 then redis.call('SET',KEYS[2],'blocked','EX',ARGV[3]) end; return 0 end; redis.call('SET',KEYS[2],ARGV[2],'EX',ARGV[3]); redis.call('DEL',KEYS[1]); return 1";
        let result = self.command(json!(["EVAL", script, 2, refresh_key, refresh_lock_key, expected, owner, REFRESH_INFLIGHT_TTL])).await?;
        match result.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(config_error("credential store did not confirm the refresh claim")),
        }
    }
    async fn revoke_refresh_trace(&self, used_refresh_key: &str, refresh_lock_key: &str) -> Result<bool, AuthError> {
        let script = "local grant=redis.call('GET',KEYS[1]); if grant then redis.call('DEL',ARGV[1]..grant); return 1 end; if redis.call('EXISTS',KEYS[2])==1 then redis.call('SET',KEYS[2],'blocked','EX',ARGV[2]); return 1 end; return 0";
        let result = self.command(json!(["EVAL", script, 2, used_refresh_key, refresh_lock_key, "canvas:oauth:grant:", REFRESH_INFLIGHT_TTL])).await?;
        match result.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(config_error("credential store did not confirm refresh revocation")),
        }
    }
    async fn revoke_grant(&self, grant_key: &str, access_key: &str, refresh_key: &str) -> Result<(), AuthError> {
        let script = "redis.call('DEL',KEYS[1],KEYS[2],KEYS[3]); return 1";
        let result = self.command(json!(["EVAL", script, 3, grant_key, access_key, refresh_key])).await?;
        if result.as_i64() != Some(1) {
            return Err(config_error("credential store did not confirm grant revocation"));
        }
        Ok(())
    }
    async fn set_json<T: Serialize>(&self, key: &str, value: &T, ttl: u64) -> Result<(), AuthError> {
        let value = serde_json::to_string(value).map_err(|_| config_error("could not encode authorization state"))?;
        self.set(key, &value, ttl).await
    }
    async fn get(&self, key: &str) -> Result<Option<String>, AuthError> {
        Ok(self.command(json!(["GET", key])).await?.as_str().map(ToOwned::to_owned))
    }
    async fn get_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, AuthError> {
        self.get(key).await?.map(|value| serde_json::from_str(&value).map_err(|_| config_error("stored authorization state is corrupt"))).transpose()
    }
    async fn get_del(&self, key: &str) -> Result<Option<String>, AuthError> {
        Ok(self.command(json!(["GETDEL", key])).await?.as_str().map(ToOwned::to_owned))
    }
    async fn del(&self, key: &str) -> Result<(), AuthError> {
        self.command(json!(["DEL", key])).await?;
        Ok(())
    }
}
fn parse_form(raw: &str) -> Result<BTreeMap<String, String>, AuthError> {
    let mut values = BTreeMap::new();
    for (name, value) in url::form_urlencoded::parse(raw.as_bytes()) {
        if values.len() >= 32 || name.len() > 64 || value.len() > 8192 || values.insert(name.into_owned(), value.into_owned()).is_some() {
            return Err(input_error("invalid duplicate or oversized form field"));
        }
    }
    Ok(values)
}
fn required<'a>(form: &'a BTreeMap<String, String>, name: &str) -> Result<&'a str, AuthError> {
    form.get(name).filter(|value| !value.is_empty()).map(String::as_str).ok_or_else(|| input_error(&format!("{name} is required")))
}
fn valid_redirect(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    let path = url.path();
    let callback = path.strip_prefix("/connector/oauth/").is_some_and(|id| !id.is_empty() && !id.contains('/') && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')));
    url.scheme() == "https" && url.host_str() == Some("chatgpt.com") && url.port().is_none() && url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none() && (path == "/connector_platform_oauth_redirect" || callback)
}
fn valid_client_id(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https" && url.host_str() == Some("chatgpt.com") && url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none() && (url.path() == "/oauth/client.json" || (url.path().starts_with("/oauth/") && url.path().ends_with("/client.json")))
}
fn public_base_url() -> Result<String, AuthError> {
    let raw = env::var("PUBLIC_BASE_URL").or_else(|_| env::var("VERCEL_PROJECT_PRODUCTION_URL").map(|host| format!("https://{host}"))).map_err(|_| config_error("PUBLIC_BASE_URL is not configured"))?;
    let mut url = Url::parse(raw.trim()).map_err(|_| config_error("PUBLIC_BASE_URL is invalid"))?;
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(config_error("PUBLIC_BASE_URL must be a public HTTPS origin"));
    }
    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string().trim_end_matches('/').to_string())
}
fn parse_hex_key(raw: &str) -> Result<[u8; 32], AuthError> {
    let raw = raw.trim();
    if raw.len() != 64 {
        return Err(config_error("CREDENTIAL_ENCRYPTION_KEY must be 64 hexadecimal characters"));
    }
    let mut key = [0u8; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16).map_err(|_| config_error("CREDENTIAL_ENCRYPTION_KEY must be hexadecimal"))?;
    }
    Ok(key)
}
fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}
fn opaque_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= usize::from(left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0));
    }
    difference == 0
}
fn escape_html(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| match character {
            '&' => "&amp;".chars().collect::<Vec<_>>(),
            '<' => "&lt;".chars().collect(),
            '>' => "&gt;".chars().collect(),
            '"' => "&quot;".chars().collect(),
            '\'' => "&#39;".chars().collect(),
            _ => vec![character],
        })
        .collect()
}
fn config_error(message: &str) -> AuthError {
    AuthError { status: 503, code: "server_error", message: message.to_string() }
}
fn input_error(message: &str) -> AuthError {
    AuthError { status: 400, code: "invalid_request", message: message.to_string() }
}
fn invalid_grant_error(message: &str) -> AuthError {
    AuthError { status: 400, code: "invalid_grant", message: message.to_string() }
}
fn json_web(status: u16, value: Value) -> WebResponse {
    WebResponse { status, content_type: "application/json", body: value.to_string(), location: None }
}
fn redirect_web(location: String) -> WebResponse {
    WebResponse { status: 302, content_type: "text/plain; charset=utf-8", body: "Continue in ChatGPT".to_string(), location: Some(location) }
}
fn authorization_success_redirect(issuer: &str, redirect_uri: &str, code: &str, state: &str) -> Result<WebResponse, AuthError> {
    let mut redirect = Url::parse(redirect_uri).map_err(|_| input_error("invalid redirect"))?;
    redirect.query_pairs_mut().append_pair("code", code);
    if !state.is_empty() {
        redirect.query_pairs_mut().append_pair("state", state);
    }
    redirect.query_pairs_mut().append_pair("iss", issuer);
    Ok(redirect_web(redirect.to_string()))
}
fn authorization_error_redirect(issuer: &str, query: &str, error: AuthError) -> WebResponse {
    let Ok(form) = parse_form(query) else {
        return oauth_error(error);
    };
    let Some(redirect_uri) = form.get("redirect_uri") else {
        return oauth_error(error);
    };
    if !valid_redirect(redirect_uri) {
        return oauth_error(error);
    }
    let Ok(mut redirect) = Url::parse(redirect_uri) else {
        return oauth_error(error);
    };
    redirect.query_pairs_mut().append_pair("error", error.code).append_pair("error_description", &error.message);
    if let Some(state) = form.get("state") {
        redirect.query_pairs_mut().append_pair("state", state);
    }
    redirect.query_pairs_mut().append_pair("iss", issuer);
    redirect_web(redirect.to_string())
}
fn oauth_error(error: AuthError) -> WebResponse {
    json_web(error.status, json!({"error":error.code,"error_description":error.message}))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn test_auth() -> HostedAuth {
        HostedAuth { redis: Redis { client: reqwest::Client::new(), url: "https://redis.invalid".into(), token: "unused".into() }, cipher: XChaCha20Poly1305::new(Key::from_slice(&[7_u8; 32])), base: "https://canvas-agent.example".into(), default_canvas_url: String::new() }
    }
    fn session() -> SessionRecord {
        SessionRecord { client_id: "https://chatgpt.com/oauth/client.json".into(), resource: "https://canvas-agent.example".into(), scope: "canvas".into(), credential: CanvasCredential { base_url: "https://school.instructure.com".into(), token: "canvas-secret".into(), user: Some("student".into()), timezone: Some("America/Chicago".into()) } }
    }
    #[test]
    fn token_record_binds_access_and_refresh_siblings() {
        let auth = test_auth();
        let record = TokenRecord { schema_version: "canvas.oauth-token.v2".into(), grant_id: "grant".into(), session: session(), access_hash: token_hash("access"), refresh_hash: token_hash("refresh") };
        let sealed = auth.seal(&record).unwrap();
        let opened = auth.open_token_record(&sealed).unwrap();
        assert_eq!(opened.access_hash, token_hash("access"));
        assert_eq!(opened.refresh_hash, token_hash("refresh"));
        assert_eq!(opened.session.credential.token, "canvas-secret");
    }
    #[test]
    fn legacy_unbound_session_requires_reconnection() {
        let auth = test_auth();
        let sealed = auth.seal(&session()).unwrap();
        assert!(auth.open_token_record(&sealed).is_err());
    }
    #[test]
    fn form_parser_rejects_field_floods() {
        let form = (0..33).map(|index| format!("field{index}=value")).collect::<Vec<_>>().join("&");
        assert!(parse_form(&form).is_err());
    }
    #[test]
    fn redirect_is_limited_to_exact_chatgpt_callbacks() {
        assert!(valid_redirect("https://chatgpt.com/connector_platform_oauth_redirect"));
        assert!(valid_redirect("https://chatgpt.com/connector/oauth/callback_123"));
        assert!(!valid_redirect("https://evil.example/callback"));
        assert!(!valid_redirect("https://chatgpt.com/callback"));
        assert!(!valid_redirect("https://chatgpt.com/connector/oauth/callback/extra"));
        assert!(!valid_redirect("https://chatgpt.com/connector_platform_oauth_redirect?next=evil"));
        assert!(!valid_redirect("https://chatgpt.com:444/connector_platform_oauth_redirect"));
        assert!(!valid_redirect("https://www.chatgpt.com/connector_platform_oauth_redirect"));
    }
    #[test]
    fn client_id_is_limited_to_chatgpt_cimd() {
        assert!(valid_client_id("https://chatgpt.com/oauth/client.json"));
        assert!(valid_client_id("https://chatgpt.com/oauth/callback-123/client.json"));
        assert!(!valid_client_id("https://evil.example/oauth/client.json"));
    }
    #[test]
    fn key_requires_32_hex_bytes() {
        assert!(parse_hex_key(&"ab".repeat(32)).is_ok());
        assert!(parse_hex_key("short").is_err());
    }
    #[test]
    fn html_escapes_form_values() {
        assert_eq!(escape_html("<x a='b'>&\""), "&lt;x a=&#39;b&#39;&gt;&amp;&quot;");
    }
    #[test]
    fn authorization_redirect_identifies_issuer() {
        let base = "https://canvas.example";
        let response = authorization_success_redirect(base, "https://chatgpt.com/connector/oauth/test", "code", "state").unwrap();
        assert_eq!(response.status, 302);
        let redirect = Url::parse(response.location.as_deref().unwrap()).unwrap();
        let pairs = redirect.query_pairs().collect::<BTreeMap<_, _>>();
        assert_eq!(pairs.get("iss").map(|value| value.as_ref()), Some(base));
    }
    #[test]
    fn authorization_errors_identify_issuer_and_preserve_state() {
        let query = "redirect_uri=https%3A%2F%2Fchatgpt.com%2Fconnector%2Foauth%2Ftest&state=keep";
        let response = authorization_error_redirect("https://canvas.example", query, input_error("bad request"));
        let redirect = Url::parse(response.location.as_deref().unwrap()).unwrap();
        let pairs = redirect.query_pairs().collect::<BTreeMap<_, _>>();
        assert_eq!(pairs.get("state").map(|value| value.as_ref()), Some("keep"));
        assert_eq!(pairs.get("iss").map(|value| value.as_ref()), Some("https://canvas.example"));
    }
}
