use super::*;
use laravel::db;

pub(super) fn job(revision: &PluginRevision) -> ValidateRevision {
    ValidateRevision {
        revision_id: revision.id,
        variant_set_sha256: revision.variant_set_sha256.clone(),
        dispatch_generation: revision.dispatch_generation,
    }
}
pub(super) async fn baseline() -> laravel::Result<u64> {
    let verified = release::verify(std::env::var("PEAR_MARKET_ARCHIVE").unwrap()).unwrap();
    snapshot::activate(&verified).await
}
pub(super) fn source(plugin: &Plugin) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let key = &plugin.plugin_key;
    zip.start_file(format!("{key}/src/mod.rs"), SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"compile_error!(\"never execute\");").unwrap();
    zip.start_file(format!("{key}/plugin.toml"), SimpleFileOptions::default())
        .unwrap();
    write!(
        zip,
        "[plugin]\nid='{key}'\nname={:?}\ncategory='{}'\nversion='1.0'\nstandalone=true\ndefault_enabled={}\n",
        plugin.name, plugin.category, plugin.default_enabled
    )
    .unwrap();
    zip.finish().unwrap().into_inner()
}

#[laravel::test(app=isolated_storage)]
async fn worker_validates_private_bytes_without_running_them(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let snapshot_id = baseline().await?;
    let draft = Draft::create(&app).await?;
    let pending = draft.upload(&app, "sqlite", "", source(&draft.plugin)).await?;
    let mut stale = job(&pending);
    stale.variant_set_sha256 = release::sha256(b"other");
    app.job(stale).await.assert_succeeded();
    assert_eq!(draft.head().await?.state, "pending");
    app.job(job(&pending)).await.assert_succeeded();
    let checked = draft.head().await?;
    assert_eq!(checked.state, "ready");
    assert_eq!(checked.validation_snapshot_id, Some(snapshot_id));
    assert_eq!(checked.validation_report.as_ref().unwrap()["variants"][0]["ok"], true);
    let invalid = draft.upload(&app, "mysql", "sqlite", package("untrusted")).await?;
    app.job(job(&invalid)).await.assert_succeeded();
    let rejected = draft.head().await?;
    assert_eq!(rejected.state, "invalid");
    let report = rejected.validation_report.unwrap();
    assert_eq!(report["variants"][0]["driver"], "mysql");
    assert_eq!(report["variants"][0]["ok"], false);
    assert_eq!(report["variants"][1]["ok"], true);
    assert!(!report.to_string().contains("quarantine"));
    assert_eq!(snapshot::current().await?.unwrap().id, snapshot_id);
    Ok(())
}

async fn expire(id: u64) -> laravel::Result<()> {
    db::query!("UPDATE plugin_revisions SET next_dispatch_at=CURRENT_TIMESTAMP-INTERVAL '1 minute' WHERE id={id}")
        .update()
        .await?;
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn redispatch_is_bounded_and_invalidates_stale_attempts(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    baseline().await?;
    let draft = Draft::create(&app).await?;
    let initial = draft.upload(&app, "sqlite", "", source(&draft.plugin)).await?;
    assert_eq!(app::jobs::redispatch().await?, 0);
    for round in 1..=2 {
        expire(initial.id).await?;
        assert_eq!(app::jobs::redispatch().await?, 1);
        app.job(job(&initial)).await.assert_succeeded();
        let head = draft.head().await?;
        assert_eq!(head.redispatch_rounds, round);
        assert_eq!(head.dispatch_generation, initial.dispatch_generation + round);
        assert_eq!(head.state, "pending");
        assert_eq!(app::jobs::redispatch().await?, 0);
    }
    expire(initial.id).await?;
    assert_eq!(app::jobs::redispatch().await?, 0);
    assert_eq!(draft.head().await?.state, "interrupted");
    Ok(())
}
