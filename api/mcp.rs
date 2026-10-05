use canvas_lms_agent::app::App;
use canvas_lms_agent::hosted_auth::{HostedAuth, WebResponse};
use canvas_lms_agent::http::{handle_json_oauth, parse_error};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use vercel_runtime::{Error, Request, Response, ResponseBody, run, service_fn};
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    run(service_fn(handler)).await
}
async fn handler(request: Request) -> Result<Response<ResponseBody>, Error> {
    let route = query_value(request.uri().query(), "route").unwrap_or_else(|| "mcp".to_string());
    if route != "mcp" {
        return auth_route(route.as_str(), request).await;
    }
    let auth = HostedAuth::from_env().ok();
    let bearer = bearer_token(&request);
    let oauth_profile = match (auth.as_ref(), bearer.as_deref()) {
        (Some(auth), Some(token)) => auth.profile_for_access_token(token).await.ok(),
        _ => None,
    };
    if oauth_profile.is_none() {
        return unauthorized(auth.as_ref());
    }
    if request.method().as_str() == "GET" {
        return response(200, "application/json", r#"{"service":"canvas-for-agents","status":"ready"}"#);
    }
    if request.method().as_str() != "POST" {
        return response(405, "text/plain; charset=utf-8", "Method Not Allowed");
    }
    let content_type = request.headers().get("content-type").and_then(|value| value.to_str().ok()).unwrap_or("");
    if !content_type.split(';').next().is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json")) {
        return response(415, "text/plain; charset=utf-8", "Expected application/json");
    }
    let bytes = match Limited::new(request.into_body(), MAX_REQUEST_BYTES).collect().await {
        Ok(body) => body.to_bytes(),
        Err(error) if error.downcast_ref::<LengthLimitError>().is_some() => {
            return response(413, "text/plain; charset=utf-8", "Request Too Large");
        }
        Err(error) => return Err(error),
    };
    let payload = match serde_json::from_slice(&bytes) {
        Ok(payload) => payload,
        Err(_) => return json_response(200, &parse_error()),
    };
    let app = match oauth_profile {
        Some(profile) => match App::from_hosted_profile(profile).await {
            Ok(app) => app,
            Err(_) => {
                return response(503, "text/plain; charset=utf-8", "Hosted Canvas is not ready");
            }
        },
        None => unreachable!("hosted MCP requests require an OAuth profile"),
    };
    let result = handle_json_oauth(app, payload).await;
    match result {
        Some(value) => json_response(200, &value),
        None => response(202, "text/plain; charset=utf-8", ""),
    }
}
async fn auth_route(route: &str, request: Request) -> Result<Response<ResponseBody>, Error> {
    let auth = match HostedAuth::from_env() {
        Ok(auth) => auth,
        Err(_) => {
            return response(503, "text/plain; charset=utf-8", "Hosted authentication is not ready");
        }
    };
    match (route, request.method().as_str()) {
        ("resource-metadata", "GET") => json_response(200, &auth.resource_metadata()),
        ("authorization-metadata", "GET") => json_response(200, &auth.authorization_metadata()),
        ("authorize", "GET") => web_response(auth.authorize_get(request.uri().query().unwrap_or("")).await),
        ("authorize", "POST") => {
            let bytes = request_bytes(request).await?;
            web_response(auth.authorize_post(&bytes).await)
        }
        ("token", "POST") => {
            let bytes = request_bytes(request).await?;
            web_response(auth.token(&bytes).await)
        }
        ("revoke", "POST") => {
            let bytes = request_bytes(request).await?;
            web_response(auth.revoke(&bytes).await)
        }
        _ => response(404, "text/plain; charset=utf-8", "Not Found"),
    }
}
async fn request_bytes(request: Request) -> Result<Vec<u8>, Error> {
    match Limited::new(request.into_body(), MAX_REQUEST_BYTES).collect().await {
        Ok(body) => Ok(body.to_bytes().to_vec()),
        Err(error) if error.downcast_ref::<LengthLimitError>().is_some() => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}
fn query_value(query: Option<&str>, wanted: &str) -> Option<String> {
    query.and_then(|query| url::form_urlencoded::parse(query.as_bytes()).find_map(|(name, value)| (name == wanted).then(|| value.into_owned())))
}
fn bearer_token(request: &Request) -> Option<String> {
    request.headers().get("authorization").and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer ")).filter(|value| !value.is_empty()).map(ToOwned::to_owned)
}
fn unauthorized(auth: Option<&HostedAuth>) -> Result<Response<ResponseBody>, Error> {
    let mut builder = Response::builder().status(401).header("content-type", "text/plain; charset=utf-8").header("cache-control", "no-store").header("x-content-type-options", "nosniff");
    if let Some(auth) = auth {
        builder = builder.header("www-authenticate", auth.challenge());
    }
    Ok(builder.body(ResponseBody::from("Authentication required"))?)
}
fn web_response(value: WebResponse) -> Result<Response<ResponseBody>, Error> {
    let mut builder = Response::builder().status(value.status).header("content-type", value.content_type).header("cache-control", "no-store").header("x-content-type-options", "nosniff").header("content-security-policy", "default-src 'none'; style-src 'unsafe-inline'; form-action 'self' https://chatgpt.com https://www.chatgpt.com; frame-ancestors 'none'; base-uri 'none'");
    if let Some(location) = value.location {
        builder = builder.header("location", location);
    }
    Ok(builder.body(ResponseBody::from(value.body))?)
}
fn json_response(status: u16, value: &serde_json::Value) -> Result<Response<ResponseBody>, Error> {
    response(status, "application/json", serde_json::to_string(value)?)
}
fn response(status: u16, content_type: &'static str, body: impl Into<String>) -> Result<Response<ResponseBody>, Error> {
    Ok(Response::builder().status(status).header("content-type", content_type).header("cache-control", "no-store").header("x-content-type-options", "nosniff").body(ResponseBody::from(body.into()))?)
}
