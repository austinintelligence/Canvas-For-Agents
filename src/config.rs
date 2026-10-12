use crate::app::AppError;
use crate::model::{ActiveProfile, ProfileSummary};
use directories::{BaseDirs, ProjectDirs};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;
use uuid::Uuid;
const APP: &str = "canvas-for-agents";
const STORE_RESPONSE_LIMIT: usize = 1024 * 1024;
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ConfigFile {
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileSummary>,
    #[serde(default)]
    pub default_profile: Option<String>,
}
/// Per-user folders, the same shape on every OS:
///
/// | | Linux and macOS (XDG) | Windows |
/// | --- | --- | --- |
/// | config (profiles, credentials, course nicknames) | `$XDG_CONFIG_HOME/canvas-for-agents` (`~/.config/...`) | `%APPDATA%\\canvas-for-agents` |
/// | data (optional snapshots) | `$XDG_DATA_HOME/canvas-for-agents` (`~/.local/share/...`) | `%LOCALAPPDATA%\\canvas-for-agents` |
/// | state (pending plans) | `$XDG_STATE_HOME/canvas-for-agents` (`~/.local/state/...`) | `%LOCALAPPDATA%\\canvas-for-agents\\state` |
///
/// `CANVAS_HOME` puts all three under one folder (portable installs, tests, containers).
pub(crate) struct AppDirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub state: PathBuf,
}
pub(crate) fn app_dirs() -> Option<AppDirs> {
    if let Some(home) = non_empty_env("CANVAS_HOME").map(PathBuf::from) {
        return Some(AppDirs { config: home.join("config"), data: home.join("data"), state: home.join("state") });
    }
    let base = BaseDirs::new()?;
    if cfg!(windows) {
        let local = base.data_local_dir().join(APP);
        return Some(AppDirs { config: base.config_dir().join(APP), data: local.clone(), state: local.join("state") });
    }
    // XDG on every Unix, including macOS, so dotfiles and backups look the same everywhere.
    let xdg = |variable: &str, fallback: &str| non_empty_env(variable).map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| base.home_dir().join(fallback)).join(APP);
    Some(AppDirs { config: xdg("XDG_CONFIG_HOME", ".config"), data: xdg("XDG_DATA_HOME", ".local/share"), state: xdg("XDG_STATE_HOME", ".local/state") })
}
pub fn config_dir() -> Option<PathBuf> {
    app_dirs().map(|dirs| dirs.config)
}
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("profiles.json"))
}
pub fn plans_dir() -> Option<PathBuf> {
    app_dirs().map(|dirs| dirs.state.join("plans"))
}
pub(crate) fn data_dir() -> Option<PathBuf> {
    app_dirs().map(|dirs| dirs.data)
}
/// Earlier versions kept non-secret profiles and course nicknames in platform folders
/// (`com.openai.canvas-lms`, then `canvas-for-agents` under Application Support or AppData).
/// Copy them once so an upgrade keeps profiles and nicknames. Tokens lived in the OS keychain and
/// are deliberately not read: reading them is what caused the approval prompts.
fn migrate_legacy_config(config: &Path) {
    if config.join("profiles.json").exists() || non_empty_env("CANVAS_HOME").is_some() {
        return;
    }
    let candidates = [ProjectDirs::from("com", "openai", "canvas-lms"), ProjectDirs::from("", "", APP)];
    let Some(legacy) = candidates.into_iter().flatten().map(|dirs| dirs.config_dir().to_path_buf()).find(|dir| dir != config && dir.join("profiles.json").is_file()) else {
        return;
    };
    if fs::create_dir_all(config).is_err() {
        return;
    }
    restrict_directory(config);
    for name in ["profiles.json", "student-context.json"] {
        let (from, to) = (legacy.join(name), config.join(name));
        if from.is_file() && !to.exists() && fs::copy(&from, &to).is_ok() {
            restrict_file(&to);
        }
    }
}
pub(crate) fn hosted_store() -> Result<Option<(reqwest::Client, String, String)>, String> {
    for (url_name, token_name) in [("UPSTASH_REDIS_REST_URL", "UPSTASH_REDIS_REST_TOKEN"), ("KV_REST_API_URL", "KV_REST_API_TOKEN")] {
        let url = non_empty_env(url_name);
        let token = non_empty_env(token_name);
        match (url, token) {
            (Some(raw), Some(token)) => {
                let parsed = Url::parse(&raw).map_err(|_| format!("{url_name} is invalid"))?;
                if parsed.scheme() != "https" || parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() || parsed.query().is_some() || parsed.fragment().is_some() || !matches!(parsed.path(), "" | "/") {
                    return Err(format!("{url_name} must be an HTTPS origin"));
                }
                return Ok(Some((hosted_store_client()?, raw.trim_end_matches('/').to_string(), token)));
            }
            (None, None) => {}
            _ => {
                return Err(format!("hosted state needs both {url_name} and {token_name}"));
            }
        }
    }
    Ok(None)
}
/// One process-wide Upstash REST client so warm serverless instances reuse pooled TLS
/// connections instead of building a client (and handshake) per store per request.
/// Hosted functions run a single Tokio runtime for the process lifetime.
fn hosted_store_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(10)).pool_idle_timeout(Duration::from_secs(50)).build().map_err(|_| "could not build the hosted state client".to_string())).clone()
}
pub(crate) async fn hosted_store_result(mut response: reqwest::Response) -> Result<Value, String> {
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "hosted state returned an invalid response".to_string())? {
        if bytes.len() + chunk.len() > STORE_RESPONSE_LIMIT {
            return Err("hosted state response is too large".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: Value = serde_json::from_slice(&bytes).map_err(|_| "hosted state returned invalid JSON".to_string())?;
    if !status.is_success() || body.get("error").is_some() {
        return Err("hosted state rejected the request".to_string());
    }
    Ok(body.get("result").cloned().unwrap_or(Value::Null))
}
pub fn load_file() -> Result<ConfigFile, AppError> {
    let Some(path) = config_path() else {
        return Ok(ConfigFile::default());
    };
    if let Some(config) = path.parent() {
        migrate_legacy_config(config);
    }
    if !path.exists() {
        return Ok(ConfigFile::default());
    }
    let text = fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(AppError::from)
}
pub fn save_file(file: &ConfigFile) -> Result<(), AppError> {
    let Some(path) = config_path() else {
        return Err(AppError::Config("This computer does not provide a profile folder.".to_string()));
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        restrict_directory(parent);
    }
    let text = serde_json::to_string_pretty(file)?;
    let temporary = path.with_extension(format!("json.tmp-{}", Uuid::new_v4()));
    fs::write(&temporary, text)?;
    restrict_file(&temporary);
    if let Err(error) = crate::atomic::replace(&temporary, &path) {
        let _ = fs::remove_file(&temporary);
        return Err(AppError::Io(error));
    }
    restrict_file(&path);
    Ok(())
}
pub fn normalize_base_url(raw: &str) -> Result<String, AppError> {
    let mut url = Url::parse(raw.trim()).map_err(|_| AppError::Config("Enter the full Canvas web address, such as https://your-school.instructure.com.".to_string()))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Config("Canvas web addresses cannot include a username or password.".to_string()));
    }
    if url.scheme() != "https" && !(url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1"))) {
        return Err(AppError::Config("Canvas needs a secure web address.".to_string()));
    }
    // Canvas is served from the origin root; a pasted course or dashboard link keeps only the origin.
    url.set_query(None);
    url.set_fragment(None);
    url.set_path("");
    Ok(url.to_string().trim_end_matches('/').to_string())
}
pub fn load_active() -> Result<Option<ActiveProfile>, AppError> {
    let env_base = non_empty_env("CANVAS_BASE_URL");
    let env_token = non_empty_env("CANVAS_ACCESS_TOKEN");
    let env_profile = non_empty_env("CANVAS_PROFILE");
    if let Some(raw_base) = env_base {
        let base_url = normalize_base_url(&raw_base)?;
        let token = env_token.ok_or_else(|| AppError::Config("CANVAS_BASE_URL is set, but CANVAS_ACCESS_TOKEN is missing.".to_string()))?;
        if token.trim().is_empty() {
            return Err(AppError::Config("CANVAS_ACCESS_TOKEN cannot be empty.".to_string()));
        }
        return Ok(Some(ActiveProfile { name: env_profile.unwrap_or_else(|| "environment".to_string()), base_url, token, user: None, timezone: None }));
    }
    // Environment credentials win before the profile file is parsed, so a damaged file cannot block them.
    let config = load_file()?;
    let name = env_profile.or(config.default_profile).or_else(|| config.profiles.keys().next().cloned());
    let Some(name) = name else {
        return Ok(None);
    };
    let Some(summary) = config.profiles.get(&name) else {
        return Err(AppError::Config(format!("The Canvas profile \"{name}\" is not saved. Run canvas auth setup.")));
    };
    let token = crate::credentials::read(&name)?.ok_or_else(|| AppError::Setup(format!("No Canvas token is saved for \"{name}\". Run canvas auth setup, or set CANVAS_TOKEN_COMMAND.")))?;
    Ok(Some(ActiveProfile { name, base_url: normalize_base_url(&summary.base_url)?, token, user: summary.user.clone(), timezone: summary.timezone.clone() }))
}
pub fn save_profile(profile: &ActiveProfile) -> Result<(), AppError> {
    let mut config = load_file()?;
    config.profiles.insert(profile.name.clone(), ProfileSummary { name: profile.name.clone(), base_url: profile.base_url.clone(), user: profile.user.clone(), timezone: profile.timezone.clone() });
    config.default_profile = Some(profile.name.clone());
    save_file(&config)?;
    crate::credentials::write(&profile.name, &profile.token)
}
pub fn remove_profile(name: &str) -> Result<(), AppError> {
    crate::credentials::remove(name)?;
    let mut config = load_file()?;
    config.profiles.remove(name);
    if config.default_profile.as_deref() == Some(name) {
        config.default_profile = config.profiles.keys().next().cloned();
    }
    save_file(&config)?;
    Ok(())
}
pub fn set_default(name: &str) -> Result<(), AppError> {
    let mut config = load_file()?;
    if !config.profiles.contains_key(name) {
        return Err(AppError::Config(format!("There is no saved Canvas profile named \"{name}\".")));
    }
    config.default_profile = Some(name.to_string());
    save_file(&config)
}
pub fn profiles() -> Result<Vec<ProfileSummary>, AppError> {
    Ok(load_file()?.profiles.into_values().collect())
}
pub fn active_summary() -> Result<Option<ProfileSummary>, AppError> {
    let config = load_file()?;
    if let Some(raw_base) = non_empty_env("CANVAS_BASE_URL") {
        return Ok(Some(ProfileSummary { name: non_empty_env("CANVAS_PROFILE").unwrap_or_else(|| "environment".to_string()), base_url: normalize_base_url(&raw_base)?, user: None, timezone: None }));
    }
    let name = non_empty_env("CANVAS_PROFILE").or(config.default_profile).or_else(|| config.profiles.keys().next().cloned());
    Ok(name.and_then(|name| config.profiles.get(&name).cloned()))
}
fn non_empty_env(name: &str) -> Option<String> {
    non_empty_value(env::var(name).ok())
}
fn non_empty_value(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}
fn restrict_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o600);
            let _ = fs::set_permissions(path, permissions);
        }
    }
}
fn restrict_directory(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o700);
            let _ = fs::set_permissions(path, permissions);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::non_empty_value;
    #[test]
    fn pasted_canvas_links_reduce_to_the_school_origin() {
        assert_eq!(super::normalize_base_url("https://school.instructure.com/courses/123/assignments?x=1#top").unwrap(), "https://school.instructure.com");
        assert_eq!(super::normalize_base_url(" https://School.Instructure.com/ ").unwrap(), "https://school.instructure.com");
        assert!(super::normalize_base_url("http://school.instructure.com").is_err(), "plain http is only allowed for loopback");
        assert!(super::normalize_base_url("https://user:pass@school.instructure.com").is_err());
    }
    #[test]
    fn blank_environment_values_are_not_configuration() {
        assert_eq!(non_empty_value(Some(String::new())), None);
        assert_eq!(non_empty_value(Some("  ".to_string())), None);
        assert_eq!(non_empty_value(Some("https://canvas.example".to_string())), Some("https://canvas.example".to_string()));
    }
}
