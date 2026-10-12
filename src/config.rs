//! Profiles (non-secret), folders, and per-profile settings.
//!
//! | | Linux and macOS (XDG) | Windows |
//! | --- | --- | --- |
//! | config (profiles, credentials) | `$XDG_CONFIG_HOME/canvas-for-agents` | `%APPDATA%\canvas-for-agents` |
//! | state (snapshot, plans, audit) | `$XDG_STATE_HOME/canvas-for-agents` | `%LOCALAPPDATA%\canvas-for-agents\state` |
//!
//! `CANVAS_HOME` puts both under one folder (portable installs, tests, containers).
use crate::err::{Code, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const APP: &str = "canvas-for-agents";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ConfigFile {
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    #[serde(default)]
    pub default_profile: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Profile {
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    /// Course nicknames: `bio` → a course id, code, or name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
    /// Canvas writes stay off until a person turns them on from a terminal.
    #[serde(default)]
    pub writes: bool,
}

/// The profile a command runs against. The token is resolved lazily, only when Canvas is called.
#[derive(Clone, Debug)]
pub struct Active {
    pub profile: Profile,
    /// `Some` when credentials came from the environment (no profile file involved).
    pub env_token: Option<String>,
}

impl Active {
    pub fn token(&self) -> Result<String> {
        if let Some(token) = &self.env_token {
            return Ok(token.clone());
        }
        crate::credentials::read(&self.profile.name)?.ok_or_else(|| Error::auth_required(format!("No Canvas token is saved for profile \"{}\".", self.profile.name)))
    }
    pub fn writes_allowed(&self) -> bool {
        !read_only_env() && (self.profile.writes || self.env_token.is_some() && env_flag("CANVAS_ALLOW_WRITES"))
    }
}

pub struct Dirs {
    pub config: PathBuf,
    pub state: PathBuf,
}

pub fn dirs() -> Option<Dirs> {
    if let Some(home) = non_empty_env("CANVAS_HOME").map(PathBuf::from) {
        return Some(Dirs { config: home.join("config"), state: home.join("state") });
    }
    if cfg!(windows) {
        let roaming = non_empty_env("APPDATA").map(PathBuf::from)?;
        let local = non_empty_env("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| roaming.clone());
        return Some(Dirs { config: roaming.join(APP), state: local.join(APP).join("state") });
    }
    #[allow(deprecated)]
    let home = env::home_dir()?;
    let xdg = |variable: &str, fallback: &str| non_empty_env(variable).map(PathBuf::from).filter(|path| path.is_absolute()).unwrap_or_else(|| home.join(fallback)).join(APP);
    Some(Dirs { config: xdg("XDG_CONFIG_HOME", ".config"), state: xdg("XDG_STATE_HOME", ".local/state") })
}

pub fn config_dir() -> Option<PathBuf> {
    dirs().map(|dirs| dirs.config)
}

fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("profiles.json"))
}

/// Per-profile state folder (snapshot, plans, audit log).
pub fn state_dir(profile: &str) -> Option<PathBuf> {
    dirs().map(|dirs| dirs.state.join(safe_name(profile)))
}

/// Writable fallback when the state folder is read-only (Codex's default sandbox allows $TMPDIR).
pub fn fallback_state_dir(profile: &str) -> PathBuf {
    let user = env::var("USER").or_else(|_| env::var("USERNAME")).unwrap_or_else(|_| "user".into());
    env::temp_dir().join(format!("{APP}-{}", safe_name(&user))).join(safe_name(profile))
}

fn safe_name(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if cleaned.is_empty() { "default".into() } else { cleaned }
}

pub fn load_file() -> Result<ConfigFile> {
    let Some(path) = config_path() else {
        return Ok(ConfigFile::default());
    };
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|_| Error::new(Code::Usage, format!("{} is not valid JSON.", path.display())).fix("Fix or delete the file, then run `canvas auth setup`.")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(ConfigFile::default()),
        Err(error) => Err(error.into()),
    }
}

pub fn save_file(file: &ConfigFile) -> Result<()> {
    let path = config_path().ok_or_else(|| Error::internal("This computer does not provide a config folder."))?;
    write_owner_only(&path, &serde_json::to_vec_pretty(file)?)
}

/// Owner-only atomic write: the file is `0600` from its first byte and replaced in one step.
pub fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| Error::internal("path has no folder"))?;
    fs::create_dir_all(parent)?;
    restrict(parent, 0o700);
    let temporary = path.with_extension(format!("tmp-{}", crate::util::random_hex(6)));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options.open(&temporary).and_then(|mut handle| {
        handle.write_all(bytes)?;
        handle.sync_all()
    });
    if let Err(error) = result.and_then(|()| crate::atomic::replace(&temporary, path)) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

#[allow(unused_variables)]
pub fn restrict(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
}

/// Files an agent may send to Canvas (text files, uploads): never Canvas's own config or state,
/// and never anything inside a hidden folder or hidden file (~/.ssh, ~/.aws, .env, …).
pub fn check_sendable_path(path: &Path) -> Result<PathBuf> {
    let absolute = fs::canonicalize(path).map_err(|_| Error::usage(format!("{} does not exist.", path.display())))?;
    let hidden = absolute.components().any(|c| matches!(c, std::path::Component::Normal(name) if name.to_string_lossy().starts_with('.')));
    let canvas_dirs = dirs().map(|d| [d.config, d.state]).into_iter().flatten().chain([env::temp_dir().join(APP)]).filter_map(|d| fs::canonicalize(&d).ok());
    let inside_canvas = canvas_dirs.into_iter().any(|d| absolute.starts_with(&d)) || absolute.to_string_lossy().contains(APP);
    if hidden || inside_canvas {
        return Err(Error::new(Code::PermissionDenied, format!("{} is private (a hidden or Canvas-for-Agents file) and cannot be sent to Canvas.", path.display())).fix("Copy the content into a normal file in the project folder."));
    }
    Ok(absolute)
}

pub fn normalize_base_url(raw: &str) -> Result<String> {
    let invalid = || Error::new(Code::Usage, "Enter the full Canvas web address, such as https://your-school.instructure.com.");
    let raw = raw.trim();
    let raw = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let mut url = url::Url::parse(&raw).map_err(|_| invalid())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::new(Code::Usage, "Canvas web addresses cannot include a username or password."));
    }
    if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback(url.host_str().unwrap_or(""))) {
        return Err(Error::new(Code::Usage, "Canvas needs a secure (https) web address."));
    }
    if url.host_str().is_none() {
        return Err(invalid());
    }
    // Canvas is served from the origin root; a pasted course link keeps only the origin.
    url.set_query(None);
    url.set_fragment(None);
    url.set_path("");
    Ok(url.to_string().trim_end_matches('/').to_string())
}

pub fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// The active profile: `CANVAS_BASE_URL` + `CANVAS_ACCESS_TOKEN`, else `CANVAS_PROFILE`, else the default.
pub fn load_active(requested: Option<&str>) -> Result<Active> {
    if requested.is_none()
        && let Some(raw_base) = non_empty_env("CANVAS_BASE_URL")
    {
        let base_url = normalize_base_url(&raw_base)?;
        let token = non_empty_env("CANVAS_ACCESS_TOKEN").ok_or_else(|| Error::auth_required("CANVAS_BASE_URL is set, but CANVAS_ACCESS_TOKEN is missing."))?;
        let name = non_empty_env("CANVAS_PROFILE").unwrap_or_else(|| "environment".into());
        let saved = load_file().ok().and_then(|file| file.profiles.get(&name).cloned());
        let mut profile = saved.unwrap_or_default();
        profile.name = name;
        profile.base_url = base_url;
        return Ok(Active { profile, env_token: Some(token) });
    }
    let file = load_file()?;
    let name = requested.map(str::to_string).or_else(|| non_empty_env("CANVAS_PROFILE")).or(file.default_profile.clone()).or_else(|| file.profiles.keys().next().cloned());
    let Some(name) = name else {
        return Err(Error::auth_required("Canvas is not set up on this computer yet."));
    };
    let mut profile = file.profiles.get(&name).cloned().ok_or_else(|| Error::auth_required(format!("The Canvas profile \"{name}\" is not saved.")))?;
    profile.base_url = normalize_base_url(&profile.base_url)?;
    Ok(Active { profile, env_token: None })
}

pub fn update_profile(name: &str, change: impl FnOnce(&mut Profile)) -> Result<()> {
    let mut file = load_file()?;
    let profile = file.profiles.get_mut(name).ok_or_else(|| Error::new(Code::NotFound, format!("There is no saved Canvas profile named \"{name}\".")))?;
    change(profile);
    save_file(&file)
}

pub fn save_profile(profile: Profile, token: &str) -> Result<()> {
    let mut file = load_file()?;
    let name = profile.name.clone();
    let previous = file.profiles.remove(&name);
    let profile = Profile { aliases: previous.as_ref().map(|p| p.aliases.clone()).unwrap_or_default(), writes: previous.is_some_and(|p| p.writes), ..profile };
    file.profiles.insert(name.clone(), profile);
    file.default_profile = Some(name.clone());
    save_file(&file)?;
    crate::credentials::write(&name, token)
}

pub fn remove_profile(name: &str) -> Result<()> {
    crate::credentials::remove(name)?;
    let mut file = load_file()?;
    file.profiles.remove(name);
    if file.default_profile.as_deref() == Some(name) {
        file.default_profile = file.profiles.keys().next().cloned();
    }
    save_file(&file)
}

pub fn set_default(name: &str) -> Result<()> {
    let mut file = load_file()?;
    if !file.profiles.contains_key(name) {
        return Err(Error::new(Code::NotFound, format!("There is no saved Canvas profile named \"{name}\".")));
    }
    file.default_profile = Some(name.to_string());
    save_file(&file)
}

pub fn non_empty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn env_flag(name: &str) -> bool {
    non_empty_env(name).is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes" | "on"))
}

pub fn read_only_env() -> bool {
    env_flag("CANVAS_READ_ONLY")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_canvas_links_reduce_to_the_school_origin() {
        assert_eq!(normalize_base_url("https://school.instructure.com/courses/123/assignments?x=1#top").unwrap(), "https://school.instructure.com");
        assert_eq!(normalize_base_url(" https://School.Instructure.com/ ").unwrap(), "https://school.instructure.com");
        assert_eq!(normalize_base_url("school.instructure.com").unwrap(), "https://school.instructure.com");
        assert!(normalize_base_url("http://school.instructure.com").is_err(), "plain http is only allowed for loopback");
        assert!(normalize_base_url("https://user:pass@school.instructure.com").is_err());
    }

    #[test]
    fn profile_names_cannot_escape_the_state_folder() {
        assert_eq!(safe_name("../../etc"), "______etc");
        assert_eq!(safe_name(""), "default");
    }
}
