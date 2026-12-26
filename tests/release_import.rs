use app::{models::snapshot, release};
use laravel::{
    Application,
    config::database::{Database, Source},
    db,
    testing::MakesConsoleRequests,
};
use sha2::{Digest, Sha256};
use std::process::Command;
use std::{env, fs, path::PathBuf};
use url::Url;

fn official_archive() -> PathBuf {
    env::var_os("PEAR_MARKET_ARCHIVE")
        .expect("请设置 PEAR_MARKET_ARCHIVE")
        .into()
}

#[laravel::test]
fn official_archive_yields_original_catalog_and_every_package() {
    let verified = release::verify(official_archive()).expect("正式归档应通过");
    assert_eq!(verified.catalog_bytes().len(), 9298);
    assert_eq!(
        hex::encode(Sha256::digest(verified.catalog_bytes())),
        "8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979"
    );
    assert_eq!(verified.packages().len(), 31);
    let catalog: serde_json::Value = serde_json::from_slice(verified.catalog_bytes()).unwrap();
    let plugins = catalog["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 10);
    for entry in plugins
        .iter()
        .flat_map(|plugin| ["postgres", "mysql", "sqlite"].map(|driver| &plugin["downloads"][driver]))
        .chain([&catalog["connector"]])
    {
        let path = entry["file"].as_str().unwrap();
        let bytes = &verified.packages()[path];
        assert_eq!(entry["size"], bytes.len());
        assert_eq!(entry["sha256"], hex::encode(Sha256::digest(bytes)));
    }
}

#[laravel::test]
fn a_changed_zip_signature_fails_before_parsing() {
    let mut bytes = fs::read(official_archive()).unwrap();
    bytes[0] ^= 1;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("changed.zip");
    fs::write(&file, bytes).unwrap();
    let error = release::verify(file).err().expect("篡改后必须拒绝");
    assert!(error.contains("归档 SHA-256"), "{error}");
}

async fn database_changes() -> String {
    db::query!("SELECT coalesce(json_agg((relname, n_tup_ins, n_tup_upd, n_tup_del) ORDER BY relname)::text, '[]') FROM pg_stat_user_tables")
        .scalar::<String>().await.unwrap().unwrap()
}

fn child_database_url(app: &Application, database: &str) -> Url {
    let config = app.config().section::<Database>();
    let Source::Url(raw) = &config.connections[&config.default].source else {
        panic!("试导入测试需要 PostgreSQL URL");
    };
    let mut uri = Url::parse(raw).expect("无效的测试数据库地址");
    uri.set_path(database);
    // PostgreSQL gives a dbname query option precedence over the path.
    if uri.query_pairs().any(|(k, _)| k == "dbname") {
        let options = uri
            .query_pairs()
            .into_owned()
            .filter(|(k, _)| k != "dbname")
            .collect::<Vec<_>>();
        uri.set_query(None);
        if !options.is_empty() {
            uri.query_pairs_mut().extend_pairs(options);
        }
    }
    uri
}

#[test]
fn child_database_keeps_test_environment_connection_options() {
    let dir = tempfile::tempdir().unwrap();
    let source = "postgres://tester@localhost/base?sslmode=require&sslrootcert=/tmp/cert.pem&dbname=base";
    fs::write(dir.path().join(".env.testing"), format!("DATABASE_URL={source}\n")).unwrap();
    let mut builder = app::configure().for_testing(dir.path());
    if env::var_os("DATABASE_URL").is_some() {
        builder = builder.with_env("DATABASE_URL", source);
    }
    let app = builder.create();
    let url = child_database_url(&app, "base_2");
    assert_eq!(url.path(), "/base_2");
    assert_eq!(
        url.query_pairs().into_owned().collect::<Vec<_>>(),
        vec![
            ("sslmode".to_owned(), "require".to_owned()),
            ("sslrootcert".to_owned(), "/tmp/cert.pem".to_owned())
        ]
    );
}

#[laravel::test]
async fn dry_run_reports_each_package_without_writing(app: Application) {
    let dir = tempfile::tempdir().unwrap();
    let storage = dir.path().join("storage/app/marketplace");
    fs::create_dir_all(&storage).unwrap();
    let original = official_archive().canonicalize().unwrap();
    let invalid = dir.path().join("tampered.zip");
    fs::write(&invalid, b"invalid").unwrap();
    let database = db::query!("SELECT current_database()::text")
        .scalar::<String>()
        .await
        .unwrap()
        .unwrap();
    let url = child_database_url(&app, &database);
    for path in [&original, &invalid] {
        let before = database_changes().await;
        let result = Command::new(env!("CARGO_BIN_EXE_pear-admin-marketplace"))
            .current_dir(dir.path())
            .env("APP_ENV", "testing")
            .env(
                "APP_KEY",
                &release::sha256(dir.path().as_os_str().as_encoded_bytes())[..32],
            )
            .env("DATABASE_URL", url.as_str())
            .env_remove("DB_WRITE_URL")
            .env_remove("DB_READ_HOSTS")
            .env("MARKET_STORAGE", &storage)
            .arg("marketplace:import")
            .arg(path)
            .arg("--dry-run")
            .output()
            .unwrap();
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        if path == &original {
            assert!(result.status.success(), "{output}");
            assert_eq!(output.matches("插件通过 ").count(), 10);
            assert_eq!(output.matches("驱动包通过 ").count(), 30);
            assert_eq!(output.matches("入口包通过 ").count(), 1);
            for file in release::verify(&original).unwrap().packages().keys() {
                assert!(output.contains(file), "{file}");
            }
        } else {
            assert!(!result.status.success());
            assert!(output.contains("归档 SHA-256"), "{output}");
        }
        assert_eq!(before, database_changes().await);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(fs::read_dir(dir.path().join("storage")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(storage.parent().unwrap()).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&storage).unwrap().count(), 0);
        assert_eq!(fs::read(&invalid).unwrap(), b"invalid");
    }
}

fn isolated_storage() -> Application {
    let root = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", root.path().to_str().unwrap())
        .create();
    app.swap(root);
    app
}

#[laravel::test(app=isolated_storage)]
async fn explicit_activation_is_idempotent(app: Application) -> laravel::Result<()> {
    let archive = official_archive();
    let file = archive.to_str().unwrap();
    let expected = release::verify(&archive).unwrap();
    for _ in 0..2 {
        app.command_args(["marketplace:import", file, "--activate"])
            .await
            .assert_successful()
            .assert_error_output_contains("激活成功");
        let counts=db::query!("SELECT (SELECT count(*) FROM snapshots), (SELECT count(*) FROM packages), (SELECT count(*) FROM snapshot_packages), (SELECT count(*) FROM current_snapshot)")
            .select_one_as::<(i64,i64,i64,i64)>().await?.unwrap();
        assert_eq!(counts, (1, 31, 31, 1));
        let catalog = db::query!(
            "SELECT catalog FROM snapshots JOIN current_snapshot ON snapshots.id = current_snapshot.snapshot_id"
        )
        .scalar::<String>()
        .await?
        .unwrap();
        assert_eq!(catalog.as_bytes(), expected.catalog_bytes());
        for (path, bytes) in expected.packages() {
            let package = snapshot::package(path).await?.unwrap();
            assert_eq!(package.size, bytes.len() as i64);
            assert_eq!(package.sha256, release::sha256(bytes));
            assert_eq!(&fs::read(snapshot::blob_path(&package.sha256)?)?, bytes);
        }
    }
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn invalid_mode_or_input_cannot_create_a_snapshot(app: Application) -> laravel::Result<()> {
    let archive = official_archive();
    let file = archive.to_str().unwrap();
    app.command_args(["marketplace:import", file]).await.assert_exit_code(2);
    app.command_args(["marketplace:import", file, "--dry-run", "--activate"])
        .await
        .assert_exit_code(2);
    let bad = snapshot::storage_root().join("broken.zip");
    fs::write(&bad, b"bad zip")?;
    app.command_args(["marketplace:import", bad.to_str().unwrap(), "--activate"])
        .await
        .assert_failed()
        .assert_error_output_contains("SHA-256");
    assert!(!snapshot::storage_root().join("blobs").exists());
    assert!(snapshot::current().await?.is_none());
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn partial_writes_and_corrupt_existing_blobs_are_retryable_without_replacement(
    _app: Application,
) -> laravel::Result<()> {
    let release = release::verify(official_archive()).unwrap();
    let first = release.packages().values().next().unwrap();
    let last = release.packages().values().last().unwrap();
    let first_path = snapshot::blob_path(&release::sha256(first))?;
    let last_path = snapshot::blob_path(&release::sha256(last))?;
    fs::create_dir_all(&last_path)?;
    let stale = first_path.with_extension(format!("{}.0.part", std::process::id()));
    fs::write(&stale, b"incomplete")?;
    assert!(snapshot::activate(&release).await.is_err());
    assert_eq!(&fs::read(&first_path)?, first);
    assert_eq!(fs::read(stale)?, b"incomplete");
    assert!(snapshot::current().await?.is_none());
    fs::remove_dir(&last_path)?;
    let tampered = vec![0; last.len()];
    fs::write(&last_path, &tampered)?;
    let error = snapshot::activate(&release).await.unwrap_err();
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(fs::read(&last_path)?, tampered);
    assert!(snapshot::blob_path("../invalid").is_err());
    assert!(snapshot::current().await?.is_none());
    fs::remove_file(&last_path)?;
    let id = snapshot::activate(&release).await?;
    assert_eq!(snapshot::current().await?.unwrap().id, id);
    assert_eq!(&fs::read(&last_path)?, last);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn late_path_conflict_rolls_back_new_rows_and_keeps_the_old_pointer(_app: Application) -> laravel::Result<()> {
    let release = release::verify(official_archive()).unwrap();
    let path = release.packages().keys().last().unwrap().as_str();
    let hash = "0".repeat(64);
    db::transaction(async |tx| app::models::withdrawal::initialize(tx).await).await?;
    let catalog = std::str::from_utf8(release.catalog_bytes())?;
    let archive_hash = release::ARCHIVE_SHA256;
    let catalog_hash = release::CATALOG_SHA256;
    let old_id = db::query!(
        "INSERT INTO snapshots(archive_sha256,catalog_sha256,catalog)
        VALUES ({archive_hash},{catalog_hash},{catalog}) RETURNING id"
    )
    .scalar::<u64>()
    .await?
    .unwrap();
    db::query!("INSERT INTO current_snapshot(id,snapshot_id) VALUES (1,{old_id})")
        .insert()
        .await?;
    let package = db::query!("INSERT INTO packages(path,sha256,size) VALUES ({path},{hash},3) RETURNING id")
        .scalar::<u64>()
        .await?
        .unwrap();
    db::query!("INSERT INTO snapshot_packages(snapshot_id,package_id) VALUES ({old_id},{package})")
        .insert()
        .await?;
    db::query!(
        "INSERT INTO package_identities(package_id,plugin_key,version,driver)
        VALUES ({package},'example','1.0','sqlite')"
    )
    .insert()
    .await?;
    let old = snapshot::blob_path(&hash)?;
    fs::create_dir_all(old.parent().unwrap())?;
    fs::write(&old, b"old")?;
    let error = snapshot::activate(&release).await.unwrap_err();
    assert!(error.to_string().contains("路径冲突"), "{error}");
    assert_eq!(snapshot::current().await?.unwrap().id, old_id);
    assert_eq!(snapshot::package(path).await?.unwrap().sha256, hash);
    assert_eq!(fs::read(old)?, b"old");
    let counts=db::query!("SELECT (SELECT count(*) FROM snapshots), (SELECT count(*) FROM packages), (SELECT count(*) FROM snapshot_packages)")
        .select_one_as::<(i64,i64,i64)>().await?.unwrap();
    assert_eq!(counts, (1, 1, 1));
    Ok(())
}
