use std::{env, fs, path::PathBuf};

use app::{models::snapshot, release};
use laravel::{db, testing::prelude::*};

fn isolated_market() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().join("market").to_str().unwrap())
        .with_env("MARKET_DISABLE_DIR", dir.path().join("decisions").to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

fn ledger() -> PathBuf {
    snapshot::storage_root().parent().unwrap().join("decisions")
}

fn official() -> release::VerifiedRelease {
    release::verify(env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap()
}

#[laravel::test(app=isolated_market)]
async fn missing_independent_marker_closes_distribution_and_reimport(app: Application) -> laravel::Result<()> {
    let release = official();
    let id = snapshot::activate(&release).await?;
    let marker = ledger().join("head.json");
    assert!(marker.is_file(), "首次激活必须在备份外初始化禁用记录的水位");
    let path = "/marketplace/packages/marketplace-1.0.0.zip";
    let catalog = "/marketplace/catalog.json";
    app.get(path).await.assert_ok();
    fs::rename(&marker, ledger().join("offline"))?;
    for uri in [catalog, path] {
        app.get(uri)
            .await
            .assert_status(503)
            .assert_header("cache-control", "no-store");
    }
    assert!(snapshot::activate(&release).await.is_err());
    assert!(!marker.exists());
    fs::rename(ledger().join("offline"), &marker)?;
    assert_eq!(snapshot::current().await?.unwrap().id, id);
    app.get(catalog).await.assert_ok();
    let digest = release::sha256(b"not the trusted event");
    let payload = serde_json::json!({"reason":"伪造的记录"});
    db::query!(
        "INSERT INTO disable_events(sequence,previous_sha256,sha256,payload)
        VALUES (1,{digest},{digest},{payload})"
    )
    .insert()
    .await?;
    app.get(path).await.assert_status(503);
    Ok(())
}

use app::models::User;
use laravel::http::Method;
use serde_json::{Value, json};

const CONSOLE: &str = "/operations";
const CONFIRM: &str = "/operations/withdrawals";
const LOG: &str = "packages/sqlite/log-2.0.0-sqlite.zip";
const HELLO: &str = "packages/sqlite/helloworld-2.0.0-sqlite.zip";
const ALIAS: &str = "packages/mysql/helloworld-2.0.0-mysql.zip";

async fn operator() -> laravel::Result<User> {
    let id = User::factory().create().await?.id;
    db::query!("UPDATE users SET role='operator' WHERE id={id}")
        .update()
        .await?;
    User::find_or_fail(id).await
}

async fn preview(app: &Application, actor: &User, mode: &str, path: &str) -> Value {
    let response = app
        .get(format!("{CONSOLE}?mode={mode}&path={path}"))
        .acting_as(actor)
        .await;
    response.assert_ok().assert_inertia().component("Operations");
    let mut decision = response.assert_inertia().page().props["preview"].clone();
    assert_eq!(decision["path"], path);
    assert_eq!(decision["mode"], mode);
    decision["reason"] = json!("请停发该包");
    decision
}

#[laravel::test(app=isolated_market)]
async fn a_delist_rechecks_scope_role_and_required_driver_closure(app: Application) -> laravel::Result<()> {
    let release = official();
    snapshot::activate(&release).await?;
    let actor = operator().await?;
    let developer = User::factory().create().await?;
    app.get(CONSOLE).await.assert_redirect_to("/login");
    app.get(CONSOLE).acting_as(&developer).await.assert_forbidden();
    app.post(CONFIRM).acting_as(&developer).await.assert_forbidden();
    let chosen = preview(&app, &actor, "delist", LOG).await;
    assert!(chosen["affected"].to_string().contains("realip"));
    for (key, value, error) in [
        ("reason", json!(" "), "reason"),
        ("generation", json!(9999), "preview"),
        ("mode", json!("withdraw"), "preview"),
        ("path", json!(HELLO), "preview"),
        ("digest", json!("changed"), "preview"),
    ] {
        let mut stale = chosen.clone();
        stale[key] = value;
        app.post(CONFIRM)
            .acting_as(&actor)
            .json(stale)
            .await
            .assert_invalid(&[error]);
    }
    app.assert_database_empty("disable_events").await;
    let id = actor.id;
    db::query!("UPDATE users SET role='developer' WHERE id={id}")
        .update()
        .await?;
    app.post(CONFIRM)
        .acting_as(&actor)
        .json(chosen.clone())
        .await
        .assert_forbidden();
    db::query!("UPDATE users SET role='operator' WHERE id={id}")
        .update()
        .await?;
    app.post(CONFIRM)
        .acting_as(&actor)
        .json(chosen.clone())
        .await
        .assert_redirect_to(CONSOLE);
    app.post(CONFIRM)
        .acting_as(&actor)
        .json(chosen)
        .await
        .assert_invalid(&["preview"]);
    app.assert_database_count("disable_events", 1).await;
    app.assert_database_has(
        "audit_events",
        json!({"actor_id":actor.id,"reason":"请停发该包","action":"delisted"}),
    )
    .await;
    for method in [Method::HEAD, Method::GET] {
        app.request(method, format!("/marketplace/{LOG}"))
            .await
            .assert_status(410)
            .assert_header("cache-control", "no-store");
    }
    app.get("/marketplace/packages/mysql/log-2.0.0-mysql.zip")
        .await
        .assert_ok();
    let fresh = snapshot::current().await?.unwrap();
    let result = release::validate_catalog(fresh.catalog.as_bytes()).unwrap();
    for key in ["log", "realip"] {
        let plugin = result.plugins.iter().find(|p| p.id == key).unwrap();
        assert!(!plugin.downloads.contains_key("sqlite"));
        assert!(plugin.downloads.contains_key("mysql"));
    }
    assert!(snapshot::activate(&release).await.is_err());
    assert_eq!(snapshot::current().await?.unwrap().id, fresh.id);
    app.get(CONSOLE)
        .acting_as(&actor)
        .await
        .assert_inertia()
        .equals("events.0.action", "delisted")
        .equals("events.0.path", LOG)
        .equals("events.0.to_snapshot_id", fresh.id);
    app.get("/operations?actor=no-such-operator")
        .acting_as(&actor)
        .await
        .assert_inertia()
        .has_count("events", 0);
    Ok(())
}

#[laravel::test(app=isolated_market)]
async fn emergency_withdrawal_blocks_aliases_and_invalid_ledgers_fail_closed(app: Application) -> laravel::Result<()> {
    snapshot::activate(&official()).await?;
    let actor = operator().await?;
    let marker = ledger().join("head.json");
    let empty = fs::read(&marker)?;
    let decision = preview(&app, &actor, "withdraw", HELLO).await;
    assert!(decision["paths"].to_string().contains(ALIAS));
    app.post(CONFIRM)
        .acting_as(&actor)
        .json(decision)
        .await
        .assert_redirect_to(CONSOLE);
    let path = format!("/marketplace/{ALIAS}");
    app.get(&path).await.assert_status(410);
    app.assert_database_count("disabled_hashes", 1).await;
    app.assert_database_has("audit_events", json!({"actor_id":actor.id,"action":"withdrawn"}))
        .await;
    let event = ledger().join("event-00000000000000000001.json");
    let bytes = fs::read(&event)?;
    let head = fs::read(&marker)?;
    fs::write(&marker, empty)?;
    app.get(&path).await.assert_status(503);
    fs::write(&marker, head)?;
    fs::write(&event, b"{}")?;
    app.get(&path).await.assert_status(503);
    fs::write(&event, bytes)?;
    app.get(&path).await.assert_status(410);
    db::query!("DELETE FROM disabled_hashes").delete().await?;
    app.get(&path).await.assert_status(503);
    Ok(())
}

#[laravel::test(app=isolated_market)]
async fn only_an_explicit_upgrade_of_an_untouched_legacy_database_can_initialize(
    app: Application,
) -> laravel::Result<()> {
    const INIT: &str = "marketplace:initialize-disables --actor=maintainer --confirm-no-prior-disables";
    app.command(INIT).await.assert_exit_code(1);
    snapshot::activate(&official()).await?;
    let marker = ledger().join("head.json");
    fs::remove_file(&marker)?;
    app.command(INIT).await.assert_exit_code(1);
    db::query!("UPDATE current_snapshot SET generation=0").update().await?;
    app.command(INIT).await.assert_exit_code(1);
    db::query!("DELETE FROM audit_events").delete().await?;
    app.command("marketplace:initialize-disables --actor=maintainer")
        .await
        .assert_exit_code(2);
    fs::write(ledger().join("orphan"), b"unexpected")?;
    app.command(INIT).await.assert_exit_code(1);
    fs::remove_file(ledger().join("orphan"))?;
    db::query!("UPDATE snapshots SET catalog=catalog||' '").update().await?;
    app.command(INIT).await.assert_exit_code(1);
    let original = std::str::from_utf8(official().catalog_bytes())?.to_owned();
    db::query!("UPDATE snapshots SET catalog={original}").update().await?;
    assert!(!marker.exists());
    app.get("/marketplace/catalog.json").await.assert_status(503);
    app.command(INIT).await.assert_successful();
    app.get("/marketplace/catalog.json").await.assert_ok();
    app.assert_database_has(
        "audit_events",
        json!({"actor":"maintainer","action":"initialized","generation":1}),
    )
    .await;
    app.command(INIT).await.assert_exit_code(1);
    fs::remove_file(&marker)?;
    app.command(INIT).await.assert_exit_code(1);
    assert!(!marker.exists());
    Ok(())
}
