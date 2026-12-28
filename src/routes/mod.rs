pub mod api;
pub mod channels;
pub mod web;

use crate::http::{
    handlers::{distribution, marketplace, store},
    middleware::private_pages,
};
use laravel::{inertia, prelude::Router};

pub fn distribution(route: &mut Router) {
    route
        .middleware((
            marketplace::mark_public_market,
            inertia::middleware(marketplace::PublicMarket),
        ))
        .group(|route| {
            route.get("/", marketplace::index);
            route.get(marketplace::PATH, marketplace::index);
            route.get("/marketplace/themes", store::themes);
            route.get("/marketplace/plugins/{id}", store::standalone);
        });
    route.get("/marketplace/themes.json", distribution::themes);
    route.get("/marketplace/themes-v2.json", distribution::themes_v2);
    route.get("/marketplace/themes/{name}", distribution::theme);
    route.get("/marketplace/catalog.json", distribution::index);
    route.get("/marketplace/packages/{driver}/{name}", distribution::show);
    route.get("/marketplace/packages/marketplace-1.0.0.zip", distribution::show);
}

pub fn store(route: &mut Router) {
    route
        .middleware((private_pages, inertia::middleware(marketplace::PublicMarket)))
        .group(|route| {
            route.get("/store", store::index);
            route.get("/store/themes", store::themes);
            route.get("/store/plugins/{id}", store::show);
        });
}
