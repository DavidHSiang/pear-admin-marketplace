use std::{collections::BTreeSet, env, fs, io::Read, path::PathBuf};

use app::{models::snapshot, release};
use laravel::{db, http::Method, testing::prelude::*};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const CATALOG: &str = "/marketplace/catalog.json";
const CONNECTOR: &str = "/marketplace/packages/marketplace-1.0.0.zip";

fn isolated_storage() -> Application {
    let root = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", root.path().to_str().unwrap())
        .create();
    app.swap(root);
    app
}

fn original() -> PathBuf {
    env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档").into()
}

#[laravel::test(app=isolated_storage)]
async fn every_registered_download_matches_the_original_archive(app: Application) -> laravel::Result<()> {
    let verified = release::verify(original()).unwrap();
    snapshot::activate(&verified).await?;
    snapshot::activate(&verified).await?;
    let mut source = ZipArchive::new(fs::File::open(original())?)?;
    let mut catalog = Vec::new();
    source.by_name("catalog.json")?.read_to_end(&mut catalog)?;
    let response = app.get(CATALOG).await;
    response
        .assert_ok()
        .assert_header_missing("location")
        .assert_header("cache-control", "no-store")
        .assert_header_contains("content-type", "application/json")
        .assert_header("content-length", "9298");
    assert_eq!(response.bytes(), catalog.as_slice());
    assert_eq!(hex::encode(Sha256::digest(response.bytes())), release::CATALOG_SHA256);
    let data: serde_json::Value = serde_json::from_slice(&catalog)?;
    assert_eq!(data["format"], 1);
    let plugins = data["plugins"].as_array().unwrap();
    let ids: BTreeSet<_> = plugins.iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!((plugins.len(), ids.len()), (10, 10));
    assert!(!ids.contains("marketplace"));
    assert_eq!(data["connector"]["id"], "marketplace");
    let mut paths = BTreeSet::new();
    for download in plugins
        .iter()
        .flat_map(|p| ["postgres", "mysql", "sqlite"].map(|d| &p["downloads"][d]))
        .chain([&data["connector"]])
    {
        let path = download["file"].as_str().unwrap();
        assert!(paths.insert(path));
        let mut expected = Vec::new();
        source.by_name(path)?.read_to_end(&mut expected)?;
        let url = format!("/marketplace/{path}");
        let result = app.get(&url).await;
        result
            .assert_ok()
            .assert_header_missing("location")
            .assert_header("cache-control", "no-store")
            .assert_header("content-type", "application/zip")
            .assert_header("content-length", &expected.len().to_string())
            .assert_header_contains("content-disposition", path.rsplit('/').next().unwrap());
        assert_eq!(result.bytes(), expected.as_slice(), "{path}");
        assert_eq!(download["sha256"], hex::encode(Sha256::digest(result.bytes())));
        assert_eq!(download["size"], result.bytes().len());
    }
    assert_eq!(paths.len(), 31);
    for path in [CATALOG, CONNECTOR] {
        let head = app.request(Method::HEAD, path).await;
        head.assert_ok()
            .assert_header("cache-control", "no-store")
            .assert_header_present("content-length");
        assert!(head.bytes().is_empty());
    }
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn inactive_missing_and_unregistered_files_cannot_be_downloaded(app: Application) -> laravel::Result<()> {
    app.get(CATALOG).await.assert_not_found();
    app.get(CONNECTOR).await.assert_not_found();
    let verified = release::verify(original()).unwrap();
    snapshot::activate(&verified).await?;
    let package = snapshot::package("packages/marketplace-1.0.0.zip").await?.unwrap();
    let package_id = package.id;
    db::query!(
        "INSERT INTO packages(path,sha256,size)
        SELECT 'packages/sqlite/unlinked.zip',sha256,size FROM packages WHERE id={package_id}"
    )
    .insert()
    .await?;
    for path in [
        "/marketplace/packages/sqlite/unlinked.zip",
        "/marketplace/packages/sqlite/unregistered.zip",
        "/marketplace/packages/mariadb/dict-2.0.0-mysql.zip",
        "/marketplace/packages/sqlite/%2e%2e%2fmarketplace-1.0.0.zip",
        "/marketplace/packages/postgres/dict-2.0.0-sqlite.zip",
        "/marketplace/packages/market.js",
        "/marketplace/market.js",
        "/api/marketplace/catalog.json",
        &format!("/storage/app/marketplace/blobs/{}", package.sha256),
        &format!("/storage/blobs/{}", package.sha256),
        &format!("/marketplace/blobs/{}", package.sha256),
    ] {
        app.get(path).await.assert_not_found();
    }
    let blob = snapshot::blob_path(&package.sha256)?;
    let mut damaged = fs::read(&blob)?;
    damaged[0] ^= 1;
    fs::write(&blob, &damaged)?;
    for method in [Method::GET, Method::HEAD] {
        let response = app.request(method, CONNECTOR).await;
        response.assert_status(503).assert_header("cache-control", "no-store");
        assert_ne!(response.bytes(), damaged.as_slice());
    }
    fs::write(&blob, b"short")?;
    app.get(CONNECTOR)
        .await
        .assert_status(503)
        .assert_header("cache-control", "no-store");
    fs::remove_file(blob)?;
    app.get(CONNECTOR)
        .await
        .assert_status(503)
        .assert_header("cache-control", "no-store");
    app.get(CATALOG).await.assert_ok();
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn statistics_only_count_verified_gets_and_scope_by_owner(app: Application) -> laravel::Result<()> {
    use app::models::User;
    let archive = release::verify(original()).unwrap();
    snapshot::activate(&archive).await?;
    let author = User::factory().create().await?;
    let operator = User::factory().create().await?;
    let id = operator.id;
    db::query!("UPDATE users SET role='operator' WHERE id={id}")
        .update()
        .await?;
    let operator = User::find_or_fail(id).await?;
    let path = "/marketplace/packages/sqlite/dict-2.0.0-sqlite.zip";
    app.get("/statistics").await.assert_redirect_to("/login");
    app.get("/statistics")
        .acting_as(&operator)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("total", 0);
    app.get(CONNECTOR).await.assert_ok();
    app.request(Method::HEAD, path).await.assert_ok();
    app.get(path).await.assert_ok();
    app.get(path).await.assert_ok();
    app.get(CATALOG).await.assert_ok();
    app.get("/marketplace/packages/sqlite/missing.zip")
        .await
        .assert_not_found();
    let package = snapshot::package(path.trim_start_matches("/marketplace/"))
        .await?
        .unwrap();
    let file = snapshot::blob_path(&package.sha256)?;
    fs::write(file, b"corrupt")?;
    app.get(path).await.assert_status(503);
    app.get("/statistics")
        .acting_as(&operator)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Statistics")
        .equals("total", 3)
        .has_count("rows", 2);
    for (filters, expected) in [
        ("driver=connector", 1),
        ("plugin=dict&driver=sqlite&version=2.0.0", 2),
        ("driver=mysql", 0),
        ("version=5.0.0", 0),
        ("from=2020-01-01&to=2020-01-01", 0),
    ] {
        app.get(format!("/statistics?{filters}"))
            .acting_as(&operator)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("total", expected);
    }
    app.get("/statistics?plugin=dict&role=operator")
        .acting_as(&author)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("total", 0);
    Ok(())
}
