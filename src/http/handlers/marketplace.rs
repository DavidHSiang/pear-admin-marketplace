use laravel::{
    http::{Next, middleware},
    inertia::{self, Page, props},
    prelude::*,
};

pub struct PublicMarket;

impl inertia::Middleware for PublicMarket {}

#[derive(Clone)]
pub(crate) struct PublicMarketDocument;

#[middleware]
pub async fn mark_public_market(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response.status() == StatusCode::OK
        && response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.split(';').next() == Some("text/html"))
    {
        response.extensions_mut().insert(PublicMarketDocument);
    }
    response
}

pub async fn index() -> Page {
    inertia::render(
        "Marketplace/Index",
        props! { catalogUrl => "/marketplace/catalog.json" },
    )
}
