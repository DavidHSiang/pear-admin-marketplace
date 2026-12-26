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

pub(crate) enum EmbedMode {
    Standalone,
    Locked(&'static str),
    InvalidDriver,
    InvalidEmbed,
}

pub(crate) fn embed_mode(request: &Request) -> EmbedMode {
    // Keep duplicate keys, including percent-encoded ones, until both checks are done.
    let query = url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes());
    let mut embeds = query.filter(|(key, _)| key == "embed");
    let Some((_, embed)) = embeds.next() else {
        return EmbedMode::Standalone;
    };
    if request.path() != "/marketplace/index.html" || embed != "1" || embeds.next().is_some() {
        return EmbedMode::InvalidEmbed;
    }

    let mut drivers = query.filter(|(key, _)| key == "db");
    match (drivers.next(), drivers.next()) {
        (Some((_, value)), None) => crate::release::DRIVERS
            .into_iter()
            .find(|&driver| driver == value)
            .map_or(EmbedMode::InvalidDriver, EmbedMode::Locked),
        _ => EmbedMode::InvalidDriver,
    }
}

pub async fn index(request: Request) -> Page {
    let (mode, driver) = match embed_mode(&request) {
        EmbedMode::Standalone => ("standalone", None),
        EmbedMode::Locked(driver) => ("locked", Some(driver)),
        EmbedMode::InvalidDriver | EmbedMode::InvalidEmbed => ("invalid", None),
    };
    inertia::render(
        "Marketplace/Index",
        props! {
            catalogUrl => "/marketplace/catalog.json",
            embedMode => mode,
            lockedDriver => driver,
        },
    )
}
