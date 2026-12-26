use std::{env, fs, path::PathBuf};

use app::{
    models::{User, snapshot, withdrawal},
    release,
};
use laravel::{db, testing::prelude::*};
use serde_json::json;

fn isolated_market() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().join("private").to_str().unwrap())
        .with_env("MARKET_DISABLE_DIR", dir.path().join("ledger").to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

fn root() -> PathBuf {
    snapshot::storage_root().parent().unwrap().to_path_buf()
}

fn official() -> release::VerifiedRelease {
    release::verify(env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap()
}

const COMMAND: &str = "marketplace:recovery";
const LOG: &str = "packages/sqlite/log-2.0.0-sqlite.zip";
const REALIP: &str = "packages/sqlite/realip-2.0.0-sqlite.zip";
const HELLO: &str = "packages/mysql/helloworld-2.0.0-mysql.zip";

async fn disable(app: &Application, mode: &str, path: &str) -> laravel::Result<()> {
    let id = User::factory().create().await?.id;
    db::query!("UPDATE users SET role='operator' WHERE id={id}")
        .update()
        .await?;
    let actor = User::find_or_fail(id).await?;
    let item = withdrawal::preview(mode, path).await?.unwrap();
    let mut body = serde_json::to_value(item)?;
    body["reason"] = json!("恢复演练");
    app.post("/operations/withdrawals")
        .acting_as(&actor)
        .json(body)
        .await
        .assert_redirect_to("/operations");
    Ok(())
}

#[laravel::test(app=isolated_market)]
async fn export_keeps_only_the_current_permitted_graph(app: Application) -> laravel::Result<()> {
    let release = official();
    snapshot::activate(&release).await?;
    fs::write(snapshot::storage_root().join("draft.zip"), b"private")?;
    disable(&app, "delist", LOG).await?;
    disable(&app, "withdraw", HELLO).await?;
    let out = root().join("public-copy");
    let args = [COMMAND, "--export", out.to_str().unwrap()];
    app.command_args([COMMAND, "--check"]).await.assert_successful();
    app.command_args(args).await.assert_successful();
    let bytes = fs::read(out.join("catalog.json"))?;
    let active = snapshot::current().await?.unwrap();
    assert_eq!(bytes, active.catalog.as_bytes());
    release::validate_catalog(&bytes).unwrap();
    for path in [
        LOG,
        REALIP,
        HELLO,
        "packages/sqlite/helloworld-2.0.0-sqlite.zip",
        "draft.zip",
        "head.json",
    ] {
        assert!(!out.join(path).exists(), "{path}");
    }
    let kept = "packages/mysql/log-2.0.0-mysql.zip";
    assert_eq!(fs::read(out.join(kept))?, release.packages()[kept]);
    app.command_args(args).await.assert_exit_code(1);
    app.assert_database_count("disable_events", 2).await;
    Ok(())
}

#[laravel::test(app=isolated_market)]
async fn stale_and_incomplete_sources_cannot_produce_a_copy(app: Application) -> laravel::Result<()> {
    let release = official();
    snapshot::activate(&release).await?;
    let id = snapshot::current().await?.unwrap().id;
    let out = root().join("incomplete");
    let args = [COMMAND, "--export", out.to_str().unwrap()];
    app.command_args([
        COMMAND,
        "--restore-database",
        "pear_market_restore_fake",
        "--actor",
        "operator",
        "--reason",
        "演练",
    ])
    .await
    .assert_exit_code(1);
    let marker = root().join("ledger/head.json");
    let old = fs::read(&marker)?;
    disable(&app, "delist", LOG).await?;
    let current = fs::read(&marker)?;
    fs::write(&marker, old)?;
    app.command_args(args).await.assert_exit_code(1);
    fs::remove_file(&marker)?;
    app.command_args(args).await.assert_exit_code(1);
    fs::write(&marker, current)?;
    let hash = release::sha256(&release.packages()[HELLO]);
    fs::remove_file(snapshot::blob_path(&hash)?)?;
    app.command_args(args).await.assert_exit_code(1);
    assert!(!out.exists());
    assert_ne!(snapshot::current().await?.unwrap().id, id);
    Ok(())
}

#[laravel::test(app=isolated_market)]
async fn replay_requires_a_contiguous_prefix_and_never_reopens_downloads(app: Application) -> laravel::Result<()> {
    let release = official();
    let id = snapshot::activate(&release).await?;
    disable(&app, "delist", LOG).await?;
    disable(&app, "withdraw", HELLO).await?;
    db::query!("DELETE FROM disabled_hashes").delete().await?;
    db::query!("DELETE FROM disabled_paths WHERE sequence=2")
        .delete()
        .await?;
    db::query!("DELETE FROM disable_events WHERE sequence=2")
        .delete()
        .await?;
    db::query!("DELETE FROM audit_events WHERE action='withdrawn'")
        .delete()
        .await?;
    db::query!("UPDATE current_snapshot SET snapshot_id={id}")
        .update()
        .await?;
    app.get("/marketplace/catalog.json").await.assert_status(503);
    let gap = root().join("ledger/event-00000000000000000001.json");
    let saved = fs::read(&gap)?;
    fs::remove_file(&gap)?;
    assert!(db::transaction(async |tx| withdrawal::replay(tx).await).await.is_err());
    fs::write(&gap, saved)?;
    let recovered = db::transaction(async |tx| {
        snapshot::lock_current(tx).await?;
        assert_eq!(withdrawal::replay(tx).await?, 2);
        assert_eq!(withdrawal::replay(tx).await?, 2);
        withdrawal::filtered_catalog(tx, release.catalog()).await
    })
    .await?;
    let filtered = serde_json::to_string(&recovered)?;
    for path in [LOG, REALIP, HELLO] {
        assert!(!filtered.contains(path));
    }
    app.get("/marketplace/catalog.json").await.assert_status(503);
    app.get(format!("/marketplace/{HELLO}")).await.assert_status(410);
    app.assert_database_count("disable_events", 2).await;
    app.assert_database_has("audit_events", json!({"action":"withdrawn","reason":"恢复演练"}))
        .await;
    Ok(())
}
