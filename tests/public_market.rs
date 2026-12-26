use std::{env, fs::File, io::Read};

use app::{models::snapshot, release};
use laravel::testing::prelude::*;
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
