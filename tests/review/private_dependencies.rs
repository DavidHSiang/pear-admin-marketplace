use super::*;

async fn register(
    app: &Application,
    owner: &User,
    key: &str,
    access: &str,
    required: &[&str],
) -> laravel::Result<Author> {
    app.post("/developer/plugins")
        .acting_as(owner)
        .json(json!({
            "plugin_key": key, "name": key, "description": "备份与恢复", "category": "extension",
            "access": access, "price_cents": if access == "paid" { 100 } else { 0 }, "required": required,
        }))
        .await
        .assert_redirect();
    let plugin = Plugin::query()
        .filter(Plugin::owner_id.eq(owner.id) & Plugin::plugin_key.eq(key))
        .first_or_fail()
        .await?;
    Ok(Author {
        user: User::find_or_fail(owner.id).await?,
        plugin,
        target: None,
    })
}

fn assert_dependency_error(revision: &PluginRevision) {
    let report = revision.validation_report.as_ref().unwrap();
    assert_eq!(revision.state, "invalid", "{report:?}");
    assert_eq!(report["variants"][0]["ok"], true, "{report:?}");
    assert_eq!(report["issues"][0]["field"], "catalog", "{report:?}");
}

#[laravel::test(app=isolated_storage)]
async fn private_extensions_use_the_owners_saved_plugins_without_changing_the_catalog(
    app: Application,
) -> laravel::Result<()> {
    let original = baseline().await?;
    let catalog = snapshot::current().await?.unwrap().catalog;
    let owner = official().await?;
    let other = official().await?;
    let core = register(&app, &owner, "backup", "private", &[]).await?;
    let saved = core.submit(&app, "1.0.0", &release::DRIVERS).await?;
    assert_eq!(saved.state, "published");
    let extension = register(&app, &owner, "backup-s3", "private", &["backup"]).await?;
    let published = extension.submit(&app, "1.0.0", &release::DRIVERS).await?;
    assert_eq!(published.state, "published", "{:?}", published.validation_report);
    app.assert_database_has(
        "plugins",
        json!({"id":extension.plugin.id,"restricted_revision_id":published.id}),
    )
    .await;
    let variants = app::models::revision::variants(published.id).await?;
    assert_eq!(variants.len(), release::DRIVERS.len());
    for file in variants {
        let download = format!("/developer/library/{}/{}", published.id, file.driver);
        let response = app.get(&download).acting_as(&owner).await;
        response.assert_ok().assert_header_contains("cache-control", "no-store");
        assert_eq!(response.bytes(), extension.source("1.0.0").as_slice());
        app.get(&download).acting_as(&other).await.assert_not_found();
        app.get(format!(
            "/marketplace/packages/{}/backup-s3-{}.zip",
            file.driver, file.sha256
        ))
        .await
        .assert_not_found();
    }
    let dependent = register(&app, &owner, "restore", "private", &["backup-s3"]).await?;
    assert_eq!(dependent.submit(&app, "1.0.0", &["sqlite"]).await?.state, "published");
    app.assert_database_empty("submission_events").await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    assert_eq!(app.get("/marketplace/catalog.json").await.bytes(), catalog.as_bytes());
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn private_dependencies_are_invisible_to_other_authors_and_public_or_paid_submissions(
    app: Application,
) -> laravel::Result<()> {
    baseline().await?;
    let owner = official().await?;
    let other = official().await?;
    let core = register(&app, &owner, "backup", "private", &[]).await?;
    assert_eq!(core.submit(&app, "1.0.0", &["sqlite"]).await?.state, "published");
    for (author, key, access) in [
        (&other, "backup-s3", "private"),
        (&owner, "backup-webdav", "free"),
        (&owner, "backup-sftp", "paid"),
    ] {
        let extension = register(&app, author, key, access, &["backup"]).await?;
        let rejected = extension.ready(&app, "1.0.0", &["sqlite"]).await?;
        assert_dependency_error(&rejected);
    }
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn private_dependencies_need_a_saved_revision_for_every_requested_driver(
    app: Application,
) -> laravel::Result<()> {
    baseline().await?;
    let owner = official().await?;
    let core = register(&app, &owner, "backup", "private", &[]).await?;
    let draft = core.ready(&app, "1.0.0", &["sqlite"]).await?;
    assert_eq!(draft.state, "ready");
    let extension = register(&app, &owner, "backup-s3", "private", &["backup"]).await?;
    assert_dependency_error(&extension.ready(&app, "1.0.0", &["sqlite"]).await?);
    app.post(core.submission_path(&draft))
        .acting_as(&owner)
        .await
        .assert_redirect_to(core.workspace());
    assert_dependency_error(&extension.ready(&app, "1.1.0", &["sqlite", "mysql"]).await?);
    let ready = extension.ready(&app, "1.2.0", &["sqlite"]).await?;
    assert_eq!(ready.state, "ready");
    assert_eq!(core.submit(&app, "2.0.0", &["mysql"]).await?.state, "published");
    app.post(extension.submission_path(&ready))
        .acting_as(&owner)
        .await
        .assert_invalid(&["revision_id"]);
    app.get(format!("/developer/library/{}/sqlite", ready.id))
        .acting_as(&owner)
        .await
        .assert_not_found();
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn a_private_update_cannot_create_a_dependency_cycle(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let owner = official().await?;
    let mut core = register(&app, &owner, "backup", "private", &[]).await?;
    let saved = core.submit(&app, "1.0.0", &["sqlite"]).await?;
    let extension = register(&app, &owner, "backup-s3", "private", &["backup"]).await?;
    assert_eq!(extension.submit(&app, "1.0.0", &["sqlite"]).await?.state, "published");
    app.patch(core.workspace())
        .acting_as(&owner)
        .json(json!({
            "name": "backup", "category": "extension", "description": "备份与恢复", "required": ["backup-s3"],
        }))
        .await
        .assert_redirect_to(core.workspace());
    core.plugin = Plugin::find_or_fail(core.plugin.id).await?;
    assert_dependency_error(&core.ready(&app, "2.0.0", &["sqlite"]).await?);
    app.get(format!("/developer/library/{}/sqlite", saved.id))
        .acting_as(&owner)
        .await
        .assert_ok();
    Ok(())
}
