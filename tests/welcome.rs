use laravel::testing::prelude::*;

#[laravel::test]
async fn the_home_page_is_the_anonymous_marketplace(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("Marketplace/Index")
        .equals("catalogUrl", "/marketplace/catalog.json")
        .missing("auth")
        .missing("status");
}
