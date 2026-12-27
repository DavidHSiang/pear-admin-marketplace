use laravel::{
    auth::{Authenticate, RedirectIfAuthenticated, RequireVerifiedEmail},
    http::middleware::{LimitUploads, Throttle},
    prelude::*,
};

use crate::http::{
    handlers::{
        access,
        account::{registrations, sessions, verification},
        developer, distribution, operations, reviews, revisions, statistics,
    },
    middleware::private_pages,
};

pub fn routes(route: &mut Router) {
    route.middleware(private_pages).group(|route| {
        route.middleware(RedirectIfAuthenticated).group(|route| {
            route.get("/register", registrations::create);
            route
                .post("/register", registrations::store)
                .middleware(Throttle::per_minute(6).bucket("registration"));
            route.get("/login", sessions::create);
            route.post("/login", sessions::store);
        });

        route.middleware(Authenticate).group(|route| {
            route.post("/logout", sessions::destroy);
            route.get("/verify-email", verification::notice);
            route
                .post("/verify-email", verification::resend)
                .middleware(Throttle::per_minute(6).bucket("verification-resend"));
            route
                .get("/verify-email/{id}/{hash}", verification::verify)
                .middleware(Throttle::per_minute(6).bucket("verification-verify"));
            route.middleware(RequireVerifiedEmail).group(|route| {
                route.middleware(reviews::require_reviewer).group(|route| {
                    route.get("/reviews", reviews::index);
                    route.get("/reviews/{revision}", reviews::show);
                    route.post("/reviews/{revision}/returns", reviews::returns::store);
                    route.post("/reviews/{revision}/publications", reviews::publications::store);
                });
                route.get("/operations", operations::index);
                route.post("/operations/withdrawals", operations::withdrawals::store);
                route.get("/statistics", statistics::index);
                route.get("/developer", developer::home);
                route.get("/developer/theme-previews/{revision}", distribution::preview);
                route.get("/developer/library", access::library);
                route.get("/developer/library/{revision}/{driver}", distribution::restricted);
                route.post("/developer/plugins/{plugin}/listing", access::update_listing);
                route.get("/developer/plugins", developer::index);
                route.post("/developer/plugins", developer::store);
                route.get("/developer/plugins/{plugin}", developer::show);
                route.patch("/developer/plugins/{plugin}", developer::update);
                route.post("/developer/plugins/{plugin}/versions", revisions::versions::store);
                route
                    .post(
                        "/developer/plugins/{plugin}/versions/{version}/revisions",
                        revisions::store,
                    )
                    .middleware(LimitUploads::bytes(68157440));
                route.post(
                    "/developer/plugins/{plugin}/versions/{version}/revisions/{revision}/submissions",
                    revisions::submissions::store,
                );
                route.post(
                    "/developer/plugins/{plugin}/versions/{version}/revisions/{revision}/retries",
                    revisions::retries::store,
                );
            });
        });
    });
    route.fallback(async || laravel::abort(404));
}
