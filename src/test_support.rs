//! Shared test doubles. Compiled only for tests.
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub struct MockResponse {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}
impl MockResponse {
    pub fn json(status: u16, body: impl Into<String>) -> Self {
        Self { status, headers: Vec::new(), body: body.into() }
    }
    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

/// Minimal Canvas stand-in on 127.0.0.1: one request per connection, routed by
/// `handler(method, path_and_query, body)`. Abort the returned task when done.
pub async fn mock_canvas(handler: impl Fn(&str, &str, &str) -> MockResponse + Send + Sync + 'static) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock Canvas");
    let base = format!("http://{}", listener.local_addr().expect("mock address"));
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let mut raw = Vec::new();
            let mut chunk = [0_u8; 8192];
            let (head, body) = loop {
                let size = stream.read(&mut chunk).await.unwrap_or(0);
                if size == 0 {
                    break (String::new(), String::new());
                }
                raw.extend_from_slice(&chunk[..size]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let length = text[..split].lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if raw.len() >= split + 4 + length {
                        break (text[..split].to_string(), text[split + 4..split + 4 + length].to_string());
                    }
                }
            };
            let mut request_line = head.lines().next().unwrap_or("").split_whitespace();
            let (method, path) = (request_line.next().unwrap_or("").to_string(), request_line.next().unwrap_or("").to_string());
            let response = handler(&method, &path, &body);
            let extra = response.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect::<String>();
            let reply = format!("HTTP/1.1 {} X\r\nContent-Type: application/json\r\nConnection: close\r\n{extra}Content-Length: {}\r\n\r\n{}", response.status, response.body.len(), response.body);
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    (base, task)
}

/// A unique temporary directory removed on drop.
pub struct TempDir(std::path::PathBuf);
impl TempDir {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("canvas-agent-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
