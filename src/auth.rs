//! Sign-in. The token is typed by the person on a loopback-only page (or a hidden terminal prompt)
//! and never passes through an agent's chat.
use crate::canvas::{fetch, http::Client};
use crate::cli::AuthCommand;
use crate::config::{self, Profile};
use crate::err::{Code, Error, Result};
use std::io::{IsTerminal, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

pub fn run(command: AuthCommand) -> Result<String> {
    match command {
        AuthCommand::Setup { profile, no_open } => setup(profile.unwrap_or_else(|| "default".into()), no_open),
        AuthCommand::Login { profile, url } => {
            let base_url = config::normalize_base_url(&url)?;
            let token = if std::io::stdin().is_terminal() {
                rpassword::prompt_password("Canvas access token (hidden): ")?
            } else {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text)?;
                text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
            };
            connect(profile.unwrap_or_else(|| "default".into()), base_url, token.trim().to_string())
        }
        AuthCommand::Status => status(),
        AuthCommand::List => {
            let file = config::load_file()?;
            if file.profiles.is_empty() {
                return Ok("No Canvas profiles saved. Run `canvas auth setup`.\n".into());
            }
            Ok(file.profiles.values().map(|p| format!("{}{} — {}\n", p.name, if file.default_profile.as_ref() == Some(&p.name) { " (default)" } else { "" }, p.base_url)).collect())
        }
        AuthCommand::Use { profile } => {
            config::set_default(&profile)?;
            Ok(format!("Canvas will use profile \"{profile}\".\n"))
        }
        AuthCommand::Logout { profile } => {
            let name = profile.unwrap_or_else(|| "default".into());
            config::remove_profile(&name)?;
            crate::store::Store::open(&name).clear();
            Ok(format!("Removed Canvas profile \"{name}\" and its saved data. Revoke the token in Canvas too.\n"))
        }
    }
}

/// Verify the token against Canvas, then save the profile and token (owner-only).
fn connect(name: String, base_url: String, token: String) -> Result<String> {
    if token.is_empty() {
        return Err(Error::usage("The access token was empty."));
    }
    let client = Client::new(&base_url, token.clone())?;
    let user = fetch::user(&client)?;
    config::save_profile(Profile { name: name.clone(), base_url, user: Some(user.name.clone()), timezone: user.tz.clone(), ..Default::default() }, &token)?;
    crate::store::Store::open(&name).clear();
    Ok(format!("Signed in to Canvas as {} (profile \"{name}\"). Canvas writes are OFF; turn them on with `canvas config writes on` if you want agents to submit or post after your approval.\n", if user.name.is_empty() { "the current user" } else { &user.name }))
}

fn status() -> Result<String> {
    let active = match config::load_active(None) {
        Ok(active) => active,
        Err(error) if error.code == Code::AuthRequired => return Ok(format!("Canvas is not set up: {}\nRun `canvas auth setup`.\n", error.message)),
        Err(error) => return Err(error),
    };
    let source = if active.env_token.is_some() { "CANVAS_ACCESS_TOKEN" } else { crate::credentials::source(&active.profile.name) };
    let mut out = format!(
        "Profile: {}\nCanvas: {}\nUser: {}\nToken: {source}\nWrites: {}\n",
        active.profile.name,
        active.profile.base_url,
        active.profile.user.as_deref().unwrap_or("unknown"),
        if config::read_only_env() {
            "off (CANVAS_READ_ONLY)"
        } else if active.writes_allowed() {
            "on"
        } else {
            "off"
        }
    );
    if source == "missing" {
        out.push_str("No token is saved for this profile. Run `canvas auth setup`.\n");
    }
    Ok(out)
}

fn setup(profile: String, no_open: bool) -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    let nonce = crate::util::random_hex(16);
    let link = format!("http://{address}/?nonce={nonce}");
    println!("Open this page on this computer to connect Canvas:\n  {link}\nIt stays on this computer and closes after the connection is saved.");
    let _ = std::io::stdout().flush();
    if !no_open {
        open_browser(&link);
    }
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + Duration::from_secs(900);
    loop {
        if Instant::now() > deadline {
            return Err(Error::new(Code::Usage, "The setup page expired. Run `canvas auth setup` again."));
        }
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let Some((method, path, body)) = read_request(&mut stream) else {
            respond(&mut stream, 400, &page(Some("That request was incomplete."), &nonce));
            continue;
        };
        let parsed = url::Url::parse(&format!("http://localhost{path}")).ok();
        let nonce_ok = parsed.as_ref().is_some_and(|u| u.query_pairs().any(|(k, v)| k == "nonce" && v == nonce.as_str()));
        if !nonce_ok {
            respond(&mut stream, 403, "This setup link is no longer valid.");
            continue;
        }
        let route = parsed.as_ref().map(|u| u.path().to_string()).unwrap_or_default();
        match (method.as_str(), route.as_str()) {
            ("GET", "/") => respond(&mut stream, 200, &page(None, &nonce)),
            ("POST", "/save") => {
                let form: std::collections::BTreeMap<String, String> = url::form_urlencoded::parse(&body).into_owned().collect();
                let outcome = config::normalize_base_url(form.get("url").map(String::as_str).unwrap_or("")).and_then(|base| connect(profile.clone(), base, form.get("token").cloned().unwrap_or_default().trim().to_string()));
                match outcome {
                    Ok(message) => {
                        respond(&mut stream, 200, "<!doctype html><meta charset=utf-8><title>Connected</title><body style='font:16px system-ui;max-width:34rem;margin:4rem auto'><h1>Canvas is connected</h1><p>You can close this page and go back to your agent.</p>");
                        return Ok(message);
                    }
                    Err(error) => respond(&mut stream, 400, &page(Some(&error.message), &nonce)),
                }
            }
            _ => respond(&mut stream, 404, "Not found."),
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break index + 4;
        }
        if bytes.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..header_end]).to_string();
    let mut lines = head.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, path) = (first.next()?.to_ascii_uppercase(), first.next()?.to_string());
    let length: usize = lines.find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse().ok())).unwrap_or(0);
    if length > 32 * 1024 {
        return None;
    }
    while bytes.len() < header_end + length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    Some((method, path, bytes[header_end..header_end + length].to_vec()))
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        _ => "Not Found",
    };
    let response = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(response.as_bytes());
}

fn page(error: Option<&str>, nonce: &str) -> String {
    let message = error.map(|e| format!("<p class=error>{}</p>", escape(e))).unwrap_or_default();
    format!(
        "<!doctype html><html><head><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>Connect Canvas</title><style>body{{font:16px system-ui;max-width:34rem;margin:4rem auto;padding:0 1rem;color:#202124}}label{{display:block;margin:1rem 0 .35rem;font-weight:600}}input{{box-sizing:border-box;width:100%;padding:.7rem;border:1px solid #bbb;border-radius:.4rem;font:inherit}}button{{margin-top:1.2rem;padding:.7rem 1rem;border:0;border-radius:.4rem;background:#1264a3;color:white;font:inherit}}.error{{padding:.7rem;background:#fff1f0;color:#9c1c16;border-radius:.4rem}}</style></head><body><h1>Connect Canvas</h1><p>Enter your school's Canvas address and an access token from Account → Settings → New Access Token. This page stays on your computer.</p>{message}<form method=post action='/save?nonce={nonce}'><label for=url>Canvas website</label><input id=url name=url placeholder='https://your-school.instructure.com' required><label for=token>Access token</label><input id=token name=token type=password autocomplete=off required><button type=submit>Save connection</button></form></body></html>",
        nonce = escape(nonce)
    )
}

fn escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = std::process::Command::new("open").arg(url).status();
    #[cfg(target_os = "windows")]
    let command = std::process::Command::new("explorer.exe").arg(url).status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = std::process::Command::new("xdg-open").arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    let _ = command;
}
