use super::{Draft, isolated_storage, package};
use app::{
    models::{
        revision::{self, PluginRevision},
        snapshot,
    },
    release,
};
use laravel::{db, http::client::Attachment, queue, testing::prelude::*};
use std::fs;

#[laravel::test(app=isolated_storage)]
async fn retained_drivers_are_copied_only_from_the_current_head(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let a = draft.upload(&app, "postgres", "", package("pg")).await?;
    let mysql = package("mysql");
    let b = draft.upload(&app, "mysql", "postgres", mysql.clone()).await?;
    assert_eq!(revision::variants(b.id).await?.len(), 2);
    let c = draft
        .upload(&app, "sqlite", "postgres,mysql", package("sqlite"))
        .await?;
    let files = revision::variants(c.id).await?;
    assert_eq!(files.len(), 3);
    let replaced = draft.upload(&app, "postgres", "sqlite,mysql", package("pg2")).await?;
    let latest = revision::variants(replaced.id).await?;
    assert_eq!(latest.len(), 3);
    assert_ne!(c.variant_set_sha256, replaced.variant_set_sha256);
    for (before, after) in files.iter().zip(&latest) {
        assert_eq!(before.driver, after.driver);
        assert_eq!(before.private_key == after.private_key, before.driver != "postgres");
        assert_eq!(before.sha256 == after.sha256, before.driver != "postgres");
        assert_eq!(
            release::sha256(&fs::read(revision::quarantine_path(&before.private_key)?)?),
            before.sha256
        );
    }
    assert_eq!(PluginRevision::find_or_fail(a.id).await?.state, "superseded");
    let remove = app
        .post(draft.revisions())
        .acting_as(&draft.user)
        .form([
            ("revision_id", replaced.id.to_string().as_str()),
            ("keep", "mysql"),
            ("changelog", "仅保留一份"),
        ])
        .await;
    remove.assert_redirect_to(draft.workspace());
    let single = draft.head().await?;
    assert_eq!(single.state, "pending");
    let kept = revision::variants(single.id).await?;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].driver, "mysql");
    assert_eq!(kept[0].sha256, release::sha256(&mysql));
    let plugin_id = draft.plugin.id;
    db::query!("UPDATE plugins SET description='新版介绍' WHERE id={plugin_id}")
        .update()
        .await?;
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([
            ("revision_id", single.id.to_string().as_str()),
            ("keep", "mysql"),
            ("changelog", "改正文案"),
        ])
        .await
        .assert_redirect_to(draft.workspace());
    let corrected = draft.head().await?;
    assert_eq!(corrected.changelog, "改正文案");
    assert_eq!(corrected.variant_set_sha256, single.variant_set_sha256);
    assert_eq!(corrected.metadata.description, "新版介绍");
    assert_eq!(
        PluginRevision::find_or_fail(single.id).await?.metadata.description,
        draft.plugin.description
    );
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([
            ("revision_id", corrected.id.to_string().as_str()),
            ("changelog", "只存草稿"),
        ])
        .await
        .assert_redirect_to(draft.workspace());
    let empty = draft.head().await?;
    assert_eq!(empty.state, "draft");
    assert!(empty.next_dispatch_at.is_none());
    assert!(revision::variants(empty.id).await?.is_empty());
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn invalid_inheritance_rolls_back_without_removing_other_files(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let original = package("sqlite");
    let head = draft.upload(&app, "sqlite", "", original.clone()).await?;
    let id = head.id.to_string();
    let dir = snapshot::storage_root().join("quarantine");
    let old = revision::variants(head.id).await?.remove(0);
    for keep in ["sqlite", "sqlite,sqlite", "oracle", "mysql"] {
        app.post(draft.revisions())
            .acting_as(&draft.user)
            .form([("revision_id", id.as_str()), ("driver", "sqlite"), ("keep", keep)])
            .attach("package", Attachment::from_data(package("copy"), "copy.zip"))
            .await
            .assert_invalid(&["keep"]);
    }
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([("revision_id", id.as_str()), ("private_key", old.private_key.as_str())])
        .await
        .assert_invalid(&["private_key"]);
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([
            (
                "revision_id",
                draft.version.head_revision_id.unwrap().to_string().as_str(),
            ),
            ("keep", "sqlite"),
        ])
        .await
        .assert_invalid(&["revision_id"]);
    assert_eq!(draft.head().await?.id, head.id);
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    assert_eq!(fs::read(revision::quarantine_path(&old.private_key)?)?, original);
    let revision_id = head.id;
    db::query!("UPDATE plugin_revisions SET state='submitted' WHERE id={revision_id}")
        .update()
        .await?;
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([("revision_id", id.as_str()), ("driver", "sqlite")])
        .attach("package", Attachment::from_data(package("blocked"), "blocked.zip"))
        .await
        .assert_invalid(&["revision_id"]);
    let version_id = head.version_id;
    db::query!("UPDATE plugin_versions SET published_revision_id={revision_id} WHERE id={version_id}")
        .update()
        .await?;
    db::query!("UPDATE plugin_revisions SET state='ready' WHERE id={revision_id}")
        .update()
        .await?;
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([("revision_id", id.as_str())])
        .await
        .assert_invalid(&["revision_id"]);
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    assert_eq!(draft.head().await?.id, head.id);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn package_and_multipart_limits_are_independent(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let first = draft.head().await?;
    let form = [("driver", "postgres"), ("revision_id", &first.id.to_string())];
    let path = draft.revisions();
    app.post(&path)
        .acting_as(&draft.user)
        .form(form)
        .attach(
            "package",
            Attachment::from_data(vec![0; release::MAX_PACKAGE + 1], "over.zip"),
        )
        .await
        .assert_invalid(&["package"]);
    app.post(&path)
        .acting_as(&draft.user)
        .form(form)
        .attach("package", Attachment::from_data(vec![0; 65 * 1024 * 1024], "form.zip"))
        .await
        .assert_status(413);
    assert_eq!(draft.head().await?.id, first.id);
    let accepted = draft
        .upload(&app, "postgres", "", vec![0; release::MAX_PACKAGE])
        .await?;
    assert_eq!(
        revision::variants(accepted.id).await?[0].size,
        release::MAX_PACKAGE as i64
    );
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn failed_revision_insert_cleans_only_the_newly_written_attachment(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let first = draft.upload(&app, "sqlite", "", package("saved")).await?;
    let id = first.id;
    let file = revision::variants(id).await?.remove(0);
    let path = revision::quarantine_path(&file.private_key)?;
    // Reserve the next number without moving the head to force a unique violation after writing the upload.
    db::query!(
        "INSERT INTO plugin_revisions(version_id,revision_no,parent_revision_id,author_id,metadata,changelog,state,variant_set_sha256)
         SELECT version_id,revision_no+1,id,author_id,metadata,changelog,'draft',variant_set_sha256
         FROM plugin_revisions WHERE id={id}"
    ).insert().await?;
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([
            ("driver", "mysql"),
            ("revision_id", &id.to_string()),
            ("keep", "sqlite"),
        ])
        .attach("package", Attachment::from_data(package("conflict"), "db.zip"))
        .await
        .assert_internal_server_error();
    assert_eq!(draft.head().await?.id, id);
    assert_eq!(fs::read_dir(path.parent().unwrap())?.count(), 1);
    assert_eq!(release::sha256(&fs::read(path)?), file.sha256);
    app.assert_database_count("revision_variants", 1).await;
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn quarantine_unavailable_leaves_the_previous_head_untouched(app: Application) -> laravel::Result<()> {
    let draft = Draft::create(&app).await?;
    let first = draft.head().await?;
    let blocked = snapshot::storage_root().join("quarantine");
    fs::write(&blocked, b"keep")?;
    app.post(draft.revisions())
        .acting_as(&draft.user)
        .form([("driver", "postgres"), ("revision_id", &first.id.to_string())])
        .attach("package", Attachment::from_data(package("test"), "db.zip"))
        .await
        .assert_invalid(&["package"]);
    assert_eq!(draft.head().await?.id, first.id);
    assert_eq!(fs::read(&blocked)?, b"keep");
    Ok(())
}
