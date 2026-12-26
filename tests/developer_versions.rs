use app::models::User;
use laravel::testing::prelude::*;

fn isolated_storage() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

#[laravel::test(app=isolated_storage)]
async fn versions_require_verified_authors(app: Application) -> laravel::Result<()> {
    let path = "/developer/plugins/89/versions";
    app.post(path)
        .form([("version", "1.0")])
        .await
        .assert_redirect_to("/login");
    let unverified = User::factory().unverified().create().await?;
    app.post(path)
        .acting_as(&unverified)
        .form([("version", "1.0")])
        .await
        .assert_redirect_to("/verify-email");
    Ok(())
}
