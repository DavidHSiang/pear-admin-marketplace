use app::release;
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};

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

use laravel::{Application, db};
use std::process::Command;

async fn database_changes() -> String {
    db::query!("SELECT coalesce(json_agg((relname, n_tup_ins, n_tup_upd, n_tup_del) ORDER BY relname)::text, '[]') FROM pg_stat_user_tables")
        .scalar::<String>().await.unwrap().unwrap()
}

#[laravel::test]
async fn dry_run_reports_each_package_without_writing(_app: Application) {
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
    let url = env::var("DATABASE_URL").unwrap();
    let (base, _) = url.rsplit_once('/').unwrap();
    for path in [&original, &invalid] {
        let before = database_changes().await;
        let result = Command::new(env!("CARGO_BIN_EXE_pear-admin-marketplace"))
            .current_dir(dir.path())
            .env("APP_ENV", "testing")
            .env(
                "APP_KEY",
                &release::sha256(dir.path().as_os_str().as_encoded_bytes())[..32],
            )
            .env("DATABASE_URL", format!("{base}/{database}"))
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

use laravel::testing::MakesConsoleRequests;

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
    }
    Ok(())
}
