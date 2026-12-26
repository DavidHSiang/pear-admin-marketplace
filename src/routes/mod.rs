pub mod api;
pub mod channels;
pub mod web;

use crate::http::handlers::distribution;
use laravel::prelude::Router;

pub fn distribution(route: &mut Router) {
    route.get("/marketplace/catalog.json", distribution::index);
    route.get("/marketplace/packages/{driver}/{name}", distribution::show);
    route.get("/marketplace/packages/marketplace-1.0.0.zip", distribution::show);
}
