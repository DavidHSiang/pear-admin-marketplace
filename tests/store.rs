use std::{env, fs};

use app::{
    models::{User, snapshot, withdrawal},
    release,
};
use laravel::{db, testing::prelude::*};

fn website() -> Application {
    let storage = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("APP_URL", "https://site.example")
        .with_env("MARKET_SITE_MODE", "true")
        .with_env("MARKET_FRAME_ANCESTORS", "https://admin.example")
        .with_env("MARKET_STORAGE", storage.path().to_str().unwrap())
        .create();
    app.swap(storage);
    app
}

fn standalone() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "http://site.example")
        .with_env("MARKET_SITE_MODE", "false")
        .with_env("MARKET_TRUST_LOOPBACK_PROXY", "false")
        .create()
}

#[laravel::test(app=standalone)]
async fn standalone_keeps_the_original_market_entry(app: Application) -> laravel::Result<()> {
    app.get("/store").await.assert_not_found();
    app.get("/store/plugins/log").await.assert_not_found();
    app.get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Marketplace/Index");
    app.get("/login")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("marketUrl", "/");
    let user = User::factory().create().await?;
    app.post("/login")
        .with_ip([127, 0, 0, 1])
        .header("x-forwarded-proto", "https")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_authenticated_as(&user)
        .assert_header("location", "http://site.example/developer");
    Ok(())
}

#[laravel::test(app=website)]
async fn website_serves_anonymous_non_embeddable_market_and_links_from_the_portal(app: Application) {
    app.get("/login")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("marketUrl", "/store");
    let page = app.get("/store?embed=1&db=mysql").await;
    page.assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_header("content-security-policy", "frame-ancestors 'none'")
        .assert_header("x-frame-options", "DENY")
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("Marketplace/Store")
        .equals("catalogUrl", "/marketplace/catalog.json")
        .missing("embedMode")
        .missing("user");
    page.assert_head().link("canonical", "https://site.example/store");
    app.get("/marketplace/index.html?embed=1&db=mysql")
        .await
        .assert_ok()
        .assert_header("content-security-policy", "frame-ancestors https://admin.example")
        .assert_inertia()
        .equals("lockedDriver", "mysql");
}

#[laravel::test(app=website)]
async fn details_use_the_active_case_sensitive_catalog_and_fail_closed(app: Application) -> laravel::Result<()> {
    const PATH: &str = "/store/plugins/giftManager";
    let release = release::verify(env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap();
    snapshot::activate(&release).await?;
    let detail = app.get(format!("{PATH}?q=gift&db=mysql&embed=1")).await;
    detail
        .assert_ok()
        .assert_header("content-security-policy", "frame-ancestors 'none'")
        .assert_header("cache-control", "no-store")
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("Marketplace/Show")
        .equals("pluginId", "giftManager")
        .equals("catalog", release.catalog())
        .missing("user")
        .missing("problem");
    detail
        .assert_head()
        .title("兑换码管理 · 插件市场 · Pear Admin Laravel")
        .meta("description", "生成兑换码和管理菜单")
        .link("canonical", "https://site.example/store/plugins/giftManager");
    for path in ["/store/plugins/giftmanager", "/store/plugins/unknown"] {
        app.get(path)
            .await
            .assert_not_found()
            .assert_dont_see(".zip")
            .assert_inertia()
            .equals("problem", 404)
            .missing("catalog");
    }
    let marker = snapshot::storage_root().join("disable-ledger/head.json");
    let offline = marker.with_extension("offline");
    fs::rename(&marker, &offline)?;
    app.get(PATH)
        .await
        .assert_status(503)
        .assert_dont_see(".zip")
        .assert_inertia()
        .equals("problem", 503)
        .missing("catalog");
    fs::rename(offline, marker)?;
    app.get(PATH).await.assert_ok();
    Ok(())
}

#[laravel::test(app=website)]
async fn details_follow_variant_delisting_and_complete_withdrawal(app: Application) -> laravel::Result<()> {
    let release = release::verify(env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap();
    snapshot::activate(&release).await?;
    let id = User::factory().create().await?.id;
    db::query!("UPDATE users SET role='operator' WHERE id={id}")
        .update()
        .await?;
    let operator = User::find_or_fail(id).await?;
    for (mode, path) in [
        ("delist", "packages/sqlite/log-2.0.0-sqlite.zip"),
        ("withdraw", "packages/sqlite/monitor-2.0.0-sqlite.zip"),
    ] {
        let mut decision = serde_json::to_value(withdrawal::preview(mode, path).await?.unwrap())?;
        decision["reason"] = "测试撤回".into();
        app.post("/operations/withdrawals")
            .acting_as(&operator)
            .json(decision)
            .await
            .assert_redirect_to("/operations");
    }
    let page = app.get("/store/plugins/realip?db=sqlite").await;
    let props = page.assert_ok().assert_inertia();
    let catalog: release::Catalog = serde_json::from_value(props.page().props["catalog"].clone())?;
    let downloads = &catalog
        .plugins
        .iter()
        .find(|plugin| plugin.id == "realip")
        .unwrap()
        .downloads;
    assert!(!downloads.contains_key("sqlite"));
    assert!(downloads.contains_key("mysql"));
    app.get("/store/plugins/monitor")
        .await
        .assert_not_found()
        .assert_dont_see(".zip")
        .assert_inertia()
        .missing("catalog");
    Ok(())
}

fn proxied_standalone() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "http://site.example")
        .with_env("MARKET_SITE_MODE", "false")
        .with_env("MARKET_TRUST_LOOPBACK_PROXY", "true")
        .create()
}

#[laravel::test(app=proxied_standalone)]
async fn rollback_keeps_https_login_only_through_the_loopback_gateway(app: Application) -> laravel::Result<()> {
    app.get("/store").await.assert_not_found();
    app.get("/login")
        .await
        .assert_inertia()
        .equals("marketUrl", "/marketplace/index.html");
    let user = User::factory().create().await?;
    for (ip, target) in [
        ([127, 0, 0, 1], "https://site.example/developer"),
        ([127, 0, 0, 2], "http://site.example/developer"),
        ([203, 0, 113, 20], "http://site.example/developer"),
    ] {
        app.post("/login")
            .with_ip(ip)
            .header("x-forwarded-proto", "https")
            .form([("email", user.email.as_str()), ("password", "password")])
            .await
            .assert_authenticated_as(&user)
            .assert_header("location", target);
    }
    Ok(())
}
