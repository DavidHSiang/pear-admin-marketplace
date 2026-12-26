use app::{
    jobs::ValidateRevision,
    models::{
        Plugin, User,
        revision::{PluginRevision, PluginVersion},
        snapshot,
    },
    release,
};
use laravel::{db, http::client::Attachment, queue, testing::MakesConsoleRequests, testing::prelude::*};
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

use serde_json::Value;

async fn confirmation(app: &Application, reviewer: &User, id: u64) -> Value {
    let response = app.get(format!("/reviews/{id}")).acting_as(reviewer).await;
    response.assert_ok();
    let detail = response.assert_inertia().page().props["detail"].clone();
    assert_eq!(detail["preview"]["issues"], json!([]));
    json!({"generation":detail["preview"]["generation"],"catalog_sha256":detail["preview"]["catalog_sha256"],"variant_set_sha256":detail["revision"]["variant_set_sha256"]})
}

#[laravel::test(app=isolated_storage)]
async fn confirmation_binds_role_generation_and_bytes_and_replacement_preserves_old_download(
    app: Application,
) -> laravel::Result<()> {
    let baseline = baseline().await?;
    let author = Author::new().await?;
    let reviewer = reviewer().await?;
    let v1 = author.submit(&app, "1.0", &["mysql", "sqlite"]).await?;
    let id = v1.id;
    let url = format!("/reviews/{id}/publications");
    let form = confirmation(&app, &reviewer, id).await;
    app.post(&url).await.assert_redirect_to("/login");
    app.post(&url)
        .acting_as(&author.user)
        .json(form.clone())
        .await
        .assert_forbidden();
    for (field, value) in [
        ("generation", json!(0)),
        ("catalog_sha256", json!("invalid")),
        ("variant_set_sha256", json!("invalid")),
    ] {
        let mut invalid = form.clone();
        invalid[field] = value;
        app.post(&url)
            .acting_as(&reviewer)
            .json(invalid)
            .await
            .assert_invalid(&["preview"]);
    }
    assert_eq!(snapshot::current().await?.unwrap().id, baseline);
    app.post(&url)
        .acting_as(&reviewer)
        .json(form.clone())
        .await
        .assert_redirect_to("/reviews");
    let first = snapshot::current().await?.unwrap();
    assert_eq!(first.catalog_sha256, form["catalog_sha256"]);
    app.assert_database_has("plugin_revisions", json!({"id":id,"state":"published"}))
        .await;
    app.assert_database_has(
        "plugin_versions",
        json!({"id":v1.version_id,"published_revision_id":id}),
    )
    .await;
    app.assert_database_has(
        "audit_events",
        json!({"action":"published","actor_id":reviewer.id,"revision_id":id,"generation":2}),
    )
    .await;
    let catalog = release::validate_catalog(first.catalog.as_bytes()).unwrap();
    let plugin = catalog
        .plugins
        .iter()
        .find(|p| p.id == author.plugin.plugin_key)
        .unwrap();
    let old_url = format!("/marketplace/{}", plugin.downloads["mysql"].file);
    assert_eq!(app.get(&old_url).await.bytes(), author.source("1.0").as_slice());
    let v2 = author.submit(&app, "2.0", &["sqlite"]).await?;
    let detail = format!("/reviews/{}", v2.id);
    app.get(&detail)
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.current.version", "1.0");
    let form = confirmation(&app, &reviewer, v2.id).await;
    app.post(format!("{detail}/publications"))
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_redirect_to("/reviews");
    let latest = snapshot::current().await?.unwrap();
    assert_ne!(first.id, latest.id);
    let catalog = release::validate_catalog(latest.catalog.as_bytes()).unwrap();
    let plugin = catalog
        .plugins
        .iter()
        .find(|p| p.id == author.plugin.plugin_key)
        .unwrap();
    assert_eq!(plugin.version, "2.0");
    assert_eq!(plugin.downloads.len(), 1);
    assert!(plugin.downloads.contains_key("sqlite"));
    assert_eq!(app.get(&old_url).await.bytes(), author.source("1.0").as_slice());
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn concurrent_previews_and_a_return_to_the_same_snapshot_cannot_overwrite_an_activation(
    app: Application,
) -> laravel::Result<()> {
    let original = baseline().await?;
    let a = Author::new().await?.submit(&app, "1.0", &["sqlite"]).await?;
    let b = Author::new().await?.submit(&app, "1.0", &["mysql"]).await?;
    let first = reviewer().await?;
    let second = reviewer().await?;
    let url_a = format!("/reviews/{}/publications", a.id);
    let url_b = format!("/reviews/{}/publications", b.id);
    let form_a = confirmation(&app, &first, a.id).await;
    let form_b = confirmation(&app, &second, b.id).await;
    let (response_a, response_b) = tokio::join!(
        async { app.post(&url_a).acting_as(&first).json(form_a.clone()).await },
        async { app.post(&url_b).acting_as(&second).json(form_b.clone()).await }
    );
    let (stale_url, stale_form) = if PluginRevision::find_or_fail(a.id).await?.state == "published" {
        response_a.assert_redirect_to("/reviews");
        response_b.assert_invalid(&["preview"]);
        (&url_b, form_b)
    } else {
        response_b.assert_redirect_to("/reviews");
        response_a.assert_invalid(&["preview"]);
        (&url_a, form_a)
    };
    app.assert_database_count("snapshots", 2).await;
    app.assert_database_count("package_identities", 32).await;
    app.command_args([
        "marketplace:rollback",
        &original.to_string(),
        "--activate",
        "--generation",
        "2",
        "--catalog-sha256",
        release::CATALOG_SHA256,
        "--actor",
        "管理员",
        "--reason",
        "回切正式目录",
    ])
    .await
    .assert_successful();
    app.post(stale_url)
        .acting_as(&first)
        .json(stale_form)
        .await
        .assert_invalid(&["preview"]);
    app.assert_database_count("snapshots", 2).await;
    app.assert_database_count("audit_events", 3).await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn a_tampered_or_conflicting_package_never_becomes_downloadable(app: Application) -> laravel::Result<()> {
    let original = baseline().await?;
    let author = Author::new().await?;
    let reviewer = reviewer().await?;
    let revision = author.submit(&app, "1.0", &["sqlite"]).await?;
    let id = revision.id;
    let url = format!("/reviews/{id}/publications");
    let form = confirmation(&app, &reviewer, id).await;
    let owner = author.user.id;
    db::query!("UPDATE users SET role='reviewer' WHERE id={owner}")
        .update()
        .await?;
    let owner = User::find_or_fail(owner).await?;
    app.post(&url)
        .acting_as(&owner)
        .json(form.clone())
        .await
        .assert_not_found();
    app.post(format!("/reviews/{id}/returns"))
        .acting_as(&owner)
        .json(json!({"reason":"自审"}))
        .await
        .assert_not_found();
    let file = app::models::revision::variants(id).await?.pop().unwrap();
    let private = app::models::revision::quarantine_path(&file.private_key)?;
    let good = std::fs::read(&private)?;
    std::fs::write(&private, vec![0; good.len()])?;
    app.post(&url)
        .acting_as(&reviewer)
        .json(form.clone())
        .await
        .assert_invalid(&["preview"]);
    std::fs::write(&private, good)?;
    let path = format!("packages/sqlite/{}-{}.zip", author.plugin.plugin_key, file.sha256);
    let wrong = "0".repeat(64);
    let package_id = db::query!("INSERT INTO packages(path,sha256,size) VALUES({path},{wrong},1) RETURNING id")
        .scalar::<u64>()
        .await?
        .unwrap();
    app.get(format!("/reviews/{id}"))
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null))
        .equals(
            "detail.preview.issues.0",
            "候选包路径已绑定不同内容或插件身份，请重新送审。",
        );
    app.post(&url)
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_invalid(&["preview"]);
    app.get(format!("/marketplace/{path}")).await.assert_not_found();
    app.assert_database_count("package_identities", 31).await;
    let hash = &file.sha256;
    let size = file.size;
    db::query!("UPDATE packages SET sha256={hash},size={size} WHERE id={package_id}")
        .update()
        .await?;
    db::query!(
        "INSERT INTO package_identities(package_id,plugin_key,version,driver)
        VALUES ({package_id},'unrelated','1.0','sqlite')"
    )
    .insert()
    .await?;
    app.get(format!("/reviews/{id}"))
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null))
        .equals(
            "detail.preview.issues.0",
            "候选包路径已绑定不同内容或插件身份，请重新送审。",
        );
    app.assert_database_count("snapshots", 1).await;
    app.assert_database_count("audit_events", 1).await;
    app.assert_database_has("plugin_revisions", json!({"id":id,"state":"submitted"}))
        .await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn a_broken_inherited_identity_cannot_be_replaced_by_an_unrelated_submission(
    app: Application,
) -> laravel::Result<()> {
    let original = baseline().await?;
    let author = Author::new().await?;
    let reviewer = reviewer().await?;
    let revision = author.submit(&app, "1.0", &["sqlite"]).await?;
    let id = revision.id;
    let form = confirmation(&app, &reviewer, id).await;
    db::query!("DELETE FROM package_identities WHERE driver='connector'")
        .delete()
        .await?;
    let url = format!("/reviews/{id}");
    app.get(&url)
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null));
    app.post(format!("{url}/publications"))
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_invalid(&["preview"]);
    app.assert_database_count("package_identities", 30).await;
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn adding_a_submission_to_a_full_one_mib_catalog_keeps_the_previous_snapshot(
    app: Application,
) -> laravel::Result<()> {
    baseline().await?;
    let author = Author::new().await?;
    let reviewer = reviewer().await?;
    let id = author.submit(&app, "1.0", &["sqlite"]).await?.id;
    let current = snapshot::current().await?.unwrap();
    let mut catalog = release::validate_catalog(current.catalog.as_bytes()).unwrap();
    let spare = 1024 * 1024 - serde_json::to_vec(&catalog)?.len();
    catalog.plugins[0].description.push_str(&"x".repeat(spare));
    let bytes = serde_json::to_string(&catalog)?;
    assert_eq!(bytes.len(), 1024 * 1024);
    let full = db::transaction(async |tx| {
        snapshot::lock_current(tx).await?;
        let full = snapshot::write_catalog(tx, &bytes, None).await?;
        snapshot::switch(tx, full).await?;
        Ok(full)
    })
    .await?;
    let response = app.get(format!("/reviews/{id}")).acting_as(&reviewer).await;
    response
        .assert_ok()
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null))
        .equals("detail.preview.issues.0", "catalog.json 超过 1 MiB");
    assert_eq!(snapshot::current().await?.unwrap().id, full);
    app.assert_database_count("package_identities", 31).await;
    Ok(())
}
