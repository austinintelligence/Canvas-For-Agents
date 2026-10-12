//! Canvas access tokens, stored without an OS keychain so every platform behaves the same and
//! nothing prompts. Sources, in order:
//!
//! 1. `CANVAS_TOKEN_COMMAND`: a command that prints the token (for example `pass show canvas`,
//!    `secret-tool lookup service canvas`, or `op read op://Personal/Canvas/token`). Nothing is stored.
//! 2. `credentials.json` in the config folder, owner-only (`0600` inside a `0700` folder), the same
//!    model `gh`, `aws`, and `ssh` use. On Windows the per-user profile folder provides the isolation.
//!
//! `CANVAS_ACCESS_TOKEN` (with `CANVAS_BASE_URL`) is handled by `config::load_active` and wins over both.
use crate::app::AppError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

const FILE_NAME: &str = "credentials.json";

#[derive(Default, Deserialize, Serialize)]
struct CredentialFile {
    #[serde(default)]
    tokens: BTreeMap<String, String>,
}

pub fn path() -> Option<PathBuf> {
    crate::config::config_dir().map(|dir| dir.join(FILE_NAME))
}

/// The token for `profile`, from `CANVAS_TOKEN_COMMAND` when set, otherwise the credentials file.
pub fn read(profile: &str) -> Result<Option<String>, AppError> {
    if let Some(command) = std::env::var("CANVAS_TOKEN_COMMAND").ok().filter(|value| !value.trim().is_empty()) {
        return run_token_command(&command, profile).map(Some);
    }
    let Some(path) = path() else {
        return Ok(None);
    };
    Ok(read_file(&path)?.tokens.remove(profile).filter(|token| !token.trim().is_empty()))
}

pub fn write(profile: &str, token: &str) -> Result<(), AppError> {
    let path = path().ok_or_else(|| AppError::Config("This computer does not provide a config folder.".to_string()))?;
    let mut file = read_or_set_aside(&path)?;
    file.tokens.insert(profile.to_string(), token.to_string());
    write_file(&path, &file)
}

pub fn remove(profile: &str) -> Result<(), AppError> {
    let Some(path) = path() else {
        return Ok(());
    };
    let mut file = read_or_set_aside(&path)?;
    if file.tokens.remove(profile).is_some() {
        write_file(&path, &file)?;
    }
    Ok(())
}

/// Where the token for `profile` would come from, for `canvas auth status`. Never reveals the token.
pub fn source(profile: &str) -> &'static str {
    if std::env::var("CANVAS_TOKEN_COMMAND").is_ok_and(|value| !value.trim().is_empty()) {
        return "CANVAS_TOKEN_COMMAND";
    }
    match path().map(|path| read_file(&path).map(|file| file.tokens.contains_key(profile))) {
        Some(Ok(true)) => "credentials file",
        _ => "missing",
    }
}

/// For writes: a damaged file must not block setup or logout. Keep it as `.bak` and start fresh.
fn read_or_set_aside(path: &Path) -> Result<CredentialFile, AppError> {
    match read_file(path) {
        Err(AppError::Setup(_)) => {
            let _ = fs::rename(path, path.with_extension("json.bak"));
            Ok(CredentialFile::default())
        }
        other => other,
    }
}

fn read_file(path: &Path) -> Result<CredentialFile, AppError> {
    match fs::read_to_string(path) {
        Ok(text) => {
            // Re-tighten permissions if something loosened them; the token must stay owner-only.
            restrict(path, 0o600);
            serde_json::from_str(&text).map_err(|_| AppError::Setup(format!("{} is not valid JSON. Remove it and run canvas auth setup.", path.display())))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(CredentialFile::default()),
        Err(error) => Err(AppError::Io(error)),
    }
}

fn write_file(path: &Path, file: &CredentialFile) -> Result<(), AppError> {
    let parent = path.parent().ok_or_else(|| AppError::Config("The credentials path has no folder.".to_string()))?;
    fs::create_dir_all(parent)?;
    restrict(parent, 0o700);
    let temporary = path.with_extension(format!("json.tmp-{}", Uuid::new_v4()));
    // Created owner-only from the first byte, so the token is never briefly world-readable.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options.open(&temporary).and_then(|mut handle| {
        handle.write_all(&serde_json::to_vec_pretty(file).unwrap_or_default())?;
        handle.sync_all()
    });
    if let Err(error) = result.and_then(|()| crate::atomic::replace(&temporary, path)) {
        let _ = fs::remove_file(&temporary);
        return Err(AppError::Io(error));
    }
    restrict(path, 0o600);
    Ok(())
}

/// How long a password manager may take to print the token before it is treated as stuck.
const TOKEN_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

fn run_token_command(command: &str, profile: &str) -> Result<String, AppError> {
    run_token_command_with_timeout(command, profile, TOKEN_COMMAND_TIMEOUT)
}

fn run_token_command_with_timeout(command: &str, profile: &str, timeout: std::time::Duration) -> Result<String, AppError> {
    use std::io::Read;
    use std::process::Stdio;
    #[cfg(windows)]
    let mut process = {
        use std::os::windows::process::CommandExt;
        // raw_arg: cmd.exe does not understand Rust's \" escaping, so pass the command line verbatim.
        let mut process = Command::new("cmd");
        process.arg("/C").raw_arg(command);
        process
    };
    #[cfg(not(windows))]
    let mut process = {
        let mut process = Command::new("sh");
        process.args(["-c", command]);
        process
    };
    // No stdin: a command that prompts fails fast instead of waiting on the MCP stdio stream.
    let mut child = process.env("CANVAS_PROFILE_NAME", profile).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|error| AppError::Setup(format!("CANVAS_TOKEN_COMMAND could not start: {error}")))?;
    let mut stdout = child.stdout.take().ok_or_else(|| AppError::Setup("CANVAS_TOKEN_COMMAND output was unavailable.".to_string()))?;
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output);
        output
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Setup(format!("CANVAS_TOKEN_COMMAND did not finish within {} seconds. Unlock your password manager or check the command.", timeout.as_secs())));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(error) => return Err(AppError::Setup(format!("CANVAS_TOKEN_COMMAND could not be waited on: {error}"))),
        }
    };
    let output = reader.join().unwrap_or_default();
    if !status.success() {
        // stderr is not captured: a secret manager may print sensitive context there.
        return Err(AppError::Setup(format!("CANVAS_TOKEN_COMMAND failed with {status}.")));
    }
    let text = String::from_utf8(output).map_err(|_| AppError::Setup("CANVAS_TOKEN_COMMAND printed something that is not text.".to_string()))?;
    // Password managers may print more than the secret; the token is the first non-empty line.
    text.lines().map(str::trim).find(|line| !line.is_empty()).map(ToOwned::to_owned).ok_or_else(|| AppError::Setup("CANVAS_TOKEN_COMMAND printed nothing.".to_string()))
}

#[allow(unused_variables)]
fn restrict(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn tokens_round_trip_owner_only_and_never_leave_temporary_files() {
        let dir = TempDir::new();
        let path = dir.path().join("config").join(FILE_NAME);
        let mut file = CredentialFile::default();
        file.tokens.insert("default".into(), "1234~secret".into());
        write_file(&path, &file).unwrap();
        assert_eq!(read_file(&path).unwrap().tokens.get("default").map(String::as_str), Some("1234~secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary files are left behind");
    }

    #[cfg(unix)]
    #[test]
    fn loosened_permissions_are_tightened_on_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, r#"{"tokens":{"default":"x"}}"#).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        read_file(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn token_command_output_is_trimmed_and_failures_do_not_echo_output() {
        assert_eq!(run_token_command("printf '  tok-123\\n'", "default").unwrap(), "tok-123");
        assert_eq!(run_token_command("printf %s \"$CANVAS_PROFILE_NAME\"", "school").unwrap(), "school");
        let error = run_token_command("echo leaked-secret >&2; exit 3", "default").unwrap_err().to_string();
        assert!(!error.contains("leaked-secret"), "{error}");
        assert!(run_token_command("true", "default").is_err(), "empty output is an error");
        assert_eq!(run_token_command("printf '\\n  tok-1  \\nextra line\\n'", "default").unwrap(), "tok-1", "first non-empty line only");
        let started = std::time::Instant::now();
        let stuck = run_token_command_with_timeout("sleep 5", "default", std::time::Duration::from_millis(200)).unwrap_err().to_string();
        assert!(stuck.contains("did not finish") && started.elapsed() < std::time::Duration::from_secs(3), "{stuck}");
    }

    #[test]
    fn a_damaged_credentials_file_does_not_block_setup() {
        let dir = TempDir::new();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, "not json").unwrap();
        assert!(read_file(&path).is_err());
        assert!(read_or_set_aside(&path).unwrap().tokens.is_empty());
        assert!(path.with_extension("json.bak").exists(), "the damaged file is kept for inspection");
    }
}
