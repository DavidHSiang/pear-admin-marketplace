use super::*;

const PLUGINS: &str = "/developer/plugins";

async fn with_role(role: &str) -> laravel::Result<User> {
    let id = User::factory().create().await?.id;
    db::query!("UPDATE users SET role={role} WHERE id={id}")
        .update()
        .await?;
    User::find_or_fail(id).await
}

fn profile() -> Value {
    json!({"plugin_key":"photo","name":"图库管理","category":"business",
        "description":"图片素材库与公开图库","default_enabled":true,"access":"free","kind":"plugin"})
}

fn bundle(driver: &str) -> Vec<u8> {
    if let Some(dist) = std::env::var_os("PEAR_GALLERY_DIST") {
        return std::fs::read(std::path::PathBuf::from(dist).join(driver).join("photo-3.0.0.zip")).unwrap();
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("photo/plugin.toml", SimpleFileOptions::default())
        .unwrap();
    writeln!(
        zip,
        "[plugin]\nid='photo'\nname='图库管理'\nversion='3.0.0'\nstandalone=true\ndefault_enabled=true"
    )
    .unwrap();
    zip.start_file("photo/src/mod.rs", SimpleFileOptions::default())
        .unwrap();
    writeln!(zip, "// {driver}").unwrap();
    zip.finish().unwrap().into_inner()
}

async fn register(app: &Application) -> laravel::Result<Author> {
    let user = with_role("official").await?;
    app.post(PLUGINS)
        .acting_as(&user)
        .json(profile())
        .await
        .assert_redirect();
    let plugin = Plugin::query()
        .filter(Plugin::plugin_key.eq("photo"))
        .first_or_fail()
        .await?;
    assert_eq!(plugin.owner_id, user.id);
    Ok(Author {
        user,
        plugin,
        target: None,
    })
}

#[laravel::test(app=isolated_storage)]
async fn gallery_identity_is_reserved_for_an_official_free_plugin(app: Application) -> laravel::Result<()> {
    let developer = User::factory().create().await?;
    app.post(PLUGINS)
        .acting_as(&developer)
        .json(profile())
        .await
        .assert_invalid(&["plugin_key"]);
    let other = with_role("official").await?;
    for (field, value) in [
        ("plugin_key", "Photo"),
        ("plugin_key", "log"),
        ("plugin_key", "marketplace"),
        ("kind", "theme"),
        ("access", "private"),
        ("access", "paid"),
    ] {
        let mut bad = profile();
        bad[field] = json!(value);
        app.post(PLUGINS)
            .acting_as(&other)
            .json(bad)
            .await
            .assert_invalid(&["plugin_key"]);
    }
    let author = register(&app).await?;
    app.post(PLUGINS)
        .acting_as(&other)
        .json(profile())
        .await
        .assert_invalid(&["plugin_key"]);
    app.get(author.workspace()).acting_as(&other).await.assert_not_found();
    app.post(format!("{}/versions", author.workspace()))
        .acting_as(&author.user)
        .form([("version", "2.0.0")])
        .await
        .assert_invalid(&["version"]);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn gallery_review_requires_continuous_official_ownership(app: Application) -> laravel::Result<()> {
    let original = baseline().await?;
    let author = register(&app).await?;
    let ready = author.ready_with(&app, "3.0.0", &["sqlite"], bundle).await?;
    app.post(author.submission_path(&ready))
        .acting_as(&author.user)
        .await
        .assert_redirect_to(author.workspace());
    let reviewer = reviewer().await?;
    let id = ready.id;
    let form = confirmation(&app, &reviewer, id).await;
    let owner = author.user.id;
    db::query!("UPDATE users SET role='developer' WHERE id={owner}")
        .update()
        .await?;
    let former = User::find_or_fail(owner).await?;
    app.get("/developer")
        .acting_as(&former)
        .await
        .assert_inertia()
        .has_count("plugins", 0);
    app.get(author.workspace()).acting_as(&former).await.assert_not_found();
    app.post(format!("{}/versions", author.workspace()))
        .acting_as(&former)
        .form([("version", "3.0.1")])
        .await
        .assert_not_found();
    app.get("/reviews")
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("queue", json!([]));
    app.post(format!("/reviews/{id}/publications"))
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_not_found();
    app.post(format!("/reviews/{id}/returns"))
        .acting_as(&reviewer)
        .json(json!({"reason":"退回"}))
        .await
        .assert_not_found();
    assert_eq!(snapshot::current().await?.unwrap().id, original);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn gallery_replaces_the_listing_without_reusing_or_losing_old_downloads(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let author = register(&app).await?;
    let reviewer = reviewer().await?;
    let old = "/marketplace/packages/mysql/photo-2.0.0-mysql.zip";
    let old_hash = release::sha256(app.get(old).await.bytes());
    let ready = author
        .ready_with(&app, "3.0.0", &["sqlite", "postgres"], bundle)
        .await?;
    app.post(author.submission_path(&ready))
        .acting_as(&author.user)
        .await
        .assert_redirect_to(author.workspace());
    let id = ready.id;
    app.get(format!("/reviews/{id}"))
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.current.version", "2.0.0")
        .equals("detail.preview.count", 10);
    let form = confirmation(&app, &reviewer, id).await;
    app.post(format!("/reviews/{id}/publications"))
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_redirect_to("/reviews");
    let catalog = release::validate_catalog(app.get("/marketplace/catalog.json").await.bytes()).unwrap();
    let gallery = catalog.plugins.iter().find(|plugin| plugin.id == "photo").unwrap();
    assert_eq!(gallery.version, "3.0.0");
    assert_eq!(gallery.downloads.len(), 2);
    assert_ne!(gallery.downloads["postgres"].sha256, gallery.downloads["sqlite"].sha256);
    assert!(release::validate_selection(&catalog.plugins, "mysql", &["photo"]).is_err());
    let operator = with_role("operator").await?;
    for driver in ["postgres", "sqlite"] {
        let download = &gallery.downloads[driver];
        let url = format!("/marketplace/{}", download.file);
        assert_eq!(download.sha256, release::sha256(&bundle(driver)));
        assert_eq!(app.get(&url).await.bytes(), bundle(driver).as_slice());
        let decision = app
            .get(format!("/operations?mode=delist&path={}", download.file))
            .acting_as(&operator)
            .await;
        let mut preview = decision.assert_inertia().page().props["preview"].clone();
        preview["reason"] = json!("下架图库");
        app.post("/operations/withdrawals")
            .acting_as(&operator)
            .json(preview)
            .await
            .assert_redirect_to("/operations");
        app.get(&url).await.assert_status(410);
        let current = release::validate_catalog(app.get("/marketplace/catalog.json").await.bytes()).unwrap();
        assert!(release::validate_selection(&current.plugins, driver, &["photo"]).is_err());
    }
    let current = release::validate_catalog(app.get("/marketplace/catalog.json").await.bytes()).unwrap();
    assert!(!current.plugins.iter().any(|p| p.id == "photo"));
    let historical = app.get(old).await;
    historical.assert_ok();
    assert_eq!(release::sha256(historical.bytes()), old_hash);
    Ok(())
}
