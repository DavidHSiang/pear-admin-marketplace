use laravel::{
    auth::{Authenticate, RedirectIfAuthenticated, RequireVerifiedEmail},
    http::middleware::Throttle,
    prelude::*,
};

use crate::http::{
    handlers::account::{home, registrations, sessions, verification},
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
                route.get("/developer", home);
            });
        });
    });
    route.fallback(async || laravel::abort(404));
}
