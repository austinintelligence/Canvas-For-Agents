use crate::app::AppError;
use std::process::{Command, Stdio};
use url::Url;
pub fn open_secret_url(url: &str) -> Result<(), AppError> {
    if url.trim().is_empty() {
        return Err(browser_open_error());
    }
    let parsed = Url::parse(url).map_err(|_| browser_open_error())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return Err(browser_open_error());
    }
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).status();
    #[cfg(target_os = "windows")]
    let status = Command::new("explorer.exe").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let status = status.map_err(|_| browser_open_error())?;
    if status.success() { Ok(()) } else { Err(browser_open_error()) }
}
fn browser_open_error() -> AppError {
    AppError::Config("Canvas could not open a browser session.".to_string())
}
