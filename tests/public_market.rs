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
