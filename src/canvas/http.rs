//! The Canvas HTTP client: synchronous, at most four parallel requests, adaptive to Canvas's
//! rate-limit headers, token sent only to the configured Canvas origin.
use crate::err::{Code, Error, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_BODY: u64 = 48 * 1024 * 1024;
const MAX_ATTEMPTS: u32 = 3;
/// Canvas's leaky bucket starts throttling near 600 of 800 units; stay well clear.
const LOW_WATER: f64 = 300.0;

pub struct Client {
    agent: ureq::Agent,
    base: url::Url,
    token: String,
    remaining: Mutex<Option<f64>>,
    pub requests: AtomicU32,
    pub bytes: AtomicU64,
    trace: bool,
}

pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub next: Option<String>,
    pub body: Vec<u8>,
}

impl Client {
    pub fn new(base_url: &str, token: String) -> Result<Self> {
        let base = url::Url::parse(base_url).map_err(|_| Error::usage("The saved Canvas address is not valid."))?;
        let agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).user_agent(format!("canvas-for-agents/{} (+https://github.com/austinintelligence/Canvas-For-Agents)", env!("CARGO_PKG_VERSION"))).timeout_connect(Some(Duration::from_secs(10))).timeout_global(Some(Duration::from_secs(60))).build().new_agent();
        Ok(Self { agent, base, token, remaining: Mutex::new(None), requests: AtomicU32::new(0), bytes: AtomicU64::new(0), trace: crate::config::non_empty_env("CANVAS_TRACE").is_some() })
    }

    pub fn base_url(&self) -> &url::Url {
        &self.base
    }

    /// How many requests may run at once right now.
    pub fn concurrency(&self) -> usize {
        match *self.remaining.lock().unwrap() {
            Some(left) if left < LOW_WATER => 1,
            _ => 4,
        }
    }

    pub fn url(&self, path: &str, query: &[(&str, String)]) -> Result<url::Url> {
        let mut url = self.base.join(path).map_err(|_| Error::internal(format!("bad Canvas path {path}")))?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in query {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let response = self.request("GET", self.url(path, query)?, None, None)?;
        decode(&response.body)
    }

    /// Every page of a list endpoint, following `Link: rel="next"` on the same origin, up to `cap` items.
    pub fn get_all<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)], cap: usize) -> Result<(Vec<T>, bool)> {
        let mut items = Vec::new();
        let mut url = Some(self.url(path, query)?);
        while let Some(current) = url.take() {
            let response = self.request("GET", current, None, None)?;
            let page: Vec<T> = decode(&response.body)?;
            items.extend(page);
            if items.len() >= cap {
                items.truncate(cap);
                return Ok((items, response.next.is_some()));
            }
            url = match response.next.as_deref().map(url::Url::parse) {
                None => None,
                Some(Ok(next)) if self.same_origin(&next) => Some(next),
                // Behind some proxies Canvas emits http:// or another port for the same host: rebase it.
                Some(Ok(next)) if next.host_str() == self.base.host_str() => {
                    let mut rebased = self.url(next.path(), &[])?;
                    rebased.set_query(next.query());
                    Some(rebased)
                }
                _ => return Err(Error::new(Code::Unavailable, "Canvas returned a pagination link to another site; the list may be incomplete.")),
            };
        }
        Ok((items, false))
    }

    /// GET with `If-None-Match`; `Ok(None)` means 304 Not Modified.
    pub fn get_if_changed(&self, path: &str, query: &[(&str, String)], etag: Option<&str>) -> Result<Option<Response>> {
        let response = self.request("GET", self.url(path, query)?, None, etag)?;
        Ok((response.status != 304).then_some(response))
    }

    pub fn graphql(&self, query: &str, variables: Value) -> Result<GraphQl> {
        let body = serde_json::to_vec(&serde_json::json!({ "query": query, "variables": variables }))?;
        let response = self.request("POST", self.url("/api/graphql", &[])?, Some(body), None)?;
        decode(&response.body)
    }

    /// A Canvas write. Never retried: a failure after sending may still have been applied, and
    /// the caller decides between "rejected" and "uncertain" from the error code.
    pub fn write(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        let url = self.url(path, &[])?;
        if !self.same_origin(&url) {
            return Err(Error::internal("refusing to send the Canvas token to another origin"));
        }
        if crate::config::non_empty_env("CODEX_SANDBOX_NETWORK_DISABLED").is_some() {
            return Err(network_blocked());
        }
        let response = self.once(method, &url, Some(&serde_json::to_vec(body)?), None)?;
        if response.body.is_empty() {
            return Ok(Value::Null);
        }
        decode(&response.body)
    }

    /// Follow a Canvas API URL returned by Canvas itself (e.g. an upload confirmation), same origin only.
    pub fn get_url(&self, url: &url::Url) -> Result<Value> {
        let response = self.request("GET", url.clone(), None, None)?;
        decode(&response.body)
    }

    pub fn same_origin(&self, url: &url::Url) -> bool {
        url.scheme() == self.base.scheme() && url.host_str() == self.base.host_str() && url.port_or_known_default() == self.base.port_or_known_default()
    }

    /// Download a Canvas file to `dest`. The token goes only to the Canvas origin; storage
    /// redirects are followed without it, to public https hosts only.
    pub fn download(&self, start: &url::Url, dest: &std::path::Path) -> Result<u64> {
        let loopback_canvas = crate::config::is_loopback(self.base.host_str().unwrap_or(""));
        let mut url = start.clone();
        for _ in 0..6 {
            let same = self.same_origin(&url);
            if !same {
                check_transfer_url(&url, loopback_canvas)?;
            }
            let mut request = self.agent.get(url.as_str()).config().timeout_global(Some(Duration::from_secs(1800))).build();
            if same {
                request = request.header("Authorization", &format!("Bearer {}", self.token));
            }
            self.requests.fetch_add(1, Ordering::Relaxed);
            let mut response = request.call().map_err(transport_error)?;
            let status = response.status().as_u16();
            if (300..400).contains(&status) {
                let location = response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| Error::new(Code::Unavailable, "Canvas sent a file redirect without a destination."))?;
                url = url.join(location).map_err(|_| Error::new(Code::Unavailable, "Canvas sent an invalid file redirect."))?;
                continue;
            }
            if !(200..300).contains(&status) {
                let body = response.body_mut().with_config().limit(64 * 1024).read_to_vec().unwrap_or_default();
                return Err(status_error(status, &body, ""));
            }
            let partial = dest.with_extension(format!("partial-{}", crate::util::random_hex(4)));
            let mut file = std::fs::File::create(&partial)?;
            let copied = std::io::copy(&mut response.body_mut().with_config().limit(1024 * 1024 * 1024).reader(), &mut file);
            drop(file);
            match copied {
                Ok(bytes) => {
                    crate::atomic::replace(&partial, dest)?;
                    return Ok(bytes);
                }
                Err(error) => {
                    let _ = std::fs::remove_file(&partial);
                    return Err(Error::new(Code::Unavailable, format!("The download was interrupted ({error}).")));
                }
            }
        }
        Err(Error::new(Code::Unavailable, "Canvas redirected the download too many times."))
    }

    /// Send file bytes to the storage URL Canvas handed out (no Canvas token; public hosts only
    /// unless Canvas itself is on loopback, as in tests).
    pub fn upload(&self, url: &url::Url, content_type: &str, body: Vec<u8>) -> Result<(u16, Option<String>, Vec<u8>)> {
        let loopback_canvas = crate::config::is_loopback(self.base.host_str().unwrap_or(""));
        check_transfer_url(url, loopback_canvas)?;
        let mut response = self.agent.post(url.as_str()).config().timeout_global(Some(Duration::from_secs(1800))).build().header("Content-Type", content_type).send(&body[..]).map_err(transport_error)?;
        let status = response.status().as_u16();
        let location = response.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
        let bytes = response.body_mut().with_config().limit(MAX_BODY).read_to_vec().unwrap_or_default();
        Ok((status, location, bytes))
    }

    fn request(&self, method: &str, url: url::Url, body: Option<Vec<u8>>, etag: Option<&str>) -> Result<Response> {
        if !self.same_origin(&url) {
            return Err(Error::internal("refusing to send the Canvas token to another origin"));
        }
        if crate::config::non_empty_env("CODEX_SANDBOX_NETWORK_DISABLED").is_some() {
            return Err(network_blocked());
        }
        let mut attempt = 0;
        loop {
            attempt += 1;
            match self.once(method, &url, body.as_deref(), etag) {
                Err(error) if error.code.retryable() && attempt < MAX_ATTEMPTS && method == "GET" || error.code == Code::RateLimited && attempt < MAX_ATTEMPTS => {
                    std::thread::sleep(backoff(attempt));
                }
                other => return other,
            }
        }
    }

    fn once(&self, method: &str, url: &url::Url, body: Option<&[u8]>, etag: Option<&str>) -> Result<Response> {
        let started = Instant::now();
        self.requests.fetch_add(1, Ordering::Relaxed);
        let auth = format!("Bearer {}", self.token);
        let accept = "application/json+canvas-string-ids, application/json";
        let result = match (method, body) {
            ("GET", _) => {
                let mut request = self.agent.get(url.as_str()).header("Authorization", &auth).header("Accept", accept);
                if let Some(etag) = etag {
                    request = request.header("If-None-Match", etag);
                }
                request.call()
            }
            ("PUT", body) => self.agent.put(url.as_str()).header("Authorization", &auth).header("Accept", accept).header("Content-Type", "application/json").send(body.unwrap_or_default()),
            (_, body) => self.agent.post(url.as_str()).header("Authorization", &auth).header("Accept", accept).header("Content-Type", "application/json").send(body.unwrap_or_default()),
        };
        let mut response = result.map_err(transport_error)?;
        let status = response.status().as_u16();
        let header = |name: &str| response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string);
        if let Some(left) = header("x-rate-limit-remaining").and_then(|value| value.trim().parse::<f64>().ok()) {
            *self.remaining.lock().unwrap() = Some(left);
        }
        let etag = header("etag");
        let next = header("link").and_then(|link| next_link(&link));
        let www_authenticate = header("www-authenticate").unwrap_or_default();
        let body = response.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(transport_error)?;
        self.bytes.fetch_add(body.len() as u64, Ordering::Relaxed);
        if self.trace {
            eprintln!("canvas: {method} {} → {status} {}B {}ms", url.path(), body.len(), started.elapsed().as_millis());
        }
        match status {
            200..=299 | 304 => Ok(Response { status, etag, next, body }),
            _ => Err(status_error(status, &body, &www_authenticate)),
        }
    }
}

#[derive(serde::Deserialize)]
pub struct GraphQl {
    pub data: Option<Value>,
    #[serde(default)]
    pub errors: Vec<Value>,
}

pub fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|error| Error::new(Code::Unavailable, format!("Canvas returned data this version cannot read ({error}).")))
}

/// One unit of work for [`parallel`].
pub type Job<'a, R> = Box<dyn FnOnce() -> R + Send + 'a>;

/// Run jobs with at most `limit` in flight; results keep job order.
pub fn parallel<'a, R: Send>(limit: usize, jobs: Vec<Job<'a, R>>) -> Vec<R> {
    let limit = limit.max(1);
    let queue = Mutex::new(jobs.into_iter().enumerate().collect::<Vec<_>>());
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..limit {
            scope.spawn(|| {
                loop {
                    let next = queue.lock().unwrap().pop();
                    let Some((index, job)) = next else { break };
                    let result = job();
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Storage hosts must be https and resolve only to public addresses (no SSRF into private networks).
fn check_transfer_url(url: &url::Url, allow_loopback: bool) -> Result<()> {
    let unsafe_url = || Error::new(Code::PermissionDenied, "Canvas returned an unsafe upload address; nothing was sent.");
    if !url.username().is_empty() || url.password().is_some() {
        return Err(unsafe_url());
    }
    let host = url.host_str().ok_or_else(unsafe_url)?;
    if allow_loopback && crate::config::is_loopback(host) {
        return Ok(());
    }
    if url.scheme() != "https" {
        return Err(unsafe_url());
    }
    use std::net::ToSocketAddrs;
    let addresses: Vec<std::net::SocketAddr> = (host, url.port_or_known_default().unwrap_or(443)).to_socket_addrs().map_err(|_| unsafe_url())?.collect();
    if addresses.is_empty() || !addresses.iter().all(|a| is_public_ip(a.ip())) {
        return Err(unsafe_url());
    }
    Ok(())
}

/// Globally routable unicast only.
pub fn is_public_ip(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(v4) => is_public_ipv4(v4),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public_ipv4(v4),
            None => {
                let s = v6.segments();
                (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && s[1] < 0x0200) && !(s[0] == 0x2001 && s[1] == 0x0db8) && s[0] != 0x2002 && !(s[0] == 0x3fff && (s[1] & 0xf000) == 0)
            }
        },
    }
}

fn is_public_ipv4(address: std::net::Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(address.is_private() || address.is_loopback() || address.is_link_local() || address.is_broadcast() || address.is_multicast() || address.is_unspecified() || a == 0 || (a == 100 && (64..=127).contains(&b)) || (a == 192 && b == 0 && (c == 0 || c == 2)) || (a == 198 && (b == 18 || b == 19)) || (a == 198 && b == 51 && c == 100) || (a == 203 && b == 0 && c == 113) || a >= 240)
}

fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let (url, params) = part.split_once(';')?;
        params.contains("rel=\"next\"").then(|| url.trim().trim_start_matches('<').trim_end_matches('>').to_string())
    })
}

fn backoff(attempt: u32) -> Duration {
    let jitter = u64::from_str_radix(&crate::util::random_hex(2), 16).unwrap_or(0) % 300;
    Duration::from_millis(400 * 2_u64.pow(attempt.saturating_sub(1)) + jitter)
}

fn network_blocked() -> Error {
    Error::new(Code::NetworkBlocked, "Network access is blocked by the agent sandbox.").fix("Ask the user to approve running `canvas` outside the sandbox, or run `canvas integrate codex` once so read commands are allowed. Add `--offline` to answer from saved data.")
}

fn transport_error(error: ureq::Error) -> Error {
    let text = error.to_string();
    let message = if text.to_ascii_lowercase().contains("timeout") { "Canvas did not answer in time." } else { "Canvas could not be reached." };
    Error::new(Code::Unavailable, format!("{message} ({text})")).fix("Check the internet connection and retry. Add `--offline` to answer from saved data.")
}

fn status_error(status: u16, body: &[u8], www_authenticate: &str) -> Error {
    let text = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
    let message = serde_json::from_slice::<Value>(body).ok().and_then(|value| value.get("errors").and_then(|errors| errors.get(0)).and_then(|first| first.get("message")).or_else(|| value.get("message")).and_then(Value::as_str).map(str::to_string));
    let detail = message.as_deref().map(crate::redact::scrub_string).unwrap_or_else(|| format!("HTTP {status}"));
    match status {
        401 if text.contains("\"unauthorized\"") || text.contains("not authorized") => Error::new(Code::PermissionDenied, format!("Canvas does not allow this account to see that ({detail}).")),
        401 if text.contains("unauthenticated") || text.contains("access token") || www_authenticate.to_ascii_lowercase().contains("canvas") => Error::new(Code::AuthInvalid, "Canvas rejected the saved access token (expired or revoked).").fix("Ask the user to create a new token in Canvas and run `canvas auth setup` in their own terminal."),
        403 | 429 if status == 429 || text.contains("rate limit exceeded") => Error::new(Code::RateLimited, "Canvas is rate-limiting requests.").fix("Wait a minute and retry."),
        401 | 403 => Error::new(Code::PermissionDenied, format!("Canvas does not allow this account to see that ({detail}).")),
        404 => Error::not_found(format!("Canvas could not find that ({detail}).")),
        400 | 409 | 422 => Error::new(Code::Usage, format!("Canvas refused the request ({detail}).")),
        500..=599 => Error::new(Code::Unavailable, format!("Canvas had a server problem ({detail}).")).fix("Retry in a moment."),
        _ => Error::new(Code::Unavailable, format!("Canvas answered {status} ({detail}).")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_headers_and_errors_map_cleanly() {
        let link = r#"<https://s.test/api/v1/x?page=2>; rel="next", <https://s.test/api/v1/x?page=9>; rel="last""#;
        assert_eq!(next_link(link).as_deref(), Some("https://s.test/api/v1/x?page=2"));
        assert_eq!(status_error(403, br#"Rate Limit Exceeded"#, "").code, Code::RateLimited);
        assert_eq!(status_error(401, br#"{"status":"unauthenticated","errors":[{"message":"Invalid access token."}]}"#, "").code, Code::AuthInvalid);
        assert_eq!(status_error(401, br#"{"status":"unauthorized","errors":[{"message":"user not authorized to perform that action"}]}"#, "").code, Code::PermissionDenied);
        assert_eq!(status_error(404, b"{}", "").code, Code::NotFound);
        assert!(!is_public_ip("10.0.0.1".parse().unwrap()) && !is_public_ip("169.254.169.254".parse().unwrap()) && !is_public_ip("::1".parse().unwrap()));
        assert!(is_public_ip("52.1.2.3".parse().unwrap()));
    }

    #[test]
    fn parallel_keeps_order_and_limits() {
        let jobs: Vec<Job<usize>> = (0..10_usize).map(|i| Box::new(move || i * 2) as Job<usize>).collect();
        assert_eq!(parallel(3, jobs), (0..10).map(|i| i * 2).collect::<Vec<_>>());
    }
}
