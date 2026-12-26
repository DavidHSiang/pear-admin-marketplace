mod handle_inertia_requests;

use crate::http::handlers::marketplace::{self, EmbedMode, PublicMarketDocument};
use laravel::http::{HeaderMap, HeaderValue, Method, Next, header, middleware};
use laravel::prelude::*;

pub use handle_inertia_requests::HandleInertiaRequests;

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}

#[middleware]
pub async fn private_pages(request: Request, next: Next) -> Response {
    next.run(request)
        .await
        .with_header("cache-control", "no-store")
        .with_header("referrer-policy", "no-referrer")
}

#[middleware]
pub async fn market_frame_policy(request: Request, next: Next, origins: Option<String>) -> Response {
    let embed = request.method() == Method::GET
        && request.path() == marketplace::PATH
        && matches!(
            marketplace::embed_mode(&request),
            EmbedMode::Locked(_) | EmbedMode::InvalidDriver
        );
    let mut response = next.run(request).await;
    if !is_html(&response) {
        return response;
    }

    let allowed = origins.as_deref().filter(|_| {
        embed && response.status() == StatusCode::OK && response.extensions().get::<PublicMarketDocument>().is_some()
    });
    let headers = response.headers_mut();
    let Some(policy) = frame_policy(headers, allowed.unwrap_or("'none'")) else {
        headers.append(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("frame-ancestors 'none'"),
        );
        return response.with_header("x-frame-options", "DENY");
    };
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    if allowed.is_some() {
        headers.remove(header::X_FRAME_OPTIONS);
    } else {
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    }
    response
}

pub(crate) fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/html"))
}

fn frame_policy(headers: &HeaderMap, ancestors: &str) -> Option<HeaderValue> {
    // Comma-separated CSP policies are enforced independently. Keep those boundaries.
    let mut policies = Vec::new();
    for value in headers.get_all(header::CONTENT_SECURITY_POLICY) {
        for policy in value.to_str().ok()?.split(',') {
            let rest = policy
                .split(';')
                .map(str::trim)
                .filter(|directive| {
                    directive
                        .split_ascii_whitespace()
                        .next()
                        .is_some_and(|name| !name.eq_ignore_ascii_case("frame-ancestors"))
                })
                .collect::<Vec<_>>()
                .join("; ");
            if !rest.is_empty() {
                policies.push(rest);
            }
        }
    }
    let mut policy = policies.join(", ");
    if !policy.is_empty() {
        policy.push_str("; ");
    }
    policy.push_str("frame-ancestors ");
    policy.push_str(ancestors);
    policy.parse().ok()
}
