use laravel::foundation::ApplicationBuilder;
use laravel::{Application, inertia, model};

use crate::config::services::{MarketFrames, Website};
use crate::http::middleware::{HandleInertiaRequests, example_middleware, market_frame_policy};
use crate::models::User;
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_config(|config, _| config.server.max_file_uploads = 1)
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, config| {
            if config.section::<Website>().enabled == Some(true) {
                routing.routes(routes::store);
            }
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .routes(routes::distribution)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, config| {
            let website = config.section::<Website>();
            if website.enabled == Some(true) || website.trust_loopback_proxy == Some(true) {
                middleware.trust_proxies(["127.0.0.1"]);
            }
            let origins = config
                .section::<MarketFrames>()
                .allowed_origins(config.app.env.as_str());
            middleware.prepend(market_frame_policy(origins));
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
