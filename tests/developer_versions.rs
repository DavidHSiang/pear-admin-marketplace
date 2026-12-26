#[path = "developer/checks.rs"]
mod checks;
#[path = "developer/revision_schema.rs"]
mod revision_schema;
#[path = "developer/submissions.rs"]
mod submissions;
#[path = "developer/variants.rs"]
mod variants;

use app::models::User;
use laravel::testing::prelude::*;

fn isolated_storage() -> Application {
    let dir = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", dir.path().to_str().unwrap())
        .create();
    app.swap(dir);
    app
}

#[laravel::test(app=isolated_storage)]
async fn versions_require_verified_authors(app: Application) -> laravel::Result<()> {
    let path = "/developer/plugins/89/versions";
    app.post(path)
        .form([("version", "1.0")])
        .await
        .assert_redirect_to("/login");
    let unverified = User::factory().unverified().create().await?;
    app.post(path)
        .acting_as(&unverified)
        .form([("version", "1.0")])
        .await
        .assert_redirect_to("/verify-email");
    Ok(())
}

use app::{
    jobs::ValidateRevision,
    models::{
        Plugin,
        revision::{self, PluginRevision, PluginVersion},
        snapshot,
    },
    release,
};
use laravel::{http::client::Attachment, queue};
use std::{
    fs,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn package(content: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("sample/src/mod.rs", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(content.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

struct Draft {
    user: User,
    plugin: Plugin,
    version: PluginVersion,
}

impl Draft {
    async fn create(app: &Application) -> laravel::Result<Self> {
        let user = User::factory().create().await?;
        let plugin = Plugin::factory().for_(Plugin::owner, &user).create().await?;
        let path = format!("/developer/plugins/{}", plugin.id);
        app.post(&format!("{path}/versions"))
            .acting_as(&user)
            .form([("version", "1.0"), ("changelog", "首次提交")])
            .await
            .assert_redirect_to(&path);
        let version = PluginVersion::query()
            .filter(PluginVersion::plugin_id.eq(plugin.id))
            .first_or_fail()
            .await?;
        Ok(Draft { user, plugin, version })
    }

    fn workspace(&self) -> String {
        format!("/developer/plugins/{}", self.plugin.id)
    }

    fn revisions(&self) -> String {
        format!("{}/versions/{}/revisions", self.workspace(), self.version.id)
    }

    async fn head(&self) -> laravel::Result<PluginRevision> {
        let id = PluginVersion::find_or_fail(self.version.id)
            .await?
            .head_revision_id
            .unwrap();
        PluginRevision::find_or_fail(id).await
    }

    async fn upload(
        &self,
        app: &Application,
        driver: &str,
        keep: &str,
        data: Vec<u8>,
    ) -> laravel::Result<PluginRevision> {
        let head = self.head().await?;
        app.post(&self.revisions())
            .acting_as(&self.user)
            .attach("package", Attachment::from_data(data, "../../unsafe.zip"))
            .form([
                ("revision_id", head.id.to_string().as_str()),
                ("driver", driver),
                ("keep", keep),
                ("notes", "已核对迁移"),
                ("changelog", "支持数据库"),
            ])
            .await
            .assert_redirect_to(&self.workspace());
        self.head().await
    }
}

#[laravel::test(app=isolated_storage)]
async fn one_package_creates_a_private_revision_and_preserves_the_draft(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let first = draft.head().await?;
    assert_eq!(first.state, "draft");
    assert_eq!(first.metadata.id, draft.plugin.plugin_key);
    assert_eq!(first.changelog, "首次提交");
    assert!(revision::variants(first.id).await?.is_empty());
    let bytes = package("// private module");
    let second = draft.upload(&app, "sqlite", "", bytes.clone()).await?;
    assert_eq!(second.state, "pending");
    assert_eq!(second.author_id, draft.user.id);
    assert_eq!(second.parent_revision_id, Some(first.id));
    assert_eq!(second.revision_no, 2);
    assert_eq!(second.dispatch_generation, 1);
    assert!(second.next_dispatch_at.is_some());
    let files = revision::variants(second.id).await?;
    assert_eq!(files.len(), 1);
    let file = &files[0];
    assert_eq!(file.sha256, release::sha256(&bytes));
    assert_eq!(file.driver, "sqlite");
    assert_eq!(file.size, bytes.len() as i64);
    assert_eq!(file.notes, "已核对迁移");
    assert_eq!(fs::read(revision::quarantine_path(&file.private_key)?)?, bytes);
    assert_eq!(revision::variant_set_sha256(&files), second.variant_set_sha256);
    queue.assert_pushed_where::<ValidateRevision>(|job| {
        job.revision_id == second.id
            && job.dispatch_generation == 1
            && job.variant_set_sha256 == second.variant_set_sha256
    });
    let screen = app.get(&draft.workspace()).acting_as(&draft.user).await;
    screen
        .assert_ok()
        .assert_inertia()
        .equals("versions.0.head_revision_id", second.id)
        .equals("versions.0.revisions.0.variants.0.sha256", &file.sha256)
        .equals("versions.0.revisions.1.changelog", "首次提交")
        .missing("versions.0.revisions.0.variants.0.private_key");
    for secret in [&file.private_key, "unsafe.zip", "quarantine", "private module"] {
        assert!(!screen.text().contains(secret));
    }
    app.get(&format!("/marketplace/packages/sqlite/{}.zip", file.private_key))
        .await
        .assert_not_found();
    app.assert_database_empty("packages").await;
    assert!(snapshot::current().await?.is_none());
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn version_and_upload_validation_preserve_ownership(app: Application) -> laravel::Result<()> {
    let draft = Draft::create(&app).await?;
    let stranger = User::factory().create().await?;
    let other = Plugin::factory().for_(Plugin::owner, &draft.user).create().await?;
    let post = format!("{}/versions", draft.workspace());
    app.post(&post)
        .acting_as(&stranger)
        .form([("version", "")])
        .await
        .assert_not_found();
    app.post(&draft.revisions())
        .acting_as(&stranger)
        .await
        .assert_not_found();
    app.post(&format!(
        "/developer/plugins/{}/versions/{}/revisions",
        other.id, draft.version.id
    ))
    .acting_as(&draft.user)
    .await
    .assert_not_found();
    for version in [" ", "1.0", "1\n2", "1\u{2028}2", "v\0n", &"x".repeat(129)] {
        app.post(&post)
            .acting_as(&draft.user)
            .form([("version", version)])
            .await
            .assert_invalid(&["version"]);
    }
    let id = draft.version.head_revision_id.unwrap().to_string();
    for (driver, bytes, key) in [("sqlite", vec![], "package"), ("unknown", package("bad"), "driver")] {
        app.post(&draft.revisions())
            .acting_as(&draft.user)
            .attach("package", Attachment::from_data(bytes, "bundle.zip"))
            .form([("revision_id", id.as_str()), ("driver", driver)])
            .await
            .assert_invalid(&[key]);
    }
    app.post(&draft.revisions())
        .acting_as(&draft.user)
        .attach("package", Attachment::from_data(package("one"), "one.zip"))
        .attach("hidden", Attachment::from_data(package("two"), "two.zip"))
        .form([("revision_id", id.as_str()), ("driver", "sqlite")])
        .await
        .assert_status(413);
    app.assert_database_count("plugin_versions", 1).await;
    app.assert_database_count("plugin_revisions", 1).await;
    app.assert_database_empty("revision_variants").await;
    Ok(())
}
