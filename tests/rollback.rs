use app::{
    models::{User, snapshot, withdrawal},
    release,
};
use laravel::{db, testing::MakesConsoleRequests, testing::prelude::*};
use serde_json::json;
use std::fs;

fn isolated() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().join("market").to_str().unwrap())
        .with_env("MARKET_DISABLE_DIR", dir.path().join("control").to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

const CMD: &str = "marketplace:rollback";
const PATH: &str = "packages/sqlite/dict-2.0.0-sqlite.zip";

async fn two_snapshots() -> laravel::Result<(u64, u64)> {
    let release = release::verify(std::env::var("PEAR_MARKET_ARCHIVE").unwrap()).unwrap();
    let first = snapshot::activate(&release).await?;
    let mut catalog = release.catalog().clone();
    catalog.plugins.reverse();
    let bytes = serde_json::to_string(&catalog)?;
    let second = db::transaction(async |tx| {
        snapshot::lock_current(tx).await?;
        let id = snapshot::write_catalog(tx, &bytes, None).await?;
        snapshot::switch(tx, id).await?;
        Ok(id)
    })
    .await?;
    Ok((first, second))
}

fn activate<'a>(target: &'a str, generation: &'a str, hash: &'a str) -> [&'a str; 11] {
    [
        CMD,
        target,
        "--activate",
        "--generation",
        generation,
        "--catalog-sha256",
        hash,
        "--actor",
        "ops",
        "--reason",
        "回切已验证版本",
    ]
}

#[laravel::test(app=isolated)]
async fn explicit_preview_and_activation_bind_the_generation_catalog_and_actor(
    app: Application,
) -> laravel::Result<()> {
    let (first, second) = two_snapshots().await?;
    let target = first.to_string();
    let hash = release::CATALOG_SHA256;
    let archive = std::env::var("PEAR_MARKET_ARCHIVE").unwrap();
    app.command_args(["marketplace:import", &archive, "--activate"])
        .await
        .assert_failed()
        .assert_error_output_contains("marketplace:rollback");
    assert_eq!(snapshot::current().await?.unwrap().id, second);
    app.assert_database_count("audit_events", 1).await;
    app.command_args([CMD, &target]).await.assert_exit_code(2);
    app.command_args([CMD, &target, "--activate"]).await.assert_exit_code(2);
    app.command_args([CMD, &target, "--dry-run"])
        .await
        .assert_successful()
        .assert_output_contains("generation=2")
        .assert_output_contains(hash);
    app.command_args(activate(&target, "1", hash)).await.assert_failed();
    app.command_args(activate(&target, "2", &"0".repeat(64)))
        .await
        .assert_failed();
    let mut empty = activate(&target, "2", hash);
    empty[10] = "  ";
    app.command_args(empty).await.assert_exit_code(2);
    assert_eq!(snapshot::current().await?.unwrap().id, second);
    app.assert_database_count("audit_events", 1).await;
    app.command_args(activate(&target, "2", hash))
        .await
        .assert_successful()
        .assert_output_contains("generation=3");
    assert_eq!(snapshot::current().await?.unwrap().id, first);
    app.assert_database_has("audit_events",json!({"actor":"ops","action":"rollback","reason":"回切已验证版本","from_snapshot_id":second,"to_snapshot_id":first,"generation":3})).await;
    app.command_args(activate(&target, "2", hash)).await.assert_failed();
    app.assert_database_count("audit_events", 2).await;
    Ok(())
}

#[laravel::test(app=isolated)]
async fn rollback_rejects_missing_or_changed_blobs_and_mismatched_registration(
    app: Application,
) -> laravel::Result<()> {
    let (first, second) = two_snapshots().await?;
    let target = first.to_string();
    let package = snapshot::package(PATH).await?.unwrap();
    let blob = snapshot::blob_path(&package.sha256)?;
    let args = activate(&target, "2", release::CATALOG_SHA256);
    let bytes = fs::read(&blob)?;
    fs::remove_file(&blob)?;
    app.command_args(args)
        .await
        .assert_failed()
        .assert_error_output_contains("缺失");
    fs::write(&blob, vec![0; bytes.len()])?;
    app.command_args(args)
        .await
        .assert_failed()
        .assert_error_output_contains("摘要不符");
    fs::write(&blob, bytes)?;
    let package_id = package.id;
    db::query!("UPDATE package_identities SET driver='postgres' WHERE package_id={package_id}")
        .update()
        .await?;
    app.command_args(args)
        .await
        .assert_failed()
        .assert_error_output_contains("身份不匹配");
    db::query!("UPDATE package_identities SET driver='sqlite' WHERE package_id={package_id}")
        .update()
        .await?;
    db::query!("DELETE FROM snapshot_packages WHERE snapshot_id={first} AND package_id={package_id}")
        .delete()
        .await?;
    app.command_args(args)
        .await
        .assert_failed()
        .assert_error_output_contains("身份不匹配");
    db::query!("UPDATE snapshots SET catalog='damaged' WHERE id={first}")
        .update()
        .await?;
    app.command_args(args)
        .await
        .assert_failed()
        .assert_error_output_contains("目录摘要");
    assert_eq!(snapshot::current().await?.unwrap().id, second);
    app.assert_database_count("audit_events", 1).await;
    Ok(())
}

#[laravel::test(app=isolated)]
async fn a_withdrawn_package_prevents_preview_and_activation_even_with_a_current_generation(
    app: Application,
) -> laravel::Result<()> {
    let (first, _) = two_snapshots().await?;
    let target = first.to_string();
    let actor = User::factory().create().await?.id;
    db::query!("UPDATE users SET role='operator' WHERE id={actor}")
        .update()
        .await?;
    let actor = User::find_or_fail(actor).await?;
    let preview = serde_json::to_value(withdrawal::preview("withdraw", PATH).await?.unwrap())?;
    withdrawal::confirm(
        &actor,
        "withdraw",
        PATH,
        preview["generation"].as_u64().unwrap(),
        preview["digest"].as_str().unwrap(),
        "撤回已知损坏的包",
    )
    .await?;
    let safe = snapshot::current().await?.unwrap().id;
    app.command_args([CMD, &target, "--dry-run"])
        .await
        .assert_failed()
        .assert_error_output_contains("已撤回");
    app.command_args(activate(&target, "3", release::CATALOG_SHA256))
        .await
        .assert_failed()
        .assert_error_output_contains("已撤回");
    assert_eq!(snapshot::current().await?.unwrap().id, safe);
    app.get(format!("/marketplace/{PATH}")).await.assert_status(410);
    app.assert_database_count("audit_events", 2).await;
    Ok(())
}
