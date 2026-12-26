use crate::{config::services::Website, http::handlers::marketplace};
use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }

    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let config = laravel::config();
        let website = config.section::<Website>();
        let market_url = match (website.enabled, website.trust_loopback_proxy) {
            (Some(true), _) => "/store",
            (_, Some(true)) => marketplace::PATH,
            _ => "/",
        };
        Ok(props! {
            name => config.app.name.clone(),
            marketUrl => market_url,
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
