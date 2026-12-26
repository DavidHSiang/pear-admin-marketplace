use app::{
    jobs::ValidateRevision,
    models::{
        Plugin, User,
        revision::{PluginRevision, PluginVersion},
        snapshot,
    },
    release,
};
use laravel::{db, http::client::Attachment, queue, testing::prelude::*};
use serde_json::json;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn isolated_storage() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

async fn baseline() -> laravel::Result<u64> {
    let archive = release::verify(std::env::var("PEAR_MARKET_ARCHIVE").unwrap()).unwrap();
    snapshot::activate(&archive).await
}

async fn reviewer() -> laravel::Result<User> {
    let id = User::factory().create().await?.id;
    db::query!("UPDATE users SET role='reviewer' WHERE id={id}")
        .update()
        .await?;
    User::find_or_fail(id).await
}

struct Author {
    user: User,
    plugin: Plugin,
}

impl Author {
    async fn new() -> laravel::Result<Self> {
        let user = User::factory().create().await?;
        let plugin = Plugin::factory().for_(Plugin::owner, &user).create().await?;
        Ok(Self { user, plugin })
    }

    fn workspace(&self) -> String {
        format!("/developer/plugins/{}", self.plugin.id)
    }

    fn source(&self, version: &str) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let key = &self.plugin.plugin_key;
        zip.start_file(format!("{key}/src/mod.rs"), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"compile_error!(\"untrusted\");").unwrap();
        zip.start_file(format!("{key}/plugin.toml"), SimpleFileOptions::default())
            .unwrap();
        write!(zip,"[plugin]\nid='{key}'\nname={:?}\ncategory='example'\nversion='{version}'\nstandalone=true\ndefault_enabled=false\n",self.plugin.name).unwrap();
        zip.finish().unwrap().into_inner()
    }

    async fn submit(&self, app: &Application, version: &str, drivers: &[&str]) -> laravel::Result<PluginRevision> {
        let _queue = queue::fake();
        let workspace = self.workspace();
        let versions = format!("{workspace}/versions");
        let lookup = || {
            PluginVersion::query()
                .filter(PluginVersion::plugin_id.eq(self.plugin.id) & PluginVersion::version.eq(version))
        };
        if !lookup().exists().await? {
            app.post(&versions)
                .acting_as(&self.user)
                .form([("version", version), ("changelog", "首稿")])
                .await
                .assert_redirect_to(&workspace);
        }
        let mut v = lookup().first_or_fail().await?;
        let path = format!("{versions}/{}/revisions", v.id);
        for (index, driver) in drivers.iter().enumerate() {
            app.post(&path)
                .acting_as(&self.user)
                .attach("package", Attachment::from_data(self.source(version), "plugin.zip"))
                .form([
                    ("revision_id", v.head_revision_id.unwrap().to_string().as_str()),
                    ("driver", *driver),
                    ("keep", drivers[..index].join(",").as_str()),
                    ("changelog", "本次修改"),
                ])
                .await
                .assert_redirect_to(&workspace);
            v = PluginVersion::find_or_fail(v.id).await?;
        }
        let id = v.head_revision_id.unwrap();
        let revision = PluginRevision::find_or_fail(id).await?;
        app.job(ValidateRevision {
            revision_id: id,
            variant_set_sha256: revision.variant_set_sha256,
            dispatch_generation: revision.dispatch_generation,
        })
        .await
        .assert_succeeded();
        app.post(format!("{path}/{id}/submissions"))
            .acting_as(&self.user)
            .await
            .assert_redirect_to(&workspace);
        PluginRevision::find_or_fail(id).await
    }
}

#[laravel::test(app=isolated_storage)]
async fn only_independent_verified_reviewers_see_the_submitted_head(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let author = Author::new().await?;
    let submission = author.submit(&app, "1.0", &["sqlite"]).await?;
    let id = submission.id;
    let detail = format!("/reviews/{id}");
    let unverified = User::factory().unverified().create().await?;
    let reviewer = reviewer().await?;
    for path in ["/reviews", &detail] {
        app.get(path).await.assert_redirect_to("/login");
        app.get(path)
            .acting_as(&unverified)
            .await
            .assert_redirect_to("/verify-email");
        app.get(path).acting_as(&author.user).await.assert_forbidden();
    }
    app.get("/reviews")
        .acting_as(&reviewer)
        .await
        .assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_inertia()
        .component("Reviews")
        .equals("queue.0.id", id)
        .equals("queue.0.author", &author.user.name)
        .equals("queue.0.drivers.0", "sqlite")
        .equals("detail", json!(null));
    let response = app.get(&detail).acting_as(&reviewer).await;
    response
        .assert_ok()
        .assert_inertia()
        .component("Reviews")
        .equals("detail.id", id)
        .equals("detail.revision.validation_report.ok", true)
        .equals("detail.revision.variant_set_sha256", submission.variant_set_sha256)
        .equals("detail.current", json!(null))
        .equals("detail.revision.variants.0.driver", "sqlite");
    let props = serde_json::to_string(&response.assert_inertia().page().props)?;
    for private in ["private_key", "quarantine", "dispatch_generation", "untrusted"] {
        assert!(!props.contains(private));
    }
    let owner = author.user.id;
    db::query!("UPDATE users SET role='reviewer' WHERE id={owner}")
        .update()
        .await?;
    let owner = User::find_or_fail(owner).await?;
    app.get("/reviews")
        .acting_as(&owner)
        .await
        .assert_inertia()
        .equals("queue", json!([]));
    app.get(&detail).acting_as(&owner).await.assert_not_found();
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn returning_and_resubmitting_preserves_original_reason_and_public_snapshot(
    app: Application,
) -> laravel::Result<()> {
    let original = baseline().await?;
    let author = Author::new().await?;
    let first = author.submit(&app, "1.0", &["sqlite"]).await?;
    let id = first.id;
    let path = format!("/reviews/{id}/returns");
    let reviewer = reviewer().await?;
    app.post(&path).acting_as(&author.user).await.assert_forbidden();
    for reason in ["  \n ", &"字".repeat(2001)] {
        app.post(&path)
            .acting_as(&reviewer)
            .form([("reason", reason)])
            .await
            .assert_invalid(&["reason"]);
    }
    let reason = "请确认数据库支持范围。";
    app.post(&path)
        .acting_as(&reviewer)
        .form([("reason", reason)])
        .await
        .assert_redirect_to("/reviews");
    app.assert_database_has(
        "audit_events",
        json!({"action":"returned","actor_id":reviewer.id,"revision_id":id,"reason":reason,"generation":1}),
    )
    .await;
    app.get(format!("/reviews/{id}"))
        .acting_as(&reviewer)
        .await
        .assert_not_found();
    app.get(author.workspace())
        .acting_as(&author.user)
        .await
        .assert_inertia()
        .equals("versions.0.revisions.0.return_reason", reason);
    let next = author.submit(&app, "1.0", &["sqlite"]).await?;
    assert_eq!(next.parent_revision_id, Some(id));
    app.post(&path)
        .acting_as(&reviewer)
        .form([("reason", "覆盖旧原因")])
        .await
        .assert_invalid(&["preview"]);
    app.get("/reviews")
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("queue.0.id", next.id);
    app.assert_database_has(
        "plugin_revisions",
        json!({"id":id,"state":"returned","return_reason":reason}),
    )
    .await;
    app.assert_database_count("submission_events", 2).await;
    app.assert_database_count("audit_events", 2).await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn preview_validates_all_bytes_and_never_registers_private_uploads(app: Application) -> laravel::Result<()> {
    let original = baseline().await?;
    let author = Author::new().await?;
    let revision = author.submit(&app, "1.0", &["sqlite", "mysql"]).await?;
    let id = revision.id;
    let reviewer = reviewer().await?;
    let url = format!("/reviews/{id}");
    let response = app.get(&url).acting_as(&reviewer).await;
    response
        .assert_ok()
        .assert_inertia()
        .equals("detail.preview.generation", 1)
        .equals("detail.preview.issues", json!([]))
        .equals("detail.preview.count", 11);
    let preview = response.assert_inertia().page().props["detail"]["preview"].clone();
    assert!((1..=1048576).contains(&preview["bytes"].as_u64().unwrap()));
    assert_eq!(preview["catalog_sha256"].as_str().unwrap().len(), 64);
    let files = app::models::revision::variants(id).await?;
    assert_eq!(files.len(), 2);
    let first = &files[0];
    let private = app::models::revision::quarantine_path(&first.private_key)?;
    let proposed = format!(
        "/marketplace/packages/{}/{}-{}.zip",
        first.driver, author.plugin.plugin_key, first.sha256
    );
    app.get(&proposed).await.assert_not_found();
    let good = std::fs::read(&private)?;
    std::fs::write(&private, vec![0; good.len()])?;
    app.get(&url)
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null));
    std::fs::write(&private, good)?;
    std::fs::remove_file(app::models::revision::quarantine_path(&files[1].private_key)?)?;
    app.get(&url)
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null));
    app.get(&proposed).await.assert_not_found();
    app.assert_database_count("package_identities", 31).await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}
