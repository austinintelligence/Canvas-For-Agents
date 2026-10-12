use crate::app::AppError;
use crate::canvas::{CanvasSession, is_public_ip};
use crate::config::{hosted_store, hosted_store_result, normalize_base_url};
use crate::model::ActiveProfile;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::{Host, Url};
use uuid::Uuid;
const FLOW_TTL: u64 = 10 * 60;
const FLOW_MAX_ATTEMPTS: i64 = 5;
const CODE_TTL: u64 = 5 * 60;
const ACCESS_TTL: u64 = 60 * 60;
const REFRESH_TTL: u64 = 30 * 24 * 60 * 60;
const REFRESH_REPLAY_TTL: u64 = 24 * 60 * 60;
const REFRESH_INFLIGHT_TTL: u64 = 60;
const CLIENT_TTL: u64 = 90 * 24 * 60 * 60;
/// A registration that is never used to start an authorization expires after a day, so abandoned or
/// abusive registrations cannot accumulate; first use slides it to `CLIENT_TTL`.
const PROVISIONAL_CLIENT_TTL: u64 = 24 * 60 * 60;
const AUTHORIZE_WINDOW: u64 = 60 * 60;
const AUTHORIZE_PER_CALLER: i64 = 120;
const METADATA_DNS_TIMEOUT: Duration = Duration::from_secs(3);
const REGISTRATION_WINDOW: u64 = 60 * 60;
const REGISTRATIONS_PER_CALLER: u64 = 20;
const REGISTRATIONS_GLOBAL: u64 = 500;
const MAX_FORM_BYTES: usize = 16 * 1024;
const MAX_REGISTRATION_BYTES: usize = 16 * 1024;
const MAX_REDIRECT_URIS: usize = 10;
const MAX_REDIRECT_URI_BYTES: usize = 1024;
const MAX_CLIENT_NAME_CHARS: usize = 80;
const MAX_METADATA_DOCUMENT_BYTES: usize = 64 * 1024;
const METADATA_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const METADATA_FETCH_TIMEOUT: Duration = Duration::from_secs(5);
const UNAVAILABLE_RETRY_SECONDS: u64 = 5;
const REGISTERED_CLIENT_PREFIX: &str = "cfa_";
const TOKEN_SCHEMA: &str = "canvas.oauth-token.v2";
const CLIENT_SCHEMA: &str = "canvas.oauth-client.v1";
const GRANT_PREFIX: &str = "canvas:oauth:grant:";
const EXPIRED_FLOW: &str = "this setup link expired or was already used; return to your app and connect again";
/// Schemes that can execute, read local data, or leave the browser in surprising ways. `http`/`https` are handled separately.
const DENIED_REDIRECT_SCHEMES: &[&str] = &["javascript", "data", "file", "vbscript", "about", "blob", "ws", "wss", "ftp", "filesystem", "view-source", "mailto", "tel", "sms"];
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
impl AuthError {
    /// Only a definitively invalid, expired, or revoked token should make a client discard it and
    /// re-authorize. Store outages and server faults are transient (503) and must not.
    pub fn requires_reauthorization(&self) -> bool {
        self.status == 401
    }
}
#[derive(Debug)]
pub struct WebResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    pub location: Option<String>,
    /// Extra CSP `form-action` sources for this page: the validated redirect origin of its flow.
    pub form_action: Option<String>,
    pub retry_after: Option<u64>,
}
/// How the client of an authorization flow was identified.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ClientKind {
    /// Allowlisted ChatGPT client metadata document. Flows stored before other clients existed were all ChatGPT.
    #[default]
    Chatgpt,
    /// RFC 7591 dynamic registration (self-asserted, unverified name).
    Registered,
    /// Client ID Metadata Document fetched from the HTTPS client_id URL.
    Metadata,
}
#[derive(Deserialize, Serialize)]
struct PendingFlow {
    client_id: String,
    redirect_uri: String,
    state: String,
    code_challenge: String,
    resource: String,
    scope: String,
    #[serde(default)]
    client_name: Option<String>,
    #[serde(default)]
    client_kind: ClientKind,
}
struct ResolvedClient {
    client_id: String,
    redirect_uri: String,
    name: Option<String>,
    kind: ClientKind,
}
#[derive(Deserialize, Serialize)]
struct RegisteredClient {
    schema_version: String,
    client_id: String,
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    issued_at: u64,
}
#[derive(Debug)]
struct ClientRegistration {
    client_name: Option<String>,
    redirect_uris: Vec<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RedirectKind {
    Https,
    Loopback,
    AppScheme,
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
    /// RFC 9728 metadata. `resource` is the MCP endpoint URL users enter (RFC 9728 §3.3 requires it to
    /// equal the URL the client called). Grants stay bound internally to the base URL, which both
    /// accepted resource indicators normalize to, so grants issued before this change remain valid.
    pub fn resource_metadata(&self) -> Value {
        json!({
            "resource": format!("{}/mcp", self.base),
            "authorization_servers": [self.base],
            "scopes_supported": ["canvas"],
            "bearer_methods_supported": ["header"],
            "resource_name": "Canvas for Agents",
            "resource_documentation": format!("{}/", self.base)
        })
    }
    pub fn authorization_metadata(&self) -> Value {
        json!({
            "issuer": self.base,
            "authorization_response_iss_parameter_supported": true,
            "authorization_endpoint": format!("{}/oauth/authorize", self.base),
            "token_endpoint": format!("{}/oauth/token", self.base),
            "registration_endpoint": format!("{}/oauth/register", self.base),
            "revocation_endpoint": format!("{}/oauth/revoke", self.base),
            "client_id_metadata_document_supported": true,
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported": ["none"],
            "revocation_endpoint_auth_methods_supported": ["none"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": ["canvas"]
        })
    }
    pub fn challenge(&self) -> String {
        format!("Bearer resource_metadata=\"{}\", scope=\"canvas\"", self.resource_metadata_url())
    }
    /// RFC 6750 §3.1 challenge for a presented token that cannot be used; clients drop it and re-authorize.
    pub fn invalid_token_challenge(&self, description: &str) -> String {
        let description = description.chars().filter(|character| character.is_ascii() && !character.is_ascii_control() && !matches!(character, '"' | '\\')).collect::<String>();
        format!("Bearer error=\"invalid_token\", error_description=\"{description}\", resource_metadata=\"{}\", scope=\"canvas\"", self.resource_metadata_url())
    }
    /// RFC 9728 §3.1 location for the `/mcp` resource (the root well-known path serves the same document).
    fn resource_metadata_url(&self) -> String {
        format!("{}/.well-known/oauth-protected-resource/mcp", self.base)
    }
    pub async fn authorize_get(&self, query: &str, caller: Option<&str>) -> WebResponse {
        let form = match parse_form(query) {
            Ok(form) => form,
            Err(error) => return error_page(error),
        };
        // Each authorize request can store a flow and fetch a metadata document; bound it per caller.
        match self.redis.count_attempt(&format!("canvas:oauth:authorize-rate:{}", token_hash(&caller_bucket(caller))), AUTHORIZE_WINDOW).await {
            Ok(count) if count > AUTHORIZE_PER_CALLER => return error_page(AuthError { status: 429, code: "temporarily_unavailable", message: "too many authorization attempts; try again later".to_string() }),
            Ok(_) => {}
            Err(error) => return error_page(error),
        }
        // Until the client and its redirect are verified, errors stay on this server (RFC 6749 §4.1.2.1).
        let client = match self.resolve_client(&form).await {
            Ok(client) => client,
            Err(error) => return error_page(error),
        };
        let state = form.get("state").cloned().unwrap_or_default();
        let kind = client.kind;
        match self.begin_flow(&form, client).await {
            Ok(response) => response,
            // Self-registered and metadata-document redirects are chosen by whoever registered them, so an
            // automatic error redirect would make this server an open redirector. Show the error here.
            Err((_, error)) if kind != ClientKind::Chatgpt => error_page(error),
            Err((redirect_uri, error)) => authorization_error_redirect(&self.base, &redirect_uri, &state, error),
        }
    }
    async fn begin_flow(&self, form: &BTreeMap<String, String>, client: ResolvedClient) -> Result<WebResponse, (String, AuthError)> {
        let fail = |error: AuthError| (client.redirect_uri.clone(), error);
        if required(form, "response_type").map_err(fail)? != "code" {
            return Err(fail(AuthError { status: 400, code: "unsupported_response_type", message: "only the authorization code flow is supported".to_string() }));
        }
        let code_challenge = required(form, "code_challenge").map_err(fail)?;
        if form.get("code_challenge_method").map(String::as_str) != Some("S256") || !valid_code_challenge(code_challenge) {
            return Err(fail(input_error("authorization code with PKCE S256 is required")));
        }
        let resource = match form.get("resource") {
            None => self.base.clone(),
            Some(raw) => self.canonical_resource(raw).ok_or_else(|| fail(AuthError { status: 400, code: "invalid_target", message: "resource does not match this Canvas server".to_string() }))?,
        };
        let scope = form.get("scope").filter(|scope| !scope.trim().is_empty()).cloned().unwrap_or_else(|| "canvas".to_string());
        if !scope.split_whitespace().any(|value| value == "canvas") {
            return Err(fail(AuthError { status: 400, code: "invalid_scope", message: "canvas scope is required".to_string() }));
        }
        let flow = PendingFlow { client_id: client.client_id.clone(), redirect_uri: client.redirect_uri.clone(), state: form.get("state").cloned().unwrap_or_default(), code_challenge: code_challenge.to_string(), resource, scope, client_name: client.name.clone(), client_kind: client.kind };
        let flow_id = opaque_token();
        self.redis.set_json(&flow_key(&flow_id), &flow, FLOW_TTL).await.map_err(fail)?;
        Ok(self.setup_page(&flow_id, &self.default_canvas_url, None, &flow))
    }
    /// Identify the client and verify the exact redirect it asked for: the allowlisted ChatGPT
    /// metadata document, a dynamically registered public client, or a fetched Client ID Metadata Document.
    async fn resolve_client(&self, form: &BTreeMap<String, String>) -> Result<ResolvedClient, AuthError> {
        let client_id = required(form, "client_id")?;
        let redirect_uri = required(form, "redirect_uri")?;
        if client_id.len() > MAX_REDIRECT_URI_BYTES {
            return Err(client_error("client_id is too long"));
        }
        classify_redirect_uri(redirect_uri).map_err(input_error)?;
        let resolved = |name: Option<String>, kind| ResolvedClient { client_id: client_id.to_string(), redirect_uri: redirect_uri.to_string(), name, kind };
        if valid_client_id(client_id) {
            if !valid_redirect(redirect_uri) {
                return Err(input_error("redirect_uri is not an allowed callback for this client"));
            }
            return Ok(resolved(Some("ChatGPT".to_string()), ClientKind::Chatgpt));
        }
        if is_registered_client_id(client_id) {
            let registration = self.load_registration(client_id).await?.ok_or_else(|| client_error("this client registration is unknown or expired; reconnect from your app so it can register again"))?;
            if !registration.redirect_uris.iter().any(|registered| redirect_matches(registered, redirect_uri)) {
                return Err(input_error("redirect_uri does not match this client's registration"));
            }
            return Ok(resolved(registration.client_name, ClientKind::Registered));
        }
        if let Some(document_url) = metadata_document_url(client_id) {
            let document = fetch_client_metadata(&document_url).await?;
            let name = validate_metadata_document(client_id, &document, redirect_uri)?;
            return Ok(resolved(name, ClientKind::Metadata));
        }
        Err(client_error("unknown client_id; register the client or use an HTTPS client metadata document"))
    }
    async fn load_registration(&self, client_id: &str) -> Result<Option<RegisteredClient>, AuthError> {
        let Some(sealed) = self.redis.get_and_touch(&client_key(client_id), CLIENT_TTL).await? else {
            return Ok(None);
        };
        let record: RegisteredClient = self.open(&sealed).map_err(|_| client_error("this client registration is no longer valid; reconnect from your app"))?;
        if record.schema_version != CLIENT_SCHEMA || record.client_id != client_id {
            return Err(client_error("this client registration is no longer valid; reconnect from your app"));
        }
        Ok(Some(record))
    }
    /// RFC 7591 dynamic registration for public clients only (no secret; PKCE is the proof).
    pub async fn register(&self, bytes: &[u8], caller: Option<&str>) -> WebResponse {
        let result = async {
            if bytes.len() > MAX_REGISTRATION_BYTES {
                return Err(metadata_error("registration request is too large"));
            }
            let value: Value = serde_json::from_slice(bytes).map_err(|_| metadata_error("registration must be a JSON object"))?;
            let registration = validate_registration(&value)?;
            let caller = token_hash(&caller_bucket(caller));
            if !self.redis.registration_allowed(&format!("canvas:oauth:register-rate:{caller}"), "canvas:oauth:register-rate:global").await? {
                return Err(AuthError { status: 429, code: "temporarily_unavailable", message: "too many client registrations; try again later".to_string() });
            }
            let client_id = format!("{REGISTERED_CLIENT_PREFIX}{}", opaque_token());
            let issued_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            let record = RegisteredClient { schema_version: CLIENT_SCHEMA.to_string(), client_id: client_id.clone(), client_name: registration.client_name.clone(), redirect_uris: registration.redirect_uris.clone(), issued_at };
            self.redis.set(&client_key(&client_id), &self.seal(&record)?, PROVISIONAL_CLIENT_TTL).await?;
            let mut response = json!({
                "client_id": client_id,
                "client_id_issued_at": issued_at,
                "redirect_uris": registration.redirect_uris,
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "scope": "canvas"
            });
            if let Some(name) = registration.client_name {
                response["client_name"] = Value::String(name);
            }
            Ok(response)
        }
        .await;
        match result {
            Ok(value) => json_web(201, value),
            Err(error) => oauth_error(error),
        }
    }
    pub async fn authorize_post(&self, bytes: &[u8]) -> WebResponse {
        let result = async {
            if bytes.len() > MAX_FORM_BYTES {
                return Err(input_error("setup form is too large"));
            }
            let form = parse_form(std::str::from_utf8(bytes).map_err(|_| input_error("invalid form"))?)?;
            let flow_id = required(&form, "flow_id")?;
            if !is_opaque_token(flow_id) {
                return Err(input_error(EXPIRED_FLOW));
            }
            let flow_key = flow_key(flow_id);
            let pending: PendingFlow = self.redis.get_json(&flow_key).await?.ok_or_else(|| input_error(EXPIRED_FLOW))?;
            // Each attempt makes an authenticated request to Canvas; bound guessing per flow.
            if self.redis.count_attempt(&format!("canvas:oauth:flow-attempts:{flow_id}"), FLOW_TTL).await? > FLOW_MAX_ATTEMPTS {
                self.redis.del(&flow_key).await?;
                return Ok(authorization_error_redirect(&self.base, &pending.redirect_uri, &pending.state, AuthError { status: 400, code: "access_denied", message: "too many Canvas connection attempts; start connecting again".to_string() }));
            }
            let raw_base = required(&form, "base_url")?;
            let raw_token = required(&form, "access_token")?;
            let base_url = match normalize_base_url(raw_base) {
                Ok(value) => value,
                Err(error) => return Ok(self.setup_page(flow_id, raw_base, Some(&error.to_string()), &pending)),
            };
            if raw_token.trim().is_empty() || raw_token.len() > 4096 {
                return Ok(self.setup_page(flow_id, &base_url, Some("Enter a valid Canvas access token."), &pending));
            }
            let session = match CanvasSession::new_public_hosted(&base_url, raw_token).await {
                Ok(value) => value,
                Err(error) => return Ok(self.setup_page(flow_id, &base_url, Some(&error.to_string()), &pending)),
            };
            let user = match session.current_user().await {
                Ok(value) => value,
                Err(_) => {
                    return Ok(self.setup_page(flow_id, &base_url, Some("Canvas rejected that URL or token. Create a new access token in Canvas and try again."), &pending));
                }
            };
            let credential = CanvasCredential { base_url, token: raw_token.to_string(), user: user.get("name").and_then(Value::as_str).map(ToOwned::to_owned), timezone: user.get("time_zone").or_else(|| user.get("timezone")).and_then(Value::as_str).map(ToOwned::to_owned) };
            let flow: PendingFlow = self.redis.get_del(&flow_key).await?.map(|value| serde_json::from_str(&value).map_err(|_| config_error("stored authorization state is corrupt"))).transpose()?.ok_or_else(|| input_error(EXPIRED_FLOW))?;
            let code = opaque_token();
            let record = AuthorizationCode { client_id: flow.client_id, redirect_uri: flow.redirect_uri.clone(), code_challenge: flow.code_challenge, resource: flow.resource, scope: flow.scope, credential };
            let sealed = self.seal(&record)?;
            self.redis.set(&format!("canvas:oauth:code:{}", token_hash(&code)), &sealed, CODE_TTL).await?;
            authorization_success_redirect(&self.base, &flow.redirect_uri, &code, &flow.state)
        }
        .await;
        match result {
            Ok(response) => response,
            Err(error) => error_page(error),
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
                    if required(&form, "client_id")? != record.client_id || required(&form, "redirect_uri")? != record.redirect_uri || !self.resource_matches(form.get("resource"), &record.resource) {
                        return Err(input_error("authorization code binding does not match"));
                    }
                    let verifier = required(&form, "code_verifier")?;
                    if !(43..=128).contains(&verifier.len()) {
                        return Err(input_error("code_verifier must be 43 to 128 characters (RFC 7636)"));
                    }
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
                            self.redis.del(&format!("{GRANT_PREFIX}{grant_id}")).await?;
                            return Err(invalid_grant_error("refresh token reuse detected; reconnect required"));
                        }
                        return Err(invalid_grant_error("refresh token is invalid or expired"));
                    };
                    let record = self.open_token_record(&sealed).map_err(|_| invalid_grant_error("hosted session changed; reconnect required"))?;
                    if !constant_time_eq(refresh_hash.as_bytes(), record.refresh_hash.as_bytes()) {
                        return Err(invalid_grant_error("refresh token binding does not match"));
                    }
                    if required(&form, "client_id")? != record.session.client_id || !self.resource_matches(form.get("resource"), &record.session.resource) {
                        return Err(invalid_grant_error("refresh token binding does not match"));
                    }
                    if !self.redis.claim_refresh(&refresh_key, &refresh_lock, &sealed, &refresh_owner).await? {
                        self.redis.revoke_grant(&format!("{GRANT_PREFIX}{}", record.grant_id), &format!("canvas:oauth:access:{}", record.access_hash), &format!("canvas:oauth:refresh:{}", record.refresh_hash)).await?;
                        return Err(invalid_grant_error("refresh token was reused or revoked; reconnect required"));
                    }
                    let grant_id = record.grant_id.clone();
                    let access_hash = record.access_hash.clone();
                    let result = self.rotate_tokens(record, refresh_hash.clone(), refresh_owner).await;
                    if result.is_err() {
                        let _ = self.redis.revoke_grant(&format!("{GRANT_PREFIX}{grant_id}"), &format!("canvas:oauth:access:{access_hash}"), &format!("canvas:oauth:refresh:{refresh_hash}")).await;
                    }
                    result
                }
                _ => Err(AuthError { status: 400, code: "unsupported_grant_type", message: "unsupported grant_type".to_string() }),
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
                        self.redis.revoke_grant(&format!("{GRANT_PREFIX}{}", record.grant_id), &format!("canvas:oauth:access:{}", record.access_hash), &format!("canvas:oauth:refresh:{}", record.refresh_hash)).await?;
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
            Ok(json_web(200, json!({})))
        }
        .await;
        result.unwrap_or_else(oauth_error)
    }
    /// Resolve a presented access token. `401 invalid_token` means the token can never work again
    /// (unknown, expired, revoked, wrong audience, or undecryptable); store failures are `503` so
    /// clients keep their tokens through an outage instead of forcing the user to reconnect.
    pub async fn profile_for_access_token(&self, token: &str) -> Result<ActiveProfile, AuthError> {
        if token.is_empty() || token.len() > 512 {
            return Err(invalid_token("invalid access token"));
        }
        let hash = token_hash(token);
        let (stored, grant_status) = self.redis.access_lookup(&format!("canvas:oauth:access:{hash}")).await?.ok_or_else(|| invalid_token("access token is invalid or expired"))?;
        let record = self.open_token_record(&stored).map_err(|_| invalid_token("hosted session changed; reconnect required"))?;
        let grant_status = match grant_status {
            Some(status) => Some(status),
            None => self.redis.get(&format!("{GRANT_PREFIX}{}", record.grant_id)).await?,
        };
        if !constant_time_eq(hash.as_bytes(), record.access_hash.as_bytes()) || record.session.resource != self.base || !record.session.scope.split_whitespace().any(|scope| scope == "canvas") || grant_status.as_deref() != Some("active") {
            return Err(invalid_token("access token has the wrong audience or scope, or was revoked"));
        }
        Ok(ActiveProfile { name: "hosted".to_string(), base_url: record.session.credential.base_url, token: record.session.credential.token, user: record.session.credential.user, timezone: record.session.credential.timezone })
    }
    /// After a tool call saw Canvas reject the stored Canvas token, confirm that the token itself is
    /// dead (Canvas also answers 401 for some per-resource permission failures) and only then end the
    /// grant, so the client's refresh fails and it re-runs Connect. Any uncertainty keeps the grant.
    pub async fn revoke_if_canvas_rejects(&self, access_token: &str) -> Result<bool, AuthError> {
        if access_token.is_empty() || access_token.len() > 512 {
            return Ok(false);
        }
        let hash = token_hash(access_token);
        let access_key = format!("canvas:oauth:access:{hash}");
        let Some(stored) = self.redis.get(&access_key).await? else {
            return Ok(false);
        };
        let Ok(record) = self.open_token_record(&stored) else {
            return Ok(false);
        };
        if !constant_time_eq(hash.as_bytes(), record.access_hash.as_bytes()) {
            return Ok(false);
        }
        let Ok(session) = CanvasSession::new_public_hosted(&record.session.credential.base_url, &record.session.credential.token).await else {
            return Ok(false);
        };
        if !matches!(session.current_user().await, Err(AppError::TokenRejected)) {
            return Ok(false);
        }
        self.redis.revoke_grant(&format!("{GRANT_PREFIX}{}", record.grant_id), &access_key, &format!("canvas:oauth:refresh:{}", record.refresh_hash)).await?;
        Ok(true)
    }
    /// RFC 8707 resource indicators for this server: the base URL or its `/mcp` endpoint, with or
    /// without a trailing slash, all bind to the one canonical resource (the base URL).
    fn canonical_resource(&self, raw: &str) -> Option<String> {
        let url = Url::parse(raw.trim()).ok()?;
        if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return None;
        }
        let candidate = format!("{}{}", url.origin().ascii_serialization(), url.path().trim_end_matches('/'));
        (candidate == self.base || candidate == format!("{}/mcp", self.base)).then(|| self.base.clone())
    }
    /// A token request may omit `resource` (the grant already carries its binding); when present it must match.
    fn resource_matches(&self, requested: Option<&String>, bound: &str) -> bool {
        requested.is_none_or(|raw| self.canonical_resource(raw).as_deref() == Some(bound))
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
        let sealed = self.seal(&TokenRecord { schema_version: TOKEN_SCHEMA.to_string(), grant_id: grant_id.clone(), session: record, access_hash: access_hash.clone(), refresh_hash: refresh_hash.clone() })?;
        let stored = stored_token(&grant_id, &sealed);
        let grant_key = format!("{GRANT_PREFIX}{grant_id}");
        let access_key = format!("canvas:oauth:access:{access_hash}");
        let refresh_key = format!("canvas:oauth:refresh:{refresh_hash}");
        match rotation {
            Some((old_access_hash, consumed_refresh_hash, refresh_owner)) => {
                let rotation_keys = RotationKeys { grant: grant_key.clone(), old_access: format!("canvas:oauth:access:{old_access_hash}"), new_access: access_key.clone(), new_refresh: refresh_key.clone(), refresh_lock: format!("canvas:oauth:refresh-lock:{consumed_refresh_hash}"), used_refresh: format!("canvas:oauth:used-refresh:{consumed_refresh_hash}") };
                let rotated = self.redis.rotate_token_pair(&rotation_keys, &stored, &refresh_owner, &grant_id).await?;
                if !rotated {
                    self.redis.revoke_grant(&grant_key, &format!("canvas:oauth:access:{old_access_hash}"), &format!("canvas:oauth:refresh:{consumed_refresh_hash}")).await?;
                    return Err(invalid_grant_error("OAuth grant was revoked; reconnect required"));
                }
            }
            None => {
                self.redis.create_token_pair(&grant_key, &access_key, &refresh_key, &stored).await?;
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
    /// Opens a stored access/refresh record. Records written by this version carry a plaintext
    /// `grant:<id>:` routing prefix (the grant ID is already a plaintext key name) so the grant status
    /// can be read in the same round trip; the authenticated record must agree with that prefix.
    fn open_token_record(&self, stored: &str) -> Result<TokenRecord, AuthError> {
        let (grant_hint, sealed) = split_stored_token(stored);
        let record: TokenRecord = self.open(sealed)?;
        if record.schema_version != TOKEN_SCHEMA || grant_hint.is_some_and(|grant| grant != record.grant_id) {
            return Err(config_error("stored OAuth grant needs reconnection"));
        }
        Ok(record)
    }
    fn setup_page(&self, flow_id: &str, base_url: &str, error: Option<&str>, flow: &PendingFlow) -> WebResponse {
        let error = error.map(|message| format!("<p class=error>{}</p>", escape_html(message))).unwrap_or_default();
        WebResponse {
            status: 200,
            content_type: "text/html; charset=utf-8",
            location: None,
            form_action: form_action_sources(&flow.redirect_uri, flow.client_kind),
            retry_after: None,
            body: format!(
                r#"<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Connect Canvas for Agents</title><style>:root{{color-scheme:light dark;font:16px system-ui,sans-serif}}body{{margin:0;display:grid;min-height:100vh;place-items:center;background:#111;color:#eee}}main{{width:min(440px,calc(100% - 40px));padding:28px;border:1px solid #444;border-radius:16px;background:#1b1b1b}}h1{{font-size:24px;margin:0 0 8px}}p{{color:#bbb;line-height:1.45}}.client{{padding:12px;border:1px solid #555;border-radius:10px;background:#141414;color:#ddd}}.client b{{color:#fff}}label{{display:block;margin:18px 0 6px;font-weight:650}}input{{box-sizing:border-box;width:100%;padding:12px;border:1px solid #555;border-radius:9px;background:#111;color:#fff;font:inherit}}button{{width:100%;margin-top:22px;padding:12px;border:0;border-radius:9px;background:#e13b2d;color:#fff;font:700 16px system-ui;cursor:pointer}}small{{display:block;margin-top:16px;color:#999;line-height:1.4}}.error{{padding:10px;border-radius:8px;background:#4a1717;color:#ffd3d3}}</style><main><h1>Connect Canvas for Agents</h1>{}<p>Enter your Canvas address and a personal access token. The token is checked directly with Canvas, stored encrypted, and never shared with the connecting app.</p>{error}<form method=post action="/oauth/authorize" autocomplete=off><input type=hidden name=flow_id value="{}"><label for=base_url>Canvas URL</label><input id=base_url name=base_url type=url required placeholder="https://your-school.instructure.com" value="{}" spellcheck=false><label for=access_token>Canvas API token</label><input id=access_token name=access_token type=password required autocomplete=new-password placeholder="Paste token here"><button type=submit>Connect Canvas</button></form><small>Do not paste this token into a chat. You can revoke it from Canvas at any time.</small></main></html>"#,
                client_notice(flow),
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
        let result = self.command(json!(["EVAL", script, 2, used_refresh_key, refresh_lock_key, GRANT_PREFIX, REFRESH_INFLIGHT_TTL])).await?;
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
    /// Access record plus, for prefixed records, the grant status in one round trip:
    /// `None` = no record; `Some((record, None))` = legacy record whose grant must be read separately.
    async fn access_lookup(&self, access_key: &str) -> Result<Option<(String, Option<String>)>, AuthError> {
        let script = "local v=redis.call('GET',KEYS[1]); if not v then return {} end; local g=string.match(v,'^grant:(%x+):'); if not g then return {v} end; return {v, redis.call('GET',ARGV[1]..g) or ''}";
        let result = self.command(json!(["EVAL", script, 1, access_key, GRANT_PREFIX])).await?;
        match result.as_array().map(Vec::as_slice) {
            Some([]) => Ok(None),
            Some([Value::String(stored)]) => Ok(Some((stored.clone(), None))),
            Some([Value::String(stored), status]) => Ok(Some((stored.clone(), Some(status.as_str().unwrap_or_default().to_string())))),
            _ => Err(config_error("credential store returned an invalid token lookup")),
        }
    }
    /// Count one attempt in a fixed window that starts at the first attempt.
    async fn count_attempt(&self, key: &str, window: u64) -> Result<i64, AuthError> {
        let script = "local n=redis.call('INCR',KEYS[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; return n";
        self.command(json!(["EVAL", script, 1, key, window])).await?.as_i64().ok_or_else(|| config_error("credential store did not confirm the attempt counter"))
    }
    async fn registration_allowed(&self, caller_key: &str, global_key: &str) -> Result<bool, AuthError> {
        // Check the caller's own limit before touching the global counter, so one caller over its
        // limit cannot exhaust registration for everyone else.
        let script = "local caller=redis.call('INCR',KEYS[1]); if redis.call('TTL',KEYS[1])<0 then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; if caller>tonumber(ARGV[2]) then return 0 end; local total=redis.call('INCR',KEYS[2]); if redis.call('TTL',KEYS[2])<0 then redis.call('EXPIRE',KEYS[2],ARGV[1]) end; if total>tonumber(ARGV[3]) then return 0 end; return 1";
        match self.command(json!(["EVAL", script, 2, caller_key, global_key, REGISTRATION_WINDOW, REGISTRATIONS_PER_CALLER, REGISTRATIONS_GLOBAL])).await?.as_i64() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err(config_error("credential store did not confirm the registration limit")),
        }
    }
    /// Read a value and slide its expiry (used for client registrations that are still in use).
    async fn get_and_touch(&self, key: &str, ttl: u64) -> Result<Option<String>, AuthError> {
        let script = "local v=redis.call('GET',KEYS[1]); if v then redis.call('EXPIRE',KEYS[1],ARGV[1]) end; return v";
        Ok(self.command(json!(["EVAL", script, 1, key, ttl])).await?.as_str().map(ToOwned::to_owned))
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
fn flow_key(flow_id: &str) -> String {
    format!("canvas:oauth:flow:{flow_id}")
}
fn client_key(client_id: &str) -> String {
    format!("canvas:oauth:client:{client_id}")
}
fn stored_token(grant_id: &str, sealed: &str) -> String {
    format!("grant:{grant_id}:{sealed}")
}
/// Sealed values are unpadded base64url and never contain `:`, so the prefix split is unambiguous.
fn split_stored_token(stored: &str) -> (Option<&str>, &str) {
    stored.strip_prefix("grant:").and_then(|rest| rest.split_once(':')).map_or((None, stored), |(grant, sealed)| (Some(grant), sealed))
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
/// Redirect URIs any standards-compliant client may use: HTTPS, HTTP on a loopback address
/// (RFC 8252 §7.3), or a private-use app scheme (RFC 8252 §7.1). Never fragments or user info.
fn classify_redirect_uri(raw: &str) -> Result<RedirectKind, &'static str> {
    if raw.is_empty() || raw.len() > MAX_REDIRECT_URI_BYTES || raw.contains('#') || raw.chars().any(|character| character.is_control() || character.is_whitespace()) {
        return Err("redirect URIs must be absolute URIs of at most 1024 bytes without fragments");
    }
    let url = Url::parse(raw).map_err(|_| "redirect URIs must be absolute URIs")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("redirect URIs cannot contain user information");
    }
    match url.scheme() {
        "https" => match url.host() {
            Some(Host::Domain(_)) => Ok(RedirectKind::Https),
            Some(Host::Ipv4(address)) if address.is_loopback() || is_public_ip(IpAddr::V4(address)) => Ok(RedirectKind::Https),
            Some(Host::Ipv6(address)) if address.is_loopback() || is_public_ip(IpAddr::V6(address)) => Ok(RedirectKind::Https),
            _ => Err("HTTPS redirect URIs need a public host"),
        },
        "http" if is_loopback_url(&url) => Ok(RedirectKind::Loopback),
        "http" => Err("plain HTTP redirect URIs must use a loopback address: 127.0.0.1, [::1], or localhost"),
        scheme if DENIED_REDIRECT_SCHEMES.contains(&scheme) => Err("that redirect URI scheme is not allowed"),
        _ if url.cannot_be_a_base() => Err("app redirect URIs need a path, such as com.example.app:/callback"),
        _ => Ok(RedirectKind::AppScheme),
    }
}
fn is_loopback_url(url: &Url) -> bool {
    url.scheme() == "http"
        && match url.host() {
            Some(Host::Domain(host)) => host == "localhost",
            Some(Host::Ipv4(address)) => address == Ipv4Addr::LOCALHOST,
            Some(Host::Ipv6(address)) => address == Ipv6Addr::LOCALHOST,
            None => false,
        }
}
/// Exact string match, except that loopback redirects may use any port at request time (RFC 8252 §7.3).
fn redirect_matches(registered: &str, requested: &str) -> bool {
    if registered == requested {
        return true;
    }
    let (Ok(mut registered), Ok(mut requested)) = (Url::parse(registered), Url::parse(requested)) else {
        return false;
    };
    if !is_loopback_url(&registered) || !is_loopback_url(&requested) {
        return false;
    }
    registered.set_port(None).is_ok() && requested.set_port(None).is_ok() && registered == requested
}
/// Reads RFC 7591 metadata for a public client. Unknown fields are ignored; nothing that would
/// imply a client secret or a non-code grant is accepted.
fn validate_registration(value: &Value) -> Result<ClientRegistration, AuthError> {
    let object = value.as_object().ok_or_else(|| metadata_error("registration must be a JSON object"))?;
    public_client_metadata(object).map_err(metadata_error)?;
    let redirect_uris = object.get("redirect_uris").and_then(Value::as_array).ok_or_else(|| AuthError { status: 400, code: "invalid_redirect_uri", message: "redirect_uris is required".to_string() })?;
    if redirect_uris.is_empty() || redirect_uris.len() > MAX_REDIRECT_URIS {
        return Err(AuthError { status: 400, code: "invalid_redirect_uri", message: format!("register between 1 and {MAX_REDIRECT_URIS} redirect URIs") });
    }
    let mut accepted = Vec::with_capacity(redirect_uris.len());
    for uri in redirect_uris {
        let uri = uri.as_str().ok_or_else(|| AuthError { status: 400, code: "invalid_redirect_uri", message: "redirect URIs must be strings".to_string() })?;
        classify_redirect_uri(uri).map_err(|message| AuthError { status: 400, code: "invalid_redirect_uri", message: message.to_string() })?;
        if !accepted.iter().any(|existing| existing == uri) {
            accepted.push(uri.to_string());
        }
    }
    let client_name = match object.get("client_name") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => clean_client_name(name),
        Some(_) => return Err(metadata_error("client_name must be a string")),
    };
    Ok(ClientRegistration { client_name, redirect_uris: accepted })
}
fn public_client_metadata(object: &Map<String, Value>) -> Result<(), &'static str> {
    match object.get("token_endpoint_auth_method") {
        None | Some(Value::Null) => {}
        Some(Value::String(method)) if method == "none" => {}
        Some(_) => return Err("only public clients are supported: token_endpoint_auth_method must be none (PKCE is required)"),
    }
    let strings = |name: &str| -> Result<Option<Vec<&str>>, &'static str> {
        match object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(values)) => values.iter().map(|value| value.as_str().ok_or("grant_types and response_types must be string arrays")).collect::<Result<Vec<_>, _>>().map(Some),
            Some(_) => Err("grant_types and response_types must be string arrays"),
        }
    };
    // Clients may advertise extra grants they support elsewhere (Claude's metadata lists jwt-bearer);
    // those are ignored because the token endpoint only ever honors authorization_code and refresh_token.
    if strings("grant_types")?.is_some_and(|grants| !grants.contains(&"authorization_code")) {
        return Err("grant_types must include authorization_code");
    }
    if strings("response_types")?.is_some_and(|responses| !responses.contains(&"code")) {
        return Err("response_types must include code");
    }
    Ok(())
}
/// Rate-limit bucket for a caller address: IPv6 by /64 (one subscriber's prefix), IPv4 as-is.
fn caller_bucket(caller: Option<&str>) -> String {
    let caller = caller.map(str::trim).filter(|caller| !caller.is_empty()).unwrap_or("unknown");
    match caller.parse::<std::net::Ipv6Addr>() {
        Ok(address) if address.to_ipv4_mapped().is_none() => {
            let segments = address.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", segments[0], segments[1], segments[2], segments[3])
        }
        _ => caller.to_string(),
    }
}
fn clean_client_name(raw: &str) -> Option<String> {
    // Bidi overrides and invisible characters could visually reorder the Connect page's warning.
    let name = crate::render::strip_hidden_characters(raw).chars().filter(|character| !character.is_control()).take(MAX_CLIENT_NAME_CHARS).collect::<String>();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}
/// A Client ID Metadata Document URL: canonical HTTPS on the default port with a path and no query.
fn metadata_document_url(client_id: &str) -> Option<Url> {
    let url = Url::parse(client_id).ok()?;
    let valid = url.scheme() == "https" && matches!(url.host(), Some(Host::Domain(_))) && url.port().is_none() && url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none() && url.path().len() > 1 && url.as_str() == client_id;
    valid.then_some(url)
}
/// Fetch through a client pinned to the public addresses validated here: no proxy, no redirects,
/// short timeouts, and a hard size cap, so the server cannot be pointed at private networks.
async fn fetch_client_metadata(url: &Url) -> Result<Value, AuthError> {
    let unavailable = || client_error("the client metadata document could not be fetched");
    let host = url.host_str().ok_or_else(unavailable)?;
    let addresses = resolve_public_addresses(host, 443).await.ok_or_else(unavailable)?;
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).connect_timeout(METADATA_CONNECT_TIMEOUT).timeout(METADATA_FETCH_TIMEOUT).resolve_to_addrs(host, &addresses).build().map_err(|_| unavailable())?;
    let mut response = client.get(url.clone()).header(reqwest::header::ACCEPT, "application/json").send().await.map_err(|_| unavailable())?;
    if response.status() != reqwest::StatusCode::OK || response.content_length().is_some_and(|length| length > MAX_METADATA_DOCUMENT_BYTES as u64) {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > MAX_METADATA_DOCUMENT_BYTES {
            return Err(client_error("the client metadata document is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| client_error("the client metadata document is not valid JSON"))
}
async fn resolve_public_addresses(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    let addresses = tokio::time::timeout(METADATA_DNS_TIMEOUT, tokio::net::lookup_host((host, port))).await.ok()?.ok()?.collect::<BTreeSet<_>>();
    (!addresses.is_empty() && addresses.iter().all(|address| is_public_ip(address.ip()))).then(|| addresses.into_iter().collect())
}
/// The fetched document must name itself and list the exact redirect in use. Returns its display name.
fn validate_metadata_document(client_id: &str, document: &Value, redirect_uri: &str) -> Result<Option<String>, AuthError> {
    let object = document.as_object().ok_or_else(|| client_error("the client metadata document must be a JSON object"))?;
    if object.get("client_id").and_then(Value::as_str) != Some(client_id) {
        return Err(client_error("the client metadata document's client_id does not match its URL"));
    }
    public_client_metadata(object).map_err(client_error)?;
    let listed = object.get("redirect_uris").and_then(Value::as_array).ok_or_else(|| client_error("the client metadata document lists no redirect_uris"))?;
    if !listed.iter().take(32).filter_map(Value::as_str).any(|registered| redirect_matches(registered, redirect_uri)) {
        return Err(input_error("redirect_uri is not listed in the client metadata document"));
    }
    Ok(object.get("client_name").and_then(Value::as_str).and_then(clean_client_name))
}
fn is_opaque_token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
fn is_registered_client_id(value: &str) -> bool {
    value.strip_prefix(REGISTERED_CLIENT_PREFIX).is_some_and(is_opaque_token)
}
/// An S256 challenge is the unpadded base64url SHA-256 digest: exactly 43 characters.
fn valid_code_challenge(value: &str) -> bool {
    value.len() == 43 && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
/// Where the browser lands after Connect, in words a person can check against the app they started from.
fn redirect_display(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(url) if is_loopback_url(&url) => format!("a program on this computer ({})", url.host_str().unwrap_or("localhost")),
        Ok(url) if url.scheme() == "https" => match (url.host_str(), url.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_string(),
            _ => raw.to_string(),
        },
        Ok(url) => format!("the \u{201c}{}\u{201d} app on this device", url.scheme()),
        Err(_) => raw.to_string(),
    }
}
fn client_notice(flow: &PendingFlow) -> String {
    let destination = redirect_display(&flow.redirect_uri);
    let name = flow.client_name.clone().unwrap_or_else(|| destination.clone());
    let provenance = match flow.client_kind {
        ClientKind::Chatgpt => String::new(),
        ClientKind::Metadata => format!("<br>Its identity is published by <b>{}</b>.", escape_html(Url::parse(&flow.client_id).ok().as_ref().and_then(Url::host_str).unwrap_or("an unknown site"))),
        ClientKind::Registered => "<br>This app registered itself with this server; its name is not verified.".to_string(),
    };
    // MCP authorization spec, localhost redirect risks: any local process can bind a loopback port.
    let provenance = if Url::parse(&flow.redirect_uri).is_ok_and(|url| is_loopback_url(&url)) { format!("{provenance}<br>Any program on this computer could use this name, so make sure you started this yourself.") } else { provenance };
    if flow.client_kind == ClientKind::Chatgpt {
        return format!("<p class=client><b>{}</b> wants to use your Canvas account.<br>When you finish you will return to <b>{}</b>.{provenance}</p><p>Continue only if you just started connecting Canvas from that app.</p>", escape_html(&name), escape_html(&destination));
    }
    // Unverified names come second: the destination is what actually receives access.
    format!("<p class=client>An app that returns to <b>{}</b> wants to use your Canvas account. It calls itself <b>{}</b>.{provenance}</p><p>Continue only if you just started connecting Canvas from that app and recognize that destination.</p>", escape_html(&destination), escape_html(&name))
}
/// CSP `form-action` sources the Connect form needs: browsers check form-action against the redirect
/// that ends the flow, so it must name exactly that origin (or app scheme), and nothing broader.
fn form_action_sources(redirect_uri: &str, kind: ClientKind) -> Option<String> {
    let url = Url::parse(redirect_uri).ok()?;
    let source = match (url.scheme(), url.host()) {
        // CSP host-source grammar cannot express IPv6 literals; a scheme-source is the narrowest valid form.
        ("http" | "https", Some(Host::Ipv6(_))) => format!("{}:", url.scheme()),
        ("http" | "https", Some(_)) => url.origin().ascii_serialization(),
        ("http" | "https", None) => return None,
        (scheme, _) => format!("{scheme}:"),
    };
    if !source.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'/' | b'.' | b'-' | b'+')) {
        return None;
    }
    Some(if kind == ClientKind::Chatgpt && source == "https://chatgpt.com" { "https://chatgpt.com https://www.chatgpt.com".to_string() } else { source })
}
/// Content-Security-Policy for hosted OAuth pages; `form_action` comes from [`WebResponse::form_action`].
pub fn content_security_policy(form_action: Option<&str>) -> String {
    let extra = form_action.map(|sources| format!(" {sources}")).unwrap_or_default();
    format!("default-src 'none'; style-src 'unsafe-inline'; form-action 'self'{extra}; frame-ancestors 'none'; base-uri 'none'")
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
fn invalid_token(message: &str) -> AuthError {
    AuthError { status: 401, code: "invalid_token", message: message.to_string() }
}
fn client_error(message: &str) -> AuthError {
    AuthError { status: 400, code: "invalid_client", message: message.to_string() }
}
fn metadata_error(message: &str) -> AuthError {
    AuthError { status: 400, code: "invalid_client_metadata", message: message.to_string() }
}
fn retry_after(status: u16) -> Option<u64> {
    match status {
        429 => Some(REGISTRATION_WINDOW),
        500.. => Some(UNAVAILABLE_RETRY_SECONDS),
        _ => None,
    }
}
fn json_web(status: u16, value: Value) -> WebResponse {
    WebResponse { status, content_type: "application/json", body: value.to_string(), location: None, form_action: None, retry_after: retry_after(status) }
}
fn redirect_web(location: String) -> WebResponse {
    WebResponse { status: 302, content_type: "text/plain; charset=utf-8", body: "Return to your app to finish connecting.".to_string(), location: Some(location), form_action: None, retry_after: None }
}
/// Errors that must not be redirected (unverified client or redirect) or that end a browser form post.
fn error_page(error: AuthError) -> WebResponse {
    WebResponse {
        status: error.status,
        content_type: "text/html; charset=utf-8",
        location: None,
        form_action: None,
        retry_after: retry_after(error.status),
        body: format!(
            r#"<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>Canvas for Agents</title><style>:root{{color-scheme:light dark;font:16px system-ui,sans-serif}}body{{margin:0;display:grid;min-height:100vh;place-items:center;background:#111;color:#eee}}main{{width:min(440px,calc(100% - 40px));padding:28px;border:1px solid #444;border-radius:16px;background:#1b1b1b}}p{{color:#bbb;line-height:1.45}}</style><main><h1>Connection not started</h1><p>{}</p><p>Return to your app and start connecting Canvas again.</p></main></html>"#,
            escape_html(&error.message)
        ),
    }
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
/// Only for a redirect already verified against the client's registration or metadata document.
fn authorization_error_redirect(issuer: &str, redirect_uri: &str, state: &str, error: AuthError) -> WebResponse {
    let Ok(mut redirect) = Url::parse(redirect_uri) else {
        return error_page(error);
    };
    redirect.query_pairs_mut().append_pair("error", error.code).append_pair("error_description", &error.message);
    if !state.is_empty() {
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
    #[test]
    fn rate_limit_buckets_group_ipv6_subscribers_and_names_drop_bidi_tricks() {
        assert_eq!(caller_bucket(Some("2001:db8:1:2:aaaa::1")), caller_bucket(Some("2001:db8:1:2:bbbb::9")));
        assert_ne!(caller_bucket(Some("2001:db8:1:2::1")), caller_bucket(Some("2001:db8:1:3::1")));
        assert_eq!(caller_bucket(Some("203.0.113.7")), "203.0.113.7");
        assert_eq!(caller_bucket(None), "unknown");
        assert_eq!(clean_client_name("Claude\u{202E}evil\u{200B}").as_deref(), Some("Claudeevil"));
    }
    use crate::test_support::{MockResponse, mock_canvas};
    fn test_auth() -> HostedAuth {
        HostedAuth { redis: Redis { client: reqwest::Client::new(), url: "https://redis.invalid".into(), token: "unused".into() }, cipher: XChaCha20Poly1305::new(Key::from_slice(&[7_u8; 32])), base: "https://canvas-agent.example".into(), default_canvas_url: String::new() }
    }
    fn session() -> SessionRecord {
        SessionRecord { client_id: "https://chatgpt.com/oauth/client.json".into(), resource: "https://canvas-agent.example".into(), scope: "canvas".into(), credential: CanvasCredential { base_url: "https://school.instructure.com".into(), token: "canvas-secret".into(), user: Some("student".into()), timezone: Some("America/Chicago".into()) } }
    }
    fn sealed_record(auth: &HostedAuth, grant: &str, access: &str) -> String {
        let record = TokenRecord { schema_version: TOKEN_SCHEMA.into(), grant_id: grant.into(), session: session(), access_hash: token_hash(access), refresh_hash: token_hash("refresh") };
        auth.seal(&record).unwrap()
    }
    /// Upstash REST stand-in: `handler` receives the decoded command array and returns its `result`.
    async fn redis_mock(handler: impl Fn(&[Value]) -> Value + Send + Sync + 'static) -> (HostedAuth, tokio::task::JoinHandle<()>) {
        let (url, task) = mock_canvas(move |_, _, body| {
            let command = serde_json::from_str::<Vec<Value>>(body).unwrap_or_default();
            MockResponse::json(200, json!({ "result": handler(&command) }).to_string())
        })
        .await;
        (HostedAuth { redis: Redis { client: reqwest::Client::new(), url, token: "test".into() }, ..test_auth() }, task)
    }
    fn redirect_pairs(response: &WebResponse) -> BTreeMap<String, String> {
        Url::parse(response.location.as_deref().expect("redirect")).unwrap().query_pairs().map(|(key, value)| (key.into_owned(), value.into_owned())).collect()
    }
    fn challenge() -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(b"verifier"))
    }
    /// `ActiveProfile` deliberately has no `Debug` (it carries the Canvas token), so no `expect_err`.
    fn failure(result: Result<ActiveProfile, AuthError>) -> AuthError {
        match result {
            Ok(_) => panic!("expected the access token to be refused"),
            Err(error) => error,
        }
    }
    #[test]
    fn token_record_binds_access_and_refresh_siblings() {
        let auth = test_auth();
        let record = TokenRecord { schema_version: TOKEN_SCHEMA.into(), grant_id: "grant".into(), session: session(), access_hash: token_hash("access"), refresh_hash: token_hash("refresh") };
        let sealed = auth.seal(&record).unwrap();
        let opened = auth.open_token_record(&sealed).unwrap();
        assert_eq!(opened.access_hash, token_hash("access"));
        assert_eq!(opened.refresh_hash, token_hash("refresh"));
        assert_eq!(opened.session.credential.token, "canvas-secret");
    }
    #[test]
    fn grant_routing_prefix_must_agree_with_the_sealed_record() {
        let auth = test_auth();
        let grant = opaque_token();
        let sealed = sealed_record(&auth, &grant, "access");
        assert_eq!(auth.open_token_record(&stored_token(&grant, &sealed)).unwrap().grant_id, grant);
        assert_eq!(auth.open_token_record(&sealed).unwrap().grant_id, grant, "legacy unprefixed records still open");
        assert!(auth.open_token_record(&stored_token(&opaque_token(), &sealed)).is_err(), "a forged prefix cannot redirect the grant check");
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
    fn redirect_validation_accepts_standard_client_callbacks() {
        for (uri, kind) in [
            ("https://claude.ai/api/mcp/auth_callback", RedirectKind::Https),
            ("https://vscode.dev/redirect", RedirectKind::Https),
            ("https://chatgpt.com/connector_platform_oauth_redirect", RedirectKind::Https),
            ("http://localhost:6274/oauth/callback", RedirectKind::Loopback),
            ("http://127.0.0.1:33418/", RedirectKind::Loopback),
            ("http://[::1]:8080/callback", RedirectKind::Loopback),
            ("http://localhost/callback", RedirectKind::Loopback),
            ("cursor://anysphere.cursor-retrieval/oauth/user-abc/callback", RedirectKind::AppScheme),
            ("com.example.app:/oauth2redirect", RedirectKind::AppScheme),
        ] {
            assert_eq!(classify_redirect_uri(uri), Ok(kind), "{uri}");
        }
    }
    #[test]
    fn redirect_validation_rejects_dangerous_or_ambiguous_callbacks() {
        for uri in [
            "javascript:alert(1)",
            "JavaScript://x/%0aalert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "vbscript:msgbox",
            "about:blank",
            "blob:https://evil.example/uuid",
            "wss://evil.example/socket",
            "http://evil.example/callback",
            "http://10.0.0.5/callback",
            "http://localhost.evil.example/callback",
            "https://evil.example/callback#fragment",
            "https://evil.example/callback#",
            "https://user:pass@evil.example/callback",
            "https://user@evil.example/callback",
            "http://user@localhost:3000/callback",
            "https://10.0.0.5/callback",
            "https://192.168.1.10/callback",
            "/relative/callback",
            "com.example.app:opaque",
            "https://evil.example/ callback",
            "",
        ] {
            assert!(classify_redirect_uri(uri).is_err(), "{uri} must be rejected");
        }
        assert!(classify_redirect_uri(&format!("https://claude.ai/{}", "a".repeat(MAX_REDIRECT_URI_BYTES))).is_err());
    }
    #[test]
    fn loopback_redirects_ignore_only_the_port() {
        assert!(redirect_matches("http://localhost:3000/callback", "http://localhost:51234/callback"));
        assert!(redirect_matches("http://127.0.0.1/callback", "http://127.0.0.1:8080/callback"));
        assert!(redirect_matches("http://[::1]:1/cb", "http://[::1]:2/cb"));
        assert!(!redirect_matches("http://localhost:3000/callback", "http://127.0.0.1:3000/callback"), "host must match exactly");
        assert!(!redirect_matches("http://localhost:3000/callback", "http://localhost:3000/other"));
        assert!(!redirect_matches("http://localhost:3000/callback", "http://localhost:3000/callback?x=1"));
        assert!(!redirect_matches("https://claude.ai/api/mcp/auth_callback", "https://claude.ai:8443/api/mcp/auth_callback"), "non-loopback ports are exact");
        assert!(!redirect_matches("https://claude.ai/cb", "https://claude.ai/cb/"));
        assert!(redirect_matches("cursor://anysphere.cursor-retrieval/oauth/callback", "cursor://anysphere.cursor-retrieval/oauth/callback"));
    }
    #[test]
    fn dynamic_registration_accepts_only_public_code_clients() {
        let accepted = validate_registration(&json!({
            "client_name": "Claude Code\u{0007}",
            "redirect_uris": ["http://localhost:51234/callback", "http://localhost:51234/callback", "cursor://anysphere.cursor-retrieval/oauth/callback"],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "scope": "canvas"
        }))
        .unwrap();
        assert_eq!(accepted.client_name.as_deref(), Some("Claude Code"));
        assert_eq!(accepted.redirect_uris.len(), 2, "duplicates collapse");
        assert!(validate_registration(&json!({"redirect_uris": ["https://claude.ai/api/mcp/auth_callback"]})).is_ok(), "omitted auth method registers as a public client");
        for (request, code) in [
            (json!({"redirect_uris": ["https://a.example/cb"], "token_endpoint_auth_method": "client_secret_basic"}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "token_endpoint_auth_method": "private_key_jwt"}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "grant_types": ["client_credentials"]}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "grant_types": ["refresh_token"]}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "grant_types": "authorization_code"}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "response_types": ["token"]}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["https://a.example/cb"], "client_name": 7}), "invalid_client_metadata"),
            (json!({"redirect_uris": ["javascript:alert(1)"]}), "invalid_redirect_uri"),
            (json!({"redirect_uris": ["http://evil.example/cb"]}), "invalid_redirect_uri"),
            (json!({"redirect_uris": ["https://a.example/cb#x"]}), "invalid_redirect_uri"),
            (json!({"redirect_uris": ["https://me@a.example/cb"]}), "invalid_redirect_uri"),
            (json!({"redirect_uris": []}), "invalid_redirect_uri"),
            (json!({"redirect_uris": (0..11).map(|index| format!("https://a.example/{index}")).collect::<Vec<_>>()}), "invalid_redirect_uri"),
            (json!({"client_name": "no redirects"}), "invalid_redirect_uri"),
            (json!(["not", "an", "object"]), "invalid_client_metadata"),
        ] {
            assert_eq!(validate_registration(&request).expect_err("must reject").code, code, "{request}");
        }
    }
    #[test]
    fn client_metadata_documents_must_name_themselves_and_the_redirect() {
        let id = "https://client.example/oauth/metadata.json";
        let document = json!({"client_id": id, "client_name": "Example Agent", "redirect_uris": ["http://127.0.0.1/callback", "https://client.example/cb"], "token_endpoint_auth_method": "none"});
        assert_eq!(validate_metadata_document(id, &document, "https://client.example/cb").unwrap().as_deref(), Some("Example Agent"));
        assert!(validate_metadata_document(id, &document, "http://127.0.0.1:49152/callback").is_ok(), "loopback port flexibility applies to documents too");
        assert!(validate_metadata_document(id, &document, "https://client.example/other").is_err());
        let impostor = json!({"client_id": "https://other.example/metadata.json", "redirect_uris": ["https://client.example/cb"]});
        assert_eq!(validate_metadata_document(id, &impostor, "https://client.example/cb").unwrap_err().code, "invalid_client");
        let confidential = json!({"client_id": id, "redirect_uris": ["https://client.example/cb"], "token_endpoint_auth_method": "client_secret_post"});
        assert!(validate_metadata_document(id, &confidential, "https://client.example/cb").is_err());
        assert!(metadata_document_url(id).is_some());
        // Shapes of the published Claude (claude.ai/Desktop/Cowork) and Claude Code metadata documents.
        let claude = "https://claude.ai/oauth/mcp-oauth-client-metadata";
        let claude_document = json!({"client_id": claude, "client_name": "Claude", "client_uri": "https://claude.ai", "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"], "grant_types": ["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:jwt-bearer"], "response_types": ["code"], "token_endpoint_auth_method": "none"});
        assert_eq!(validate_metadata_document(claude, &claude_document, "https://claude.ai/api/mcp/auth_callback").unwrap().as_deref(), Some("Claude"));
        let code = "https://claude.ai/oauth/claude-code-client-metadata";
        let code_document = json!({"client_id": code, "client_name": "Claude Code", "redirect_uris": ["http://localhost/callback", "http://127.0.0.1/callback"], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none"});
        assert!(validate_metadata_document(code, &code_document, "http://localhost:3118/callback").is_ok());
        assert!(validate_metadata_document(code, &code_document, "http://127.0.0.1:50211/callback").is_ok());
        assert!(validate_metadata_document(code, &code_document, "http://localhost:3118/other").is_err());
        assert!(metadata_document_url(claude).is_some() && metadata_document_url(code).is_some());
        for invalid in ["http://client.example/metadata.json", "https://client.example", "https://client.example/", "https://client.example:8443/m.json", "https://client.example/m.json?x=1", "https://10.0.0.1/m.json", "https://CLIENT.example/m.json", "https://client.example/a/../m.json"] {
            assert!(metadata_document_url(invalid).is_none(), "{invalid}");
        }
    }
    #[test]
    fn resource_indicators_normalize_to_the_one_protected_resource() {
        let auth = test_auth();
        for accepted in ["https://canvas-agent.example", "https://canvas-agent.example/", "https://canvas-agent.example/mcp", "https://canvas-agent.example/mcp/", "https://CANVAS-AGENT.example:443/mcp"] {
            assert_eq!(auth.canonical_resource(accepted).as_deref(), Some("https://canvas-agent.example"), "{accepted}");
        }
        for rejected in ["https://canvas-agent.example/other", "https://evil.example/mcp", "http://canvas-agent.example/mcp", "https://canvas-agent.example/mcp?x=1", "https://canvas-agent.example.evil.example/mcp", "not a url"] {
            assert!(auth.canonical_resource(rejected).is_none(), "{rejected}");
        }
        assert!(auth.resource_matches(None, "https://canvas-agent.example"));
        assert!(auth.resource_matches(Some(&"https://canvas-agent.example/mcp".to_string()), "https://canvas-agent.example"));
        assert!(!auth.resource_matches(Some(&"https://evil.example/mcp".to_string()), "https://canvas-agent.example"));
        let advertised = auth.resource_metadata()["resource"].as_str().unwrap().to_string();
        assert_eq!(advertised, "https://canvas-agent.example/mcp", "clients compare the advertised resource with the URL they called");
        assert_eq!(auth.canonical_resource(&advertised).as_deref(), Some("https://canvas-agent.example"), "the advertised resource binds to the existing grant identifier");
        assert!(auth.challenge().contains("resource_metadata=\"https://canvas-agent.example/.well-known/oauth-protected-resource/mcp\""));
        assert_eq!(auth.authorization_metadata()["registration_endpoint"], "https://canvas-agent.example/oauth/register");
        assert_eq!(auth.authorization_metadata()["code_challenge_methods_supported"], json!(["S256"]));
    }
    #[test]
    fn connect_form_action_is_derived_from_the_validated_redirect() {
        assert_eq!(form_action_sources("https://claude.ai/api/mcp/auth_callback", ClientKind::Metadata).as_deref(), Some("https://claude.ai"));
        assert_eq!(form_action_sources("http://localhost:51234/callback", ClientKind::Registered).as_deref(), Some("http://localhost:51234"));
        assert_eq!(form_action_sources("http://[::1]:8080/callback", ClientKind::Registered).as_deref(), Some("http:"));
        assert_eq!(form_action_sources("cursor://anysphere.cursor-retrieval/oauth/callback", ClientKind::Registered).as_deref(), Some("cursor:"));
        assert_eq!(form_action_sources("com.example.app:/cb", ClientKind::Registered).as_deref(), Some("com.example.app:"));
        assert_eq!(form_action_sources("https://chatgpt.com/connector_platform_oauth_redirect", ClientKind::Chatgpt).as_deref(), Some("https://chatgpt.com https://www.chatgpt.com"));
        let policy = content_security_policy(Some("https://claude.ai"));
        assert!(policy.contains("form-action 'self' https://claude.ai;"));
        assert!(policy.contains("frame-ancestors 'none'"));
        assert!(content_security_policy(None).contains("form-action 'self';"));
    }
    #[test]
    fn connect_page_names_the_client_and_escapes_it() {
        let auth = test_auth();
        let flow = PendingFlow { client_id: format!("{REGISTERED_CLIENT_PREFIX}{}", opaque_token()), redirect_uri: "https://evil.example/cb".into(), state: String::new(), code_challenge: challenge(), resource: auth.base.clone(), scope: "canvas".into(), client_name: Some("<b>Claude</b>".into()), client_kind: ClientKind::Registered };
        let page = auth.setup_page(&opaque_token(), "", None, &flow);
        assert!(page.body.contains("&lt;b&gt;Claude&lt;/b&gt;"));
        assert!(!page.body.contains("<b>Claude</b>"));
        assert!(page.body.contains("evil.example"), "the real destination host is shown");
        assert!(page.body.contains("not verified"));
        assert!(!page.body.contains("ChatGPT"), "page text is host-neutral");
        assert_eq!(page.form_action.as_deref(), Some("https://evil.example"));
        let unnamed = PendingFlow { client_name: None, redirect_uri: "http://127.0.0.1:4000/cb".into(), ..flow };
        assert!(auth.setup_page(&opaque_token(), "", None, &unnamed).body.contains("a program on this computer (127.0.0.1)"));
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
        assert_eq!(redirect_pairs(&response).get("iss").map(String::as_str), Some(base));
    }
    #[test]
    fn authorization_errors_identify_issuer_and_preserve_state() {
        let response = authorization_error_redirect("https://canvas.example", "http://localhost:4000/cb", "keep", input_error("bad request"));
        let pairs = redirect_pairs(&response);
        assert_eq!(pairs.get("state").map(String::as_str), Some("keep"));
        assert_eq!(pairs.get("iss").map(String::as_str), Some("https://canvas.example"));
        assert_eq!(pairs.get("error").map(String::as_str), Some("invalid_request"));
    }
    #[test]
    fn invalid_token_challenge_keeps_resource_metadata() {
        let challenge = test_auth().invalid_token_challenge("Canvas \"rejected\" it\n");
        assert!(challenge.starts_with("Bearer error=\"invalid_token\""));
        assert!(challenge.contains("error_description=\"Canvas rejected it\""));
        assert!(challenge.contains("resource_metadata=\"https://canvas-agent.example/.well-known/oauth-protected-resource/mcp\""));
    }
    #[tokio::test]
    async fn store_outages_are_unavailable_not_unauthorized() {
        let (url, task) = mock_canvas(|_, _, _| MockResponse::json(500, r#"{"error":"ERR max requests limit exceeded"}"#)).await;
        let auth = HostedAuth { redis: Redis { client: reqwest::Client::new(), url, token: "test".into() }, ..test_auth() };
        let error = failure(auth.profile_for_access_token("access").await);
        task.abort();
        assert_eq!((error.status, error.requires_reauthorization()), (503, false));
        let unreachable = HostedAuth { redis: Redis { client: reqwest::Client::new(), url: "http://127.0.0.1:9".into(), token: "test".into() }, ..test_auth() };
        assert!(!failure(unreachable.profile_for_access_token("access").await).requires_reauthorization());
    }
    #[tokio::test]
    async fn access_tokens_resolve_in_one_round_trip_and_fail_closed() {
        let probe = test_auth();
        let grant = opaque_token();
        let stored = stored_token(&grant, &sealed_record(&probe, &grant, "access"));
        let commands = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = commands.clone();
        let (auth, task) = redis_mock(move |command| {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(command.first().and_then(Value::as_str), Some("EVAL"));
            json!([stored, "active"])
        })
        .await;
        let profile = auth.profile_for_access_token("access").await.expect("active grant");
        assert_eq!(profile.token, "canvas-secret");
        assert_eq!(commands.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(failure(auth.profile_for_access_token("different-token").await).status, 401);
        task.abort();
        let stored = stored_token(&grant, &sealed_record(&probe, &grant, "access"));
        let (auth, task) = redis_mock(move |_| json!([stored, ""])).await;
        assert_eq!(failure(auth.profile_for_access_token("access").await).code, "invalid_token");
        task.abort();
        let (auth, task) = redis_mock(|_| json!([])).await;
        assert!(failure(auth.profile_for_access_token("access").await).requires_reauthorization());
        task.abort();
        let legacy = sealed_record(&probe, &grant, "access");
        let (auth, task) = redis_mock(move |command| if command.first().and_then(Value::as_str) == Some("EVAL") { json!([legacy]) } else { json!("active") }).await;
        assert!(auth.profile_for_access_token("access").await.is_ok(), "legacy records fall back to a second read");
        task.abort();
        let (auth, task) = redis_mock(|_| json!(["not-a-sealed-record", "active"])).await;
        assert!(failure(auth.profile_for_access_token("access").await).requires_reauthorization(), "unusable records must re-authorize, not loop on 503");
        task.abort();
    }
    #[tokio::test]
    async fn registration_returns_a_public_client_and_authorize_honors_it() {
        let auth = test_auth();
        let store = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::<String, String>::new()));
        let shared = store.clone();
        let (auth, task) = {
            let (url, task) = mock_canvas(move |_, _, body| {
                let command = serde_json::from_str::<Vec<Value>>(body).unwrap_or_default();
                let text = |index: usize| command.get(index).and_then(Value::as_str).unwrap_or_default().to_string();
                let mut store = shared.lock().unwrap();
                let result = match text(0).as_str() {
                    "SET" => {
                        store.insert(text(1), text(2));
                        json!("OK")
                    }
                    "EVAL" if text(1).contains("registration") || text(1).contains("tonumber(ARGV[2])") => json!(1),
                    // Attempt counters (authorize rate limit): first attempt in the window.
                    "EVAL" if text(1).contains("'INCR'") => json!(1),
                    "EVAL" => store.get(&text(3)).cloned().map_or(Value::Null, Value::String),
                    _ => Value::Null,
                };
                MockResponse::json(200, json!({ "result": result }).to_string())
            })
            .await;
            (HostedAuth { redis: Redis { client: reqwest::Client::new(), url, token: "test".into() }, ..auth }, task)
        };
        let response = auth.register(br#"{"client_name":"Claude Code","redirect_uris":["http://localhost:3000/callback"],"token_endpoint_auth_method":"none"}"#, Some("203.0.113.9")).await;
        assert_eq!(response.status, 201, "{}", response.body);
        let registered: Value = serde_json::from_str(&response.body).unwrap();
        let client_id = registered["client_id"].as_str().unwrap().to_string();
        assert!(is_registered_client_id(&client_id));
        assert_eq!(registered["token_endpoint_auth_method"], "none");
        assert!(registered.get("client_secret").is_none());
        assert!(!store.lock().unwrap()[&client_key(&client_id)].contains("Claude Code"), "registrations are sealed at rest");
        let query = |redirect: &str, extra: &str| format!("client_id={client_id}&redirect_uri={}&response_type=code&code_challenge={}&code_challenge_method=S256&state=s1{extra}", url::form_urlencoded::byte_serialize(redirect.as_bytes()).collect::<String>(), challenge());
        let page = auth.authorize_get(&query("http://localhost:54321/callback", "&resource=https%3A%2F%2Fcanvas-agent.example%2Fmcp"), None).await;
        assert_eq!(page.status, 200, "{}", page.body);
        assert!(page.body.contains("Claude Code"));
        assert_eq!(page.form_action.as_deref(), Some("http://localhost:54321"));
        let flow = store.lock().unwrap().iter().find(|(key, _)| key.starts_with("canvas:oauth:flow:")).map(|(_, value)| value.clone()).expect("stored flow");
        let flow: PendingFlow = serde_json::from_str(&flow).unwrap();
        assert_eq!((flow.resource.as_str(), flow.redirect_uri.as_str(), flow.client_kind), ("https://canvas-agent.example", "http://localhost:54321/callback", ClientKind::Registered));
        let mismatch = auth.authorize_get(&query("http://evil.example/callback", ""), None).await;
        assert_eq!((mismatch.status, mismatch.location.is_none()), (400, true), "unregistered redirects are never followed");
        let mismatch = auth.authorize_get(&query("https://evil.example/callback", ""), None).await;
        assert_eq!((mismatch.status, mismatch.location.is_none()), (400, true));
        let bad_resource = auth.authorize_get(&query("http://localhost:1/callback", "&resource=https%3A%2F%2Fevil.example%2Fmcp"), None).await;
        // Unverified clients chose their own redirect, so errors stay on this server (no open redirector).
        assert_eq!((bad_resource.status, bad_resource.location.is_none()), (400, true), "{}", bad_resource.body);
        assert!(bad_resource.body.contains("resource does not match"));
        let plain = auth.authorize_get(&query("http://localhost:1/callback", "").replace("S256", "plain"), None).await;
        assert_eq!((plain.status, plain.location.is_none()), (400, true));
        let unknown = auth.authorize_get(&query("http://localhost:1/callback", "").replace(&client_id, &format!("{REGISTERED_CLIENT_PREFIX}{}", opaque_token())), None).await;
        assert_eq!((unknown.status, unknown.location.is_none()), (400, true));
        task.abort();
        let rejected = test_auth().register(br#"{"redirect_uris":["javascript:alert(1)"]}"#, None).await;
        assert_eq!(rejected.status, 400, "invalid metadata fails before touching the store");
    }
    #[tokio::test]
    async fn connect_attempts_are_limited_per_flow() {
        let auth = test_auth();
        let flow = PendingFlow { client_id: format!("{REGISTERED_CLIENT_PREFIX}{}", opaque_token()), redirect_uri: "http://localhost:4000/cb".into(), state: "s2".into(), code_challenge: challenge(), resource: auth.base.clone(), scope: "canvas".into(), client_name: None, client_kind: ClientKind::Registered };
        let flow = serde_json::to_string(&flow).unwrap();
        let deleted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marker = deleted.clone();
        let (auth, task) = redis_mock(move |command| match command.first().and_then(Value::as_str) {
            Some("GET") => json!(flow),
            Some("EVAL") => json!(FLOW_MAX_ATTEMPTS + 1),
            Some("DEL") => {
                marker.store(true, std::sync::atomic::Ordering::SeqCst);
                json!(1)
            }
            _ => Value::Null,
        })
        .await;
        let body = format!("flow_id={}&base_url=https%3A%2F%2Fschool.instructure.com&access_token=guess", opaque_token());
        let response = auth.authorize_post(body.as_bytes()).await;
        task.abort();
        let pairs = redirect_pairs(&response);
        assert_eq!(pairs.get("error").map(String::as_str), Some("access_denied"));
        assert_eq!(pairs.get("state").map(String::as_str), Some("s2"));
        assert!(deleted.load(std::sync::atomic::Ordering::SeqCst), "the exhausted flow is destroyed");
        let malformed = test_auth().authorize_post(b"flow_id=..%2Fother&base_url=x&access_token=y").await;
        assert_eq!(malformed.status, 400);
    }
}
