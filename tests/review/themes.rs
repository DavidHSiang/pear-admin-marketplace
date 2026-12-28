use super::*;

const INDEX: &str = "/marketplace/themes.json";
const SCOPED_INDEX: &str = "/marketplace/themes-v2.json";

fn bundle(key: &str, version: &str, extra: Option<&str>) -> Vec<u8> {
    scoped_bundle(key, version, "admin", extra)
}

pub(super) fn scoped_bundle(key: &str, version: &str, target: &str, extra: Option<&str>) -> Vec<u8> {
    let settings = match target {
        "frontend" => br#"{"frontend":{"layout":{"homepage":"split"}}}"#.as_slice(),
        "both" => br#"{"layout":{"radius":8},"frontend":{"layout":{"listing":"grid"}}}"#.as_slice(),
        _ => br#"{"layout":{"radius":8}}"#.as_slice(),
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(4, 3, image::Rgb([46, 110, 97]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let manifest = format!(
        "[plugin]\nkind='theme'\nid='{key}'\nname='山岚'\nversion='{version}'\nauthor='梨园'\ndescription='山林的清晨'\n[theme]\napi=1\ntarget='{target}'\nentry='theme.json'\npreview='preview.png'\n"
    );
    for (name, data) in [
        ("plugin.toml", manifest.as_bytes()),
        ("theme.json", settings),
        ("preview.png", png.get_ref().as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    if let Some(name) = extra {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(b"forbidden").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn profile(access: &str) -> Value {
    json!({"plugin_key":format!("mist-{access}"),"kind":"theme","name":"山岚","category":"extension","description":"山林的清晨","access":access,
        "price_cents":if access=="paid"{1990}else{0}})
}

async fn author(app: &Application, access: &str) -> laravel::Result<Author> {
    let mut user = User::factory().create().await?;
    if access != "free" {
        app.post("/developer/plugins")
            .acting_as(&user)
            .json(profile(access))
            .await
            .assert_forbidden();
        let id = user.id;
        db::query!("UPDATE users SET role='official' WHERE id={id}")
            .update()
            .await?;
        user = User::find_or_fail(id).await?;
    }
    app.post("/developer/plugins")
        .acting_as(&user)
        .json(profile(access))
        .await
        .assert_redirect();
    let plugin = Plugin::query()
        .filter(Plugin::owner_id.eq(user.id))
        .first_or_fail()
        .await?;
    app.get(format!("/developer/plugins/{}", plugin.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("theme_api", 1)
        .equals("theme_targets", json!(["admin", "frontend", "both"]))
        .equals("plugin.kind", "theme")
        .equals("plugins.0.kind", "theme");
    Ok(Author {
        user,
        plugin,
        target: Some("admin"),
    })
}

async fn publish(app: &Application, reviewer: &User, id: u64) {
    let form = confirmation(app, reviewer, id).await;
    app.post(format!("/reviews/{id}/publications"))
        .acting_as(reviewer)
        .json(form)
        .await
        .assert_redirect_to("/reviews");
}

async fn catalog(app: &Application) -> Value {
    directory(app, INDEX).await
}

async fn directory(app: &Application, path: &str) -> Value {
    let response = app.get(path).await;
    response.assert_ok().assert_header("cache-control", "no-store");
    serde_json::from_slice(response.bytes()).unwrap()
}

#[laravel::test(app=storefront)]
async fn free_theme_requires_review_tracks_downloads_and_retires_deleted_files(
    app: Application,
) -> laravel::Result<()> {
    let baseline = baseline().await?;
    let author = author(&app, "free").await?;
    let reviewer = reviewer().await?;
    let visitor = User::factory().create().await?;
    let first = author.ready(&app, "1.0.0", &["universal"]).await?;
    assert_eq!(first.state, "ready", "{:?}", first.validation_report);
    assert!(first.metadata.is_theme());
    let id = first.id;
    let draft = format!("/developer/theme-previews/{id}");
    app.get(&draft).acting_as(&reviewer).await.assert_not_found();
    app.get(&draft)
        .acting_as(&author.user)
        .await
        .assert_ok()
        .assert_header("content-type", "image/png");
    app.post(author.submission_path(&first))
        .acting_as(&author.user)
        .await
        .assert_redirect_to(author.workspace());
    app.get(&draft).acting_as(&reviewer).await.assert_ok();
    app.get(&draft).acting_as(&visitor).await.assert_not_found();
    assert_eq!(catalog(&app).await, json!({"format":1,"themes":[]}));
    let source = author.source("1.0.0");
    let sha = release::sha256(&source);
    let stem = format!("themes/mist-free-{sha}");
    let zip = format!("/marketplace/{stem}.zip");
    let png = format!("/marketplace/{stem}.png");
    for url in [&zip, &png] {
        app.get(url).await.assert_not_found();
    }
    publish(&app, &reviewer, id).await;
    assert_eq!(
        catalog(&app).await,
        json!({"format":1,"themes":[{
            "id":"mist-free","name":"山岚","author":"梨园","description":"山林的清晨","version":"1.0.0","api":1,
            "file":format!("{stem}.zip"),"preview":format!("{stem}.png"),"sha256":sha,"size":source.len()
        }]})
    );
    assert_eq!(snapshot::current().await?.unwrap().id, baseline);
    assert_eq!(
        release::sha256(app.get("/marketplace/catalog.json").await.bytes()),
        release::CATALOG_SHA256
    );
    for url in ["/marketplace/themes", "/store/themes"] {
        app.get(url)
            .await
            .assert_inertia()
            .component("Marketplace/Themes")
            .equals("themes.0.id", "mist-free")
            .equals("themes.0.target", "admin");
    }
    let displayed = app.get(&png).await;
    displayed
        .assert_ok()
        .assert_header("content-type", "image/png")
        .assert_header("x-content-type-options", "nosniff");
    assert_eq!(
        displayed.bytes(),
        app::theme_package::parse(&source).unwrap().preview.as_slice()
    );
    app.request(Method::HEAD, &zip).await.assert_ok();
    let downloaded = app.get(&zip).await;
    downloaded.assert_ok().assert_header("content-type", "application/zip");
    assert_eq!(downloaded.bytes(), source.as_slice());
    app.assert_database_has("download_counts", json!({"driver":"universal","requests":1}))
        .await;
    let listing = format!("{}/listing", author.workspace());
    app.post(&listing)
        .acting_as(&visitor)
        .json(json!({"listed":false}))
        .await
        .assert_forbidden();
    app.post(&listing)
        .acting_as(&author.user)
        .json(json!({"listed":false}))
        .await
        .assert_redirect();
    assert_eq!(catalog(&app).await["themes"], json!([]));
    app.get(&zip).await.assert_status(410);
    app.get(&png).await.assert_not_found();
    app.post(&listing)
        .acting_as(&author.user)
        .json(json!({"listed":true}))
        .await
        .assert_redirect();
    app.get(&zip).await.assert_ok();
    let second = author.submit(&app, "1.0.1", &["universal"]).await?;
    publish(&app, &reviewer, second.id).await;
    assert_eq!(catalog(&app).await["themes"][0]["version"], "1.0.1");
    app.get(&zip).await.assert_status(410);
    app.get(&png).await.assert_not_found();
    app.command("marketplace:recovery --check").await.assert_successful();
    let path = catalog(&app).await["themes"][0]["file"].as_str().unwrap().to_string();
    let actor_id = visitor.id;
    db::query!("UPDATE users SET role='operator' WHERE id={actor_id}")
        .update()
        .await?;
    let actor = User::find_or_fail(actor_id).await?;
    let response = app
        .get(format!("/operations?mode=withdraw&path={path}"))
        .acting_as(&actor)
        .await;
    let mut decision = response.assert_inertia().page().props["preview"].clone();
    assert_eq!(decision["path"], path);
    assert!(decision["affected"].to_string().contains("主题"));
    decision["reason"] = json!("停发");
    app.post("/operations/withdrawals")
        .acting_as(&actor)
        .json(decision)
        .await
        .assert_redirect();
    app.get(format!("/marketplace/{path}")).await.assert_status(410);
    app.post(&listing)
        .acting_as(&author.user)
        .json(json!({"listed":true}))
        .await
        .assert_invalid(&["listed"]);
    assert_eq!(catalog(&app).await["themes"], json!([]));
    assert_eq!(
        release::sha256(app.get("/marketplace/catalog.json").await.bytes()),
        release::CATALOG_SHA256
    );
    Ok(())
}

#[laravel::test(app=storefront)]
async fn private_and_paid_theme_packages_never_leak_to_visitors(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let reviewer = reviewer().await?;
    let other = User::factory().create().await?;
    for access in ["private", "paid"] {
        let mut author = author(&app, access).await?;
        let target = if access == "paid" { "both" } else { "frontend" };
        author.target = Some(target);
        let submitted = author.submit(&app, "1.0.0", &["universal"]).await?;
        let id = submitted.id;
        let source = author.source("1.0.0");
        let stem = format!("/marketplace/themes/mist-{access}-{}", release::sha256(&source));
        if access == "private" {
            assert_eq!(submitted.state, "published");
            app.get(format!("/reviews/{id}"))
                .acting_as(&reviewer)
                .await
                .assert_not_found();
            app.get(format!("{stem}.png")).await.assert_not_found();
            app.get("/store/themes")
                .await
                .assert_inertia()
                .equals("themes", json!([]));
        } else {
            publish(&app, &reviewer, id).await;
            app.get(format!("{stem}.png")).await.assert_ok();
            app.get("/store/themes")
                .await
                .assert_inertia()
                .equals("themes.0.id", "mist-paid")
                .equals("themes.0.target", target)
                .equals("themes.0.price_cents", 1990)
                .missing("themes.0.file")
                .missing("themes.0.sha256");
            app.get("/store").await.assert_inertia().equals("offers", json!([]));
            app.get("/store/plugins/mist-paid").await.assert_not_found();
        }
        assert_eq!(catalog(&app).await["themes"], json!([]));
        assert_eq!(directory(&app, SCOPED_INDEX).await["themes"], json!([]));
        app.get(format!("{stem}.zip")).await.assert_not_found();
        app.get("/developer/library")
            .acting_as(&author.user)
            .await
            .assert_inertia()
            .equals("theme_targets", json!(["admin", "frontend", "both"]))
            .equals("plugins.0.target", target)
            .equals("plugins.0.kind", "theme");
        let library = format!("/developer/library/{id}/universal");
        let preview = format!("/developer/theme-previews/{id}");
        for user in [&reviewer, &other] {
            app.get(&library).acting_as(user).await.assert_not_found();
            app.get(&preview).acting_as(user).await.assert_not_found();
        }
        assert_eq!(
            app.get(&library).acting_as(&author.user).await.bytes(),
            source.as_slice()
        );
        app.get(format!("/developer/library/{id}/sqlite"))
            .acting_as(&author.user)
            .await
            .assert_not_found();
        let owner = author.user.id;
        db::query!("UPDATE users SET role='developer' WHERE id={owner}")
            .update()
            .await?;
        let owner = User::find_or_fail(owner).await?;
        if access == "private" {
            app.get(&library).acting_as(&owner).await.assert_not_found();
            app.get(&preview).acting_as(&owner).await.assert_not_found();
        } else {
            app.get(format!("{stem}.png")).await.assert_not_found();
        }
    }
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn themes_do_not_accept_code_or_functional_variants(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let ordinary = Author::new().await?;
    let mut input = profile("free");
    input["default_enabled"] = json!(true);
    app.post("/developer/plugins")
        .acting_as(&ordinary.user)
        .json(input)
        .await
        .assert_invalid(&["kind"]);
    let author = author(&app, "free").await?;
    let mut input = profile("free");
    input["kind"] = json!("plugin");
    app.patch(author.workspace())
        .acting_as(&author.user)
        .json(input)
        .await
        .assert_invalid(&["kind"]);
    for (owner, driver) in [(&ordinary, "universal"), (&author, "sqlite")] {
        let versions = format!("{}/versions", owner.workspace());
        app.post(&versions)
            .acting_as(&owner.user)
            .form([("version", "1.0.0")])
            .await
            .assert_redirect();
        let v = PluginVersion::query()
            .filter(PluginVersion::plugin_id.eq(owner.plugin.id))
            .first_or_fail()
            .await?;
        app.post(format!("{versions}/{}/revisions", v.id))
            .acting_as(&owner.user)
            .attach("package", Attachment::from_data(owner.source("1.0.0"), "plugin.zip"))
            .form([
                ("revision_id", v.head_revision_id.unwrap().to_string().as_str()),
                ("driver", driver),
            ])
            .await
            .assert_invalid(&["driver"]);
    }
    for extra in ["src/mod.rs", "assets/script.js", "../escape", "preview.svg"] {
        assert!(app::theme_package::parse(&bundle("mist-free", "1.0.0", Some(extra))).is_err());
    }
    let _queue = queue::fake();
    let v = PluginVersion::query()
        .filter(PluginVersion::plugin_id.eq(author.plugin.id))
        .first_or_fail()
        .await?;
    app.post(format!("{}/versions/{}/revisions", author.workspace(), v.id))
        .acting_as(&author.user)
        .attach(
            "package",
            Attachment::from_data(bundle("mist-free", "1.0.0", Some("src/mod.rs")), "plugin.zip"),
        )
        .form([
            ("revision_id", v.head_revision_id.unwrap().to_string().as_str()),
            ("driver", "universal"),
        ])
        .await
        .assert_redirect_to(author.workspace());
    let id = PluginVersion::find_or_fail(v.id).await?.head_revision_id.unwrap();
    let rev = PluginRevision::find_or_fail(id).await?;
    app.job(ValidateRevision {
        revision_id: id,
        variant_set_sha256: rev.variant_set_sha256,
        dispatch_generation: rev.dispatch_generation,
    })
    .await
    .assert_succeeded();
    assert_eq!(PluginRevision::find_or_fail(id).await?.state, "invalid");
    app.get(format!("/developer/theme-previews/{id}"))
        .acting_as(&author.user)
        .await
        .assert_not_found();
    Ok(())
}

#[laravel::test(app=storefront)]
async fn target_is_verified_for_each_new_version_and_filtered_for_old_clients(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let mut author = author(&app, "free").await?;
    let reviewer = reviewer().await?;
    for (version, target) in [("1.0.0", "admin"), ("1.1.0", "frontend"), ("1.2.0", "both")] {
        author.target = Some(target);
        let revision = author.submit(&app, version, &["universal"]).await?;
        let id = revision.id;
        assert_eq!(revision.target.as_deref(), Some(target));
        app.get(format!("/reviews/{id}"))
            .acting_as(&reviewer)
            .await
            .assert_inertia()
            .equals("queue.0.target", target)
            .equals("detail.revision.target", target);
        publish(&app, &reviewer, id).await;
        let directory = directory(&app, SCOPED_INDEX).await;
        assert_eq!(directory["format"], 2);
        assert_eq!(directory["themes"].as_array().unwrap().len(), 1);
        let entry = &directory["themes"][0];
        assert_eq!(entry["api"], 1);
        assert_eq!(entry["target"], target);
        let path = format!("/marketplace/{}", entry["file"].as_str().unwrap());
        assert_eq!(app.get(path).await.bytes(), author.source(version).as_slice());
        let legacy = catalog(&app).await;
        if target == "admin" {
            let mut expected = entry.clone();
            expected.as_object_mut().unwrap().remove("target");
            assert_eq!(legacy, json!({"format":1,"themes":[expected]}));
            // The original admin-only audit did not record a target.
            db::query!(
                "UPDATE audit_events SET details=details-'target' WHERE action='theme_published' AND revision_id={id}"
            )
            .update()
            .await?;
        } else {
            assert_eq!(legacy, json!({"format":1,"themes":[]}));
        }
    }
    assert_eq!(
        release::sha256(app.get("/marketplace/catalog.json").await.bytes()),
        release::CATALOG_SHA256
    );
    app.command("marketplace:recovery --check").await.assert_successful();
    db::query!("UPDATE plugin_revisions SET target='frontend' WHERE target='both'")
        .update()
        .await?;
    app.command("marketplace:recovery --check").await.assert_exit_code(1);
    Ok(())
}

#[laravel::test(app=storefront)]
async fn mismatched_target_prevents_approval(app: Application) -> laravel::Result<()> {
    baseline().await?;
    let mut author = author(&app, "free").await?;
    author.target = Some("frontend");
    let reviewer = reviewer().await?;
    let id = author.submit(&app, "1.0.0", &["universal"]).await?.id;
    let form = confirmation(&app, &reviewer, id).await;
    db::query!("UPDATE plugin_revisions SET target='admin' WHERE id={id}")
        .update()
        .await?;
    app.post(format!("/reviews/{id}/publications"))
        .acting_as(&reviewer)
        .json(form)
        .await
        .assert_invalid(&["preview"]);
    app.get(format!("/reviews/{id}"))
        .acting_as(&reviewer)
        .await
        .assert_inertia()
        .equals("detail.preview.catalog_sha256", json!(null));
    assert_eq!(directory(&app, SCOPED_INDEX).await["themes"], json!([]));
    assert_eq!(catalog(&app).await["themes"], json!([]));
    Ok(())
}

#[test]
fn scopes_reject_cross_surface_and_unknown_settings() {
    for (target, data) in [
        ("admin", json!({"frontend":{"layout":{"width":1200}}})),
        ("frontend", json!({"layout":{"radius":8}})),
        ("frontend", json!({"frontend":{"login":{"layout":"center"}}})),
        ("both", json!({"frontend":{"layout":{"homepage":"hero"}}})),
        ("both", json!({"layout":{"radius":8}})),
        ("mobile", json!({"layout":{"radius":8}})),
    ] {
        assert!(app::theme_package::validate_for(target, &data).is_err());
    }
}

#[path = "../../database/migrations/2026_12_31_000001_add_theme_targets.rs"]
mod scope_migration;

#[laravel::test(app=storefront)]
async fn migration_backfills_only_previously_validated_theme_revisions(_app: Application) -> laravel::Result<()> {
    db::transaction(async |tx| {
        db::query!(
            tx,
            "CREATE TEMP TABLE plugin_revisions(id INT, metadata JSONB) ON COMMIT DROP"
        )
        .statement()
        .await?;
        db::query!(tx, "CREATE TEMP TABLE theme_previews(revision_id INT) ON COMMIT DROP")
            .statement()
            .await?;
        db::query!(
            tx,
            "INSERT INTO plugin_revisions VALUES (1,jsonb_build_object('kind','theme')),
            (2,jsonb_build_object('kind','theme')),(3,jsonb_build_object('kind','plugin'))"
        )
        .statement()
        .await?;
        db::query!(tx, "INSERT INTO theme_previews VALUES (1)")
            .statement()
            .await?;
        scope_migration::migrate(tx).await?;
        let targets = db::query!(tx, "SELECT target FROM plugin_revisions ORDER BY id")
            .select_as::<(Option<String>,)>()
            .await?;
        assert_eq!(targets, vec![(Some("admin".to_owned()),), (None,), (None,)]);
        Ok(())
    })
    .await
}
