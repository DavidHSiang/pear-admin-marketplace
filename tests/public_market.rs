use std::{env, fs::File, io::Read};

use app::{models::snapshot, release};
use laravel::{
    http::{IntoResponse, Method},
    testing::prelude::*,
    view::Html,
};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const PAGE: &str = "/marketplace/index.html";

fn isolated_market() -> Application {
    let root = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", root.path().to_str().unwrap())
        .create();
    app.swap(root);
    app
}

#[laravel::test(app=isolated_market)]
async fn anonymous_market_leads_to_the_archived_sqlite_zip(app: Application) -> laravel::Result<()> {
    let archive = env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档");
    let verified = release::verify(&archive).unwrap();
    snapshot::activate(&verified).await?;

    let html = app.get(PAGE).await;
    let inertia = app
        .get(PAGE)
        .header("cookie", "other=private")
        .header("x-inertia", "true")
        .header("x-inertia-version", &html.assert_inertia().page().version)
        .await;
    for response in [&html, &inertia] {
        response
            .assert_ok()
            .assert_header_missing("set-cookie")
            .assert_header_missing("location");
        response
            .assert_inertia()
            .component("Marketplace/Index")
            .equals("catalogUrl", "/marketplace/catalog.json")
            .missing("auth")
            .missing("user")
            .missing("status")
            .missing("drafts");
    }
    html.assert_header_contains("content-type", "text/html");
    inertia.assert_header("x-inertia", "true");
    let page = inertia.json();
    let catalog_url = page["props"]["catalogUrl"].as_str().unwrap();
    let response = app.get(catalog_url).await;
    response
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_header_missing("location");
    response
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "SAMEORIGIN");
    let catalog = response.json();
    let plugins = catalog["plugins"].as_array().unwrap();
    let dict = plugins.iter().find(|plugin| plugin["id"] == "dict").unwrap();
    let download = &dict["downloads"]["sqlite"];
    let path = download["file"].as_str().unwrap();
    assert_eq!(path, "packages/sqlite/dict-2.0.0-sqlite.zip");

    let mut source = ZipArchive::new(File::open(archive)?)?;
    let mut original = Vec::new();
    source.by_name(path)?.read_to_end(&mut original)?;
    let base = catalog_url.rsplit_once('/').unwrap().0;
    let package = app.get(&format!("{base}/{path}")).await;
    package
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_header_missing("location");
    package
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "SAMEORIGIN");
    assert_eq!(package.bytes(), original.as_slice());
    assert_eq!(download["size"], original.len());
    assert_eq!(download["sha256"], hex::encode(Sha256::digest(package.bytes())));
    Ok(())
}

#[laravel::test]
async fn only_a_unique_embed_and_driver_lock_a_market_visit(app: Application) {
    for (query, mode, driver) in [
        ("", "standalone", None),
        ("db=unknown", "standalone", None),
        ("db=sqlite&embed=1", "locked", Some("sqlite")),
        ("q=dict&embed=1&db=mysql", "locked", Some("mysql")),
        ("em%62ed=1&d%62=postgres", "locked", Some("postgres")),
        ("embed=1", "invalid", None),
        ("embed=1&db=unknown", "invalid", None),
        ("embed=1&db=sqlite&db=mysql", "invalid", None),
        ("embed=1&db=sqlite&%64b=sqlite", "invalid", None),
        ("embed=0&db=postgres", "invalid", None),
        ("embed=1&embed=1&db=sqlite", "invalid", None),
        ("embed=1&db=sqlite&em%62ed=1", "invalid", None),
    ] {
        app.get(&format!("{PAGE}?{query}"))
            .await
            .assert_ok()
            .assert_header_missing("set-cookie")
            .assert_inertia()
            .equals("embedMode", mode)
            .equals("lockedDriver", driver);
    }
    app.get("/?embed=1&db=mysql")
        .await
        .assert_inertia()
        .equals("embedMode", "invalid")
        .equals("lockedDriver", serde_json::Value::Null);
}

const EMBED: &str = "/marketplace/index.html?db=sqlite&embed=1";
const DENY: &str = "frame-ancestors 'none'";

fn trusted_hosts() -> Application {
    app::testing::configure()
        .with_env("MARKET_FRAME_ANCESTORS", "https://admin.example,http://localhost:32123")
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/test/review", async || {
                    Html::raw("private review").with_header(
                        "content-security-policy",
                        "default-src 'self'; frame-ancestors *; object-src 'none'",
                    )
                });
            });
        })
        .create()
}

#[laravel::test(app=trusted_hosts)]
async fn only_an_embedded_public_document_allows_trusted_ancestors(app: Application) {
    for path in [
        EMBED,
        "/marketplace/index.html?embed=1&db=unknown",
        "/marketplace/index.html?embed=1",
        "/marketplace/index.html?embed=1&db=postgres&db=mysql",
    ] {
        let html = app
            .get(path)
            .header("origin", "https://untrusted.example")
            .header("referer", "https://untrusted.example/")
            .await;
        html.assert_ok()
            .assert_header_missing("set-cookie")
            .assert_header_missing("x-frame-options")
            .assert_header(
                "content-security-policy",
                "frame-ancestors https://admin.example http://localhost:32123",
            )
            .assert_header("cache-control", "no-store")
            .assert_header("referrer-policy", "no-referrer")
            .assert_header("x-content-type-options", "nosniff");
        if path != EMBED {
            html.assert_inertia().equals("embedMode", "invalid");
        }
    }
    for path in [
        "/",
        PAGE,
        "/?db=sqlite&embed=1",
        "/marketplace/index.html?embed=0&db=mysql",
        "/marketplace/index.html?embed=1&db=mysql&%65mbed=1",
    ] {
        app.get(path)
            .await
            .assert_ok()
            .assert_header("content-security-policy", DENY)
            .assert_header("x-frame-options", "DENY")
            .assert_header("x-content-type-options", "nosniff");
    }
    app.request(Method::HEAD, EMBED)
        .await
        .assert_ok()
        .assert_header("x-frame-options", "DENY");
    let page = app.get(EMBED).await.assert_inertia();
    app.get(EMBED)
        .header("x-inertia", "true")
        .header("x-inertia-version", &page.page().version)
        .await
        .assert_ok()
        .assert_header("x-inertia", "true")
        .assert_header("x-frame-options", "SAMEORIGIN")
        .assert_header("x-content-type-options", "nosniff")
        .assert_header_missing("content-security-policy")
        .assert_header_missing("set-cookie");
}

#[laravel::test(app=trusted_hosts)]
async fn sensitive_and_error_documents_keep_their_other_protections(app: Application) {
    app.get("/test/review?db=sqlite&embed=1")
        .await
        .assert_ok()
        .assert_see("private review")
        .assert_header("x-frame-options", "DENY")
        .assert_header(
            "content-security-policy",
            "default-src 'self'; object-src 'none'; frame-ancestors 'none'",
        )
        .assert_header("x-content-type-options", "nosniff");
    app.get("/missing?embed=1&db=mysql")
        .await
        .assert_not_found()
        .assert_header("x-frame-options", "DENY")
        .assert_header("content-security-policy", DENY);
}

#[laravel::test]
async fn any_invalid_origin_disables_the_entire_list() {
    for origin in [
        "",
        "*",
        "https://*.example",
        "https://admin.example/",
        "https://admin.example/path",
        "https://admin.example?query",
        "https://admin.example#part",
        "https://user@admin.example",
        "http://admin.example:8080",
        "http://localhost",
        "http://localhost:0",
        "http://localhost:99999",
        "https://admin.example;script-src",
        "https://admin.example\nhttps://evil.example",
        "https://admin.example https://evil.example",
        "https://admin.example,",
        "https://admin.example,http://remote.example",
        "https://admin.example,,https://other.example",
    ] {
        let app = app::testing::configure()
            .with_env("MARKET_FRAME_ANCESTORS", origin)
            .create();
        app.get(EMBED)
            .header("origin", "https://admin.example")
            .await
            .assert_ok()
            .assert_header("x-frame-options", "DENY")
            .assert_header("content-security-policy", DENY);
    }
    let app = app::testing::configure()
        .with_env("MARKET_FRAME_ANCESTORS", "https://admin.example:8443")
        .create();
    app.get(EMBED)
        .await
        .assert_ok()
        .assert_header_missing("x-frame-options")
        .assert_header("content-security-policy", "frame-ancestors https://admin.example:8443");
}
