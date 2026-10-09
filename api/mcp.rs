use canvas_lms_agent::app::App;
use canvas_lms_agent::hosted_auth::{HostedAuth, WebResponse, content_security_policy};
use canvas_lms_agent::http::{CORS_HEADERS, McpMethod, bearer_token, cors_route, handle_json_hosted, mcp_method, parse_error};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use std::time::Duration;
use tokio::time::Instant;
use vercel_runtime::{Error, Request, Response, ResponseBody, run, service_fn};
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_AUTH_REQUEST_BYTES: usize = 64 * 1024;
/// vercel.json caps the function at 60 s; tool work stops here so the client gets a typed result, not a gateway page.
const TOOL_BUDGET: Duration = Duration::from_secs(50);
/// Time allowed after the tool budget to confirm a Canvas token rejection with Canvas.
const REJECTION_CHECK_BUDGET: Duration = Duration::from_secs(6);
const UNAVAILABLE_RETRY_SECONDS: &str = "5";
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    run(service_fn(handler)).await
}
async fn handler(request: Request) -> Result<Response<ResponseBody>, Error> {
    let deadline = Instant::now() + TOOL_BUDGET;
    let route = query_value(request.uri().query(), "route").unwrap_or_else(|| "mcp".to_string());
    if request.method().as_str() == "OPTIONS" && cors_route(&route) {
        return preflight();
    }
    if route != "mcp" {
        return auth_route(route.as_str(), request).await;
    }
    let bearer = bearer_token(request.headers().get("authorization").and_then(|value| value.to_str().ok())).map(ToOwned::to_owned);
    match mcp_method(request.method().as_str()) {
        McpMethod::Preflight => return preflight(),
        // Stateless JSON responses only: no standalone SSE stream (GET) or session to delete (DELETE).
        // Unauthenticated callers still get the OAuth challenge so discovery works from any method.
        McpMethod::NotAllowed if bearer.is_some() => return method_not_allowed("POST", true),
        McpMethod::NotAllowed | McpMethod::Post => {}
    }
    let auth = match HostedAuth::from_env() {
        Ok(auth) => auth,
        Err(_) => return unavailable("Hosted authentication is not ready", true),
    };
    let Some(token) = bearer else {
        return unauthorized(&auth.challenge());
    };
    let profile = match auth.profile_for_access_token(&token).await {
        Ok(profile) => profile,
        Err(error) if error.requires_reauthorization() => return unauthorized(&auth.invalid_token_challenge(&error.message)),
        // A store outage or quota error is not a bad token: keep the client's tokens and ask it to retry.
        Err(_) => return unavailable("Hosted session storage is temporarily unavailable", true),
    };
    let content_type = request.headers().get("content-type").and_then(|value| value.to_str().ok()).unwrap_or("");
    if !content_type.split(';').next().is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json")) {
        return reply(415, "text/plain; charset=utf-8", &[], true, "Expected application/json");
    }
    let Some(bytes) = request_bytes(request, MAX_REQUEST_BYTES).await? else {
        return too_large(true);
    };
    let payload = match serde_json::from_slice(&bytes) {
        Ok(payload) => payload,
        Err(_) => return json_response(200, &parse_error(), true),
    };
    let app = match App::from_hosted_profile(profile).await {
        Ok(app) => app,
        Err(_) => return unavailable("Hosted Canvas is not ready", true),
    };
    let result = handle_json_hosted(app, payload, deadline).await;
    // Canvas refused the stored Canvas token. Once Canvas confirms the token itself is dead, end the
    // grant and challenge, so the client's refresh fails and it re-runs Connect instead of looping.
    if result.canvas_token_rejected && matches!(tokio::time::timeout_at(deadline + REJECTION_CHECK_BUDGET, auth.revoke_if_canvas_rejects(&token)).await, Ok(Ok(true))) {
        return unauthorized(&auth.invalid_token_challenge("Canvas rejected the saved Canvas token; reconnect Canvas"));
    }
    match result.body {
        Some(value) => json_response(200, &value, true),
        None => reply(202, "text/plain; charset=utf-8", &[], true, ""),
    }
}
async fn auth_route(route: &str, request: Request) -> Result<Response<ResponseBody>, Error> {
    let cors = cors_route(route);
    let auth = match HostedAuth::from_env() {
        Ok(auth) => auth,
        Err(_) => return unavailable("Hosted authentication is not ready", cors),
    };
    let method = request.method().as_str().to_owned();
    match (route, method.as_str()) {
        ("resource-metadata", "GET") => json_response(200, &auth.resource_metadata(), cors),
        ("authorization-metadata", "GET") => json_response(200, &auth.authorization_metadata(), cors),
        ("authorize", "GET") => {
            let caller = client_address([header(&request, "x-vercel-forwarded-for"), header(&request, "x-real-ip"), header(&request, "x-forwarded-for")]);
            web_response(auth.authorize_get(request.uri().query().unwrap_or(""), caller.as_deref()).await, cors)
        }
        ("authorize", "POST") => match request_bytes(request, MAX_AUTH_REQUEST_BYTES).await? {
            Some(bytes) => web_response(auth.authorize_post(&bytes).await, cors),
            None => too_large(cors),
        },
        ("token", "POST") => match request_bytes(request, MAX_AUTH_REQUEST_BYTES).await? {
            Some(bytes) => web_response(auth.token(&bytes).await, cors),
            None => too_large(cors),
        },
        ("register", "POST") => {
            let caller = client_address([header(&request, "x-vercel-forwarded-for"), header(&request, "x-real-ip"), header(&request, "x-forwarded-for")]);
            match request_bytes(request, MAX_AUTH_REQUEST_BYTES).await? {
                Some(bytes) => web_response(auth.register(&bytes, caller.as_deref()).await, cors),
                None => too_large(cors),
            }
        }
        ("revoke", "POST") => match request_bytes(request, MAX_AUTH_REQUEST_BYTES).await? {
            Some(bytes) => web_response(auth.revoke(&bytes).await, cors),
            None => too_large(cors),
        },
        ("resource-metadata" | "authorization-metadata", _) => method_not_allowed("GET", cors),
        ("authorize", _) => method_not_allowed("GET, POST", cors),
        ("token" | "register" | "revoke", _) => method_not_allowed("POST", cors),
        _ => reply(404, "text/plain; charset=utf-8", &[], false, "Not Found"),
    }
}
/// `None` when the body exceeds `limit` (answered with 413, never silently truncated or emptied).
async fn request_bytes(request: Request, limit: usize) -> Result<Option<Vec<u8>>, Error> {
    match Limited::new(request.into_body(), limit).collect().await {
        Ok(body) => Ok(Some(body.to_bytes().to_vec())),
        Err(error) if error.downcast_ref::<LengthLimitError>().is_some() => Ok(None),
        Err(error) => Err(error),
    }
}
fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.headers().get(name).and_then(|value| value.to_str().ok())
}
/// Caller address for registration rate limiting. Vercel overwrites these headers at its edge.
fn client_address(candidates: [Option<&str>; 3]) -> Option<String> {
    candidates.into_iter().flatten().filter_map(|value| value.split(',').next()).map(str::trim).find(|value| !value.is_empty()).map(|value| value.chars().take(64).collect())
}
fn query_value(query: Option<&str>, wanted: &str) -> Option<String> {
    query.and_then(|query| url::form_urlencoded::parse(query.as_bytes()).find_map(|(name, value)| (name == wanted).then(|| value.into_owned())))
}
fn preflight() -> Result<Response<ResponseBody>, Error> {
    reply(204, "text/plain; charset=utf-8", &[("allow", "GET, POST, OPTIONS")], true, "")
}
fn method_not_allowed(allow: &str, cors: bool) -> Result<Response<ResponseBody>, Error> {
    reply(405, "text/plain; charset=utf-8", &[("allow", allow)], cors, "Method Not Allowed")
}
fn too_large(cors: bool) -> Result<Response<ResponseBody>, Error> {
    reply(413, "text/plain; charset=utf-8", &[], cors, "Request Too Large")
}
fn unauthorized(challenge: &str) -> Result<Response<ResponseBody>, Error> {
    reply(401, "text/plain; charset=utf-8", &[("www-authenticate", challenge)], true, "Authentication required")
}
fn unavailable(message: &'static str, cors: bool) -> Result<Response<ResponseBody>, Error> {
    reply(503, "text/plain; charset=utf-8", &[("retry-after", UNAVAILABLE_RETRY_SECONDS)], cors, message)
}
fn web_response(value: WebResponse, cors: bool) -> Result<Response<ResponseBody>, Error> {
    let policy = content_security_policy(value.form_action.as_deref());
    let retry_after = value.retry_after.map(|seconds| seconds.to_string());
    let mut headers = vec![("content-security-policy", policy.as_str())];
    if let Some(location) = value.location.as_deref() {
        headers.push(("location", location));
    }
    if let Some(retry_after) = retry_after.as_deref() {
        headers.push(("retry-after", retry_after));
    }
    reply(value.status, value.content_type, &headers, cors, value.body)
}
fn json_response(status: u16, value: &serde_json::Value, cors: bool) -> Result<Response<ResponseBody>, Error> {
    reply(status, "application/json", &[], cors, serde_json::to_string(value)?)
}
fn reply(status: u16, content_type: &str, headers: &[(&str, &str)], cors: bool, body: impl Into<String>) -> Result<Response<ResponseBody>, Error> {
    let mut builder = Response::builder().status(status).header("content-type", content_type).header("cache-control", "no-store").header("x-content-type-options", "nosniff");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    if cors {
        for (name, value) in CORS_HEADERS {
            builder = builder.header(name, value);
        }
    }
    Ok(builder.body(ResponseBody::from(body.into()))?)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn header_value(response: &Response<ResponseBody>, name: &str) -> String {
        response.headers().get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string()
    }
    #[test]
    fn preflight_allows_mcp_headers_from_any_origin() {
        let response = preflight().unwrap();
        assert_eq!(response.status().as_u16(), 204);
        assert_eq!(header_value(&response, "access-control-allow-origin"), "*");
        for name in ["Authorization", "Content-Type", "Mcp-Session-Id", "MCP-Protocol-Version"] {
            assert!(header_value(&response, "access-control-allow-headers").contains(name), "{name}");
        }
        assert!(header_value(&response, "access-control-allow-methods").contains("POST"));
    }
    #[test]
    fn get_on_streamable_http_is_405_with_allow_post() {
        let response = method_not_allowed("POST", true).unwrap();
        assert_eq!(response.status().as_u16(), 405);
        assert_eq!(header_value(&response, "allow"), "POST");
        assert_eq!(header_value(&response, "access-control-allow-origin"), "*");
    }
    #[test]
    fn challenges_are_readable_cross_origin_and_outages_ask_for_retry() {
        let response = unauthorized("Bearer error=\"invalid_token\", resource_metadata=\"https://x.example/.well-known/oauth-protected-resource\"").unwrap();
        assert_eq!(response.status().as_u16(), 401);
        assert!(header_value(&response, "www-authenticate").contains("invalid_token"));
        assert!(header_value(&response, "access-control-expose-headers").contains("WWW-Authenticate"));
        let response = unavailable("store down", true).unwrap();
        assert_eq!(response.status().as_u16(), 503);
        assert_eq!(header_value(&response, "retry-after"), UNAVAILABLE_RETRY_SECONDS);
        assert!(header_value(&response, "www-authenticate").is_empty(), "an outage must not tell clients to discard tokens");
        assert_eq!(too_large(true).unwrap().status().as_u16(), 413);
    }
    #[test]
    fn connect_page_csp_admits_only_the_flow_redirect() {
        let page = WebResponse { status: 200, content_type: "text/html; charset=utf-8", body: String::new(), location: None, form_action: Some("cursor:".into()), retry_after: None };
        let response = web_response(page, false).unwrap();
        let policy = header_value(&response, "content-security-policy");
        assert!(policy.contains("form-action 'self' cursor:;"), "{policy}");
        assert!(!policy.contains("chatgpt.com"));
        assert!(header_value(&response, "access-control-allow-origin").is_empty(), "the Connect page is not cross-origin readable");
    }
    #[test]
    fn caller_address_uses_the_first_forwarded_hop() {
        assert_eq!(client_address([None, None, Some("203.0.113.7, 10.0.0.1")]).as_deref(), Some("203.0.113.7"));
        assert_eq!(client_address([Some("198.51.100.4"), Some("203.0.113.7"), None]).as_deref(), Some("198.51.100.4"));
        assert_eq!(client_address([Some(" "), None, None]), None);
    }
}
