use crate::app::{App, AppError};
use crate::mcp::{INSTRUCTIONS, ToolRuntime, dispatch_tool, timeout_result, tool_definitions, tool_result};
use crate::plan_store::hosted_redis_ready;
use rmcp::model::{InitializeResult, ProtocolVersion, ServerCapabilities};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
/// Headers every cross-origin-readable hosted route sends. Bearer tokens travel in the
/// Authorization header, never cookies, so a wildcard origin grants a page nothing it lacks.
pub const CORS_HEADERS: [(&str, &str); 5] = [("access-control-allow-origin", "*"), ("access-control-allow-methods", "GET, POST, OPTIONS"), ("access-control-allow-headers", "Authorization, Content-Type, Mcp-Session-Id, MCP-Protocol-Version"), ("access-control-expose-headers", "WWW-Authenticate, Mcp-Session-Id"), ("access-control-max-age", "86400")];
/// Routes that browser-based MCP clients call with fetch. The interactive authorize page is excluded.
pub fn cors_route(route: &str) -> bool {
    matches!(route, "mcp" | "resource-metadata" | "authorization-metadata" | "token" | "register" | "revoke")
}
/// `Authorization: Bearer <token>` with a case-insensitive scheme (RFC 7235 §2.1).
pub fn bearer_token(header: Option<&str>) -> Option<&str> {
    let (scheme, token) = header?.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() && !token.contains(char::is_whitespace)).then_some(token)
}
/// What the Streamable HTTP endpoint does with a method before authentication runs.
#[derive(Debug, Eq, PartialEq)]
pub enum McpMethod {
    Preflight,
    Post,
    /// No server-initiated SSE stream or session deletion is offered: 405 with `Allow: POST`.
    NotAllowed,
}
pub fn mcp_method(method: &str) -> McpMethod {
    match method {
        "OPTIONS" => McpMethod::Preflight,
        "POST" => McpMethod::Post,
        _ => McpMethod::NotAllowed,
    }
}
/// Result of one hosted JSON-RPC exchange.
pub struct HostedReply {
    pub body: Option<Value>,
    /// A tool call failed because Canvas rejected the stored Canvas token. The host decides
    /// (after confirming with Canvas) whether to end the OAuth grant and demand reconnection.
    pub canvas_token_rejected: bool,
}
#[derive(Clone, Copy)]
struct Framing {
    oauth: bool,
    deadline: Option<Instant>,
}
pub async fn handle_json(app: App, payload: Value) -> Option<Value> {
    handle_json_inner(app, payload, Framing { oauth: false, deadline: None }).await.body
}
pub async fn handle_json_oauth(app: App, payload: Value) -> Option<Value> {
    handle_json_inner(app, payload, Framing { oauth: true, deadline: None }).await.body
}
/// Hosted OAuth framing with a whole-request deadline: tool calls still running at `deadline`
/// return a typed timeout result so the platform never answers with a gateway error page.
pub async fn handle_json_hosted(app: App, payload: Value, deadline: Instant) -> HostedReply {
    handle_json_inner(app, payload, Framing { oauth: true, deadline: Some(deadline) }).await
}
async fn handle_json_inner(app: App, payload: Value, framing: Framing) -> HostedReply {
    if let Value::Array(requests) = payload {
        if requests.is_empty() {
            return HostedReply { body: Some(error_response(Value::Null, -32600, "Invalid Request")), canvas_token_rejected: false };
        }
        let mut responses = Vec::with_capacity(requests.len());
        let mut rejected = false;
        for request in requests {
            let (response, token_rejected) = handle_one(app.clone(), request, framing).await;
            rejected |= token_rejected;
            if let Some(response) = response {
                responses.push(response);
            }
        }
        return HostedReply { body: (!responses.is_empty()).then_some(Value::Array(responses)), canvas_token_rejected: rejected };
    }
    let (body, canvas_token_rejected) = handle_one(app, payload, framing).await;
    HostedReply { body, canvas_token_rejected }
}
async fn handle_one(app: App, request: Value, framing: Framing) -> (Option<Value>, bool) {
    let Some(object) = request.as_object() else {
        return (Some(error_response(Value::Null, -32600, "Invalid Request")), false);
    };
    let has_id = object.contains_key("id");
    let id = object.get("id").cloned().unwrap_or(Value::Null);
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return (Some(error_response(id, -32600, "Invalid Request")), false);
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return (Some(error_response(id, -32600, "Invalid Request")), false);
    };
    if !has_id {
        return (None, false);
    }
    let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
    let mut token_rejected = false;
    let result = match method {
        "initialize" => initialize(&params),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": http_tools(framing.oauth)})),
        "tools/call" => {
            let (result, rejected) = call_tool(app, params, framing.deadline).await;
            token_rejected = rejected;
            result
        }
        _ => Err((-32601, "Method not found".to_string())),
    };
    let response = match result {
        Ok(result) => json!({"jsonrpc":"2.0", "id":id, "result":result}),
        Err((code, message)) => error_response(id, code, &message),
    };
    (Some(response), token_rejected)
}
fn http_tools(oauth: bool) -> Value {
    let mut tools = serde_json::to_value(tool_definitions()).unwrap_or_else(|_| json!([]));
    if oauth && let Some(items) = tools.as_array_mut() {
        for tool in items {
            if let Some(tool) = tool.as_object_mut() {
                tool.insert("securitySchemes".to_string(), json!([{"type":"oauth2","scopes":["canvas"]}]));
            }
        }
    }
    tools
}
fn initialize(params: &Value) -> Result<Value, (i64, String)> {
    let requested = params.as_object().and_then(|value| value.get("protocolVersion")).and_then(Value::as_str).unwrap_or(ProtocolVersion::LATEST.as_str());
    let protocol = ProtocolVersion::KNOWN_VERSIONS.iter().find(|version| version.as_str() == requested).cloned().unwrap_or(ProtocolVersion::LATEST);
    serde_json::to_value(InitializeResult::new(ServerCapabilities::builder().enable_tools().build()).with_protocol_version(protocol).with_instructions(INSTRUCTIONS)).map_err(|error| (-32603, format!("Could not initialize Canvas MCP: {error}")))
}
async fn call_tool(app: App, params: Value, deadline: Option<Instant>) -> (Result<Value, (i64, String)>, bool) {
    let Some(params) = params.as_object() else {
        return (Err((-32602, "tools/call params must be an object".to_string())), false);
    };
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return (Err((-32602, "tools/call needs a tool name".to_string())), false);
    };
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(arguments)) => arguments.clone(),
        Some(_) => {
            return (Err((-32602, format!("{name} arguments must be an object"))), false);
        }
    };
    let arguments = Value::Object(arguments);
    let dispatch = dispatch_tool(app, name, arguments.clone(), ToolRuntime::hosted(hosted_redis_ready()));
    let outcome = match deadline {
        // `timeout_at` polls the call before the timer, so unknown tools and instant answers still complete.
        Some(deadline) => match tokio::time::timeout_at(deadline, dispatch).await {
            Ok(outcome) => outcome,
            Err(_) => return (serialize_tool_result(timeout_result(name)), false),
        },
        None => dispatch.await,
    };
    let Some(result) = outcome else {
        return (Err((-32602, format!("unknown Canvas tool {name}"))), false);
    };
    let token_rejected = matches!(result, Err(AppError::TokenRejected));
    (serialize_tool_result(tool_result(name, &arguments, result)), token_rejected)
}
fn serialize_tool_result(result: rmcp::model::CallToolResult) -> Result<Value, (i64, String)> {
    serde_json::to_value(result).map_err(|error| (-32603, format!("Could not serialize Canvas result: {error}")))
}
pub fn parse_error() -> Value {
    error_response(Value::Null, -32700, "Parse error")
}
fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}})
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn app() -> App {
        App::unconfigured(PathBuf::from("unused-http-test-plans"))
    }
    #[tokio::test]
    async fn initializes_and_lists_the_same_three_tools() {
        let initialized = handle_json(
            app(),
            json!({
                "jsonrpc":"2.0", "id":1, "method":"initialize",
                "params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}
            }),
        )
        .await
        .expect("initialize response");
        assert_eq!(initialized["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(initialized["result"]["capabilities"]["tools"], json!({}));
        let listed = handle_json(app(), json!({"jsonrpc":"2.0","id":"tools","method":"tools/list","params":{}})).await.expect("tools response");
        assert_eq!(listed["result"]["tools"].as_array().map(Vec::len), Some(3));
        assert_eq!(listed["result"]["tools"][0]["name"], "school");
        assert_eq!(listed["result"]["tools"][1]["name"], "school_prepare");
        assert_eq!(listed["result"]["tools"][2]["name"], "school_commit");
    }
    #[tokio::test]
    async fn hosted_oauth_tool_declares_canvas_scope() {
        let listed = handle_json_oauth(app(), json!({"jsonrpc":"2.0","id":"tools","method":"tools/list","params":{}})).await.expect("tools response");
        assert_eq!(listed["result"]["tools"][0]["securitySchemes"], json!([{"type":"oauth2","scopes":["canvas"]}]));
    }
    #[tokio::test]
    async fn calls_shared_router_and_keeps_canvas_envelope() {
        let response = handle_json(
            app(),
            json!({
                "jsonrpc":"2.0", "id":2, "method":"tools/call",
                "params":{"name":"school","arguments":{"intent":"profile"}}
            }),
        )
        .await
        .expect("tool response");
        assert_eq!(response["result"]["structuredContent"]["schema_version"], "canvas.agent.v2");
        assert_eq!(response["result"]["structuredContent"]["status"], "blocked");
        assert_eq!(response["result"]["isError"], true);
    }
    #[tokio::test]
    async fn accepts_notifications_and_mixed_batches_without_chatter() {
        assert!(handle_json(app(), json!({"jsonrpc":"2.0","method":"notifications/initialized"}),).await.is_none());
        let response = handle_json(
            app(),
            json!([
                {"jsonrpc":"2.0","method":"notifications/initialized"},
                {"jsonrpc":"2.0","id":3,"method":"ping"}
            ]),
        )
        .await
        .expect("batch response");
        assert_eq!(response.as_array().map(Vec::len), Some(1));
        assert_eq!(response[0]["result"], json!({}));
    }
    #[tokio::test]
    async fn hosted_prepare_rejects_device_files_and_requires_state() {
        let file = dispatch_tool(app(), "school_prepare", json!({"actions":[{"op":"submit","target":"assignment:2","file":"/tmp/work.pdf"}]}), ToolRuntime::hosted(true)).await.expect("known tool").expect_err("device path must fail");
        assert!(file.to_string().contains("cannot read a file path"));
        let state = dispatch_tool(app(), "school_prepare", json!({"actions":[{"op":"submit","target":"assignment:2","text":"answer"}]}), ToolRuntime::hosted(false)).await.expect("known tool").expect_err("missing state must fail");
        assert!(state.to_string().contains("approval store"));
    }
    fn local_app(base: &str, plans: &crate::test_support::TempDir) -> App {
        let profile = crate::model::ActiveProfile { name: "http-test".into(), base_url: base.into(), token: "canvas-token".into(), user: None, timezone: None };
        App::from_profile(profile, plans.path().to_path_buf()).expect("local test app")
    }
    fn profile_call() -> Value {
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"school","arguments":{"intent":"profile"}}})
    }
    #[test]
    fn bearer_scheme_is_case_insensitive_and_strict() {
        assert_eq!(bearer_token(Some("Bearer abc")), Some("abc"));
        assert_eq!(bearer_token(Some("bearer abc")), Some("abc"));
        assert_eq!(bearer_token(Some("BEARER  abc ")), Some("abc"));
        assert_eq!(bearer_token(Some("Basic abc")), None);
        assert_eq!(bearer_token(Some("Bearer")), None);
        assert_eq!(bearer_token(Some("Bearer a b")), None);
        assert_eq!(bearer_token(None), None);
    }
    #[test]
    fn streamable_http_offers_post_only_and_cors_on_client_routes() {
        assert_eq!(mcp_method("POST"), McpMethod::Post);
        assert_eq!(mcp_method("OPTIONS"), McpMethod::Preflight);
        assert_eq!(mcp_method("GET"), McpMethod::NotAllowed);
        assert_eq!(mcp_method("DELETE"), McpMethod::NotAllowed);
        for route in ["mcp", "resource-metadata", "authorization-metadata", "token", "register", "revoke"] {
            assert!(cors_route(route), "{route}");
        }
        assert!(!cors_route("authorize"), "the interactive Connect page must not be cross-origin readable");
        let headers = CORS_HEADERS.iter().copied().collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(headers["access-control-allow-origin"], "*");
        for header in ["Authorization", "Content-Type", "Mcp-Session-Id", "MCP-Protocol-Version"] {
            assert!(headers["access-control-allow-headers"].contains(header), "{header}");
        }
        assert!(headers["access-control-expose-headers"].contains("WWW-Authenticate"));
    }
    #[tokio::test]
    async fn hosted_deadline_returns_a_typed_timeout_instead_of_a_gateway_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind silent Canvas");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let silent = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let plans = crate::test_support::TempDir::new();
        let reply = handle_json_hosted(local_app(&base, &plans), profile_call(), Instant::now() + std::time::Duration::from_millis(200)).await;
        silent.abort();
        assert!(!reply.canvas_token_rejected);
        let body = reply.body.expect("timeout response");
        assert_eq!(body["id"], 9);
        assert_eq!(body["result"]["isError"], true);
        assert_eq!(body["result"]["structuredContent"]["error"]["code"], "timeout");
        assert_eq!(body["result"]["structuredContent"]["error"]["retryable"], true);
    }
    #[tokio::test]
    async fn canvas_token_rejection_is_signalled_to_the_hosted_layer() {
        let (base, task) = crate::test_support::mock_canvas(|_, _, _| crate::test_support::MockResponse::json(401, r#"{"errors":[{"message":"Invalid access token."}]}"#)).await;
        let plans = crate::test_support::TempDir::new();
        let reply = handle_json_hosted(local_app(&base, &plans), profile_call(), Instant::now() + std::time::Duration::from_secs(20)).await;
        task.abort();
        assert!(reply.canvas_token_rejected);
        assert_eq!(reply.body.expect("tool result")["result"]["structuredContent"]["error"]["code"], "auth_required");
        let (base, task) = crate::test_support::mock_canvas(|_, _, _| crate::test_support::MockResponse::json(404, r#"{"errors":[{"message":"missing"}]}"#)).await;
        let reply = handle_json_hosted(local_app(&base, &plans), profile_call(), Instant::now() + std::time::Duration::from_secs(20)).await;
        task.abort();
        assert!(!reply.canvas_token_rejected, "only Canvas token rejection may end the hosted grant");
    }
    #[tokio::test]
    async fn hosted_blockers_keep_the_canvas_agent_envelope() {
        let response = handle_json(
            app(),
            json!({
                "jsonrpc":"2.0", "id":4, "method":"tools/call",
                "params":{"name":"school_prepare","arguments":{"actions":[{"op":"submit","target":"assignment:2","file":"/tmp/work.pdf"}]}}
            }),
        )
        .await
        .expect("tool response");
        assert_eq!(response["result"]["structuredContent"]["schema_version"], "canvas.agent.v2");
        assert_eq!(response["result"]["structuredContent"]["status"], "blocked");
        assert_eq!(response["result"]["isError"], true);
    }
}
