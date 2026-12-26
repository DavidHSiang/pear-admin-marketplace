pub mod api;
pub mod channels;
pub mod web;

use crate::http::handlers::{distribution, marketplace};
use laravel::{inertia, prelude::Router};

pub fn distribution(route: &mut Router) {
    route
        .middleware((
            marketplace::mark_public_market,
            inertia::middleware(marketplace::PublicMarket),
        ))
        .group(|route| {
            route.get("/", marketplace::index);
            route.get("/marketplace/index.html", marketplace::index);
        });
    route.get("/marketplace/catalog.json", distribution::index);
    route.get("/marketplace/packages/{driver}/{name}", distribution::show);
    route.get("/marketplace/packages/marketplace-1.0.0.zip", distribution::show);
}
