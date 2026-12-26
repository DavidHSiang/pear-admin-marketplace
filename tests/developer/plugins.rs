use app::{
    models::{Plugin, User, snapshot},
    release,
};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const PLUGINS: &str = "/developer/plugins";

fn form(id: &str) -> Value {
    json!({"plugin_key":id, "name":"果园", "description":"记录收获", "category":"business",
        "required":["log","dict"],"optional":["photo","mail"],"default_enabled":true})
}

fn isolated_storage() -> Application {
    let root = tempfile::tempdir().unwrap();
    let app = app::testing::configure()
        .with_env("MARKET_STORAGE", root.path().to_str().unwrap())
        .create();
    app.swap(root);
    app
}

#[laravel::test(app = isolated_storage)]
async fn authors_can_only_read_and_update_their_own_plugin_profiles(app: Application) -> laravel::Result<()> {
    let alice = User::factory().create().await?;
    app.get(format!("{PLUGINS}/{}", u64::MAX))
        .acting_as(&alice)
        .await
        .assert_not_found();
    let bob = User::factory().create().await?;
    let unverified = User::factory().unverified().create().await?;
    app.get(PLUGINS).await.assert_redirect_to("/login");
    app.post(PLUGINS)
        .acting_as(&unverified)
        .json(form("orchard"))
        .await
        .assert_forbidden();
    app.assert_database_empty("plugins").await;
    for path in ["/developer", PLUGINS] {
        app.get(path)
            .acting_as(&alice)
            .await
            .assert_ok()
            .assert_header("x-frame-options", "DENY")
            .assert_header_contains("cache-control", "no-store")
            .assert_inertia()
            .component("Developer/Workspace")
            .equals("user.role", "developer")
            .equals("user.id", alice.id)
            .missing("user.password")
            .missing("user.remember_token")
            .has_count("plugins", 0)
            .equals("plugin", Value::Null);
    }

    let archive = release::verify(std::env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap();
    let active = snapshot::activate(&archive).await?;
    let mut create = form("Apple-Tree");
    create["owner_id"] = json!(bob.id);
    create["module_name"] = json!("misleading");
    let response = app.post(PLUGINS).acting_as(&alice).json(create).await;
    response.assert_redirect();
    let plugin = Plugin::query()
        .filter(Plugin::owner_id.eq(alice.id))
        .first_or_fail()
        .await?;
    assert_eq!(plugin.module_name, "apple_tree");
    let path = format!("{PLUGINS}/{}", plugin.id);
    response.assert_redirect_to(&path);
    let detail = app.get(&path).acting_as(&alice).await;
    detail
        .assert_ok()
        .assert_header("x-frame-options", "DENY")
        .assert_inertia()
        .equals("plugin.plugin_key", "Apple-Tree")
        .equals("plugins.0.name", "果园")
        .equals("plugin.required", ["log", "dict"])
        .equals("plugin.optional", ["photo", "mail"])
        .equals("plugin.default_enabled", true)
        .missing("plugin.owner_id")
        .missing("plugin.module_name")
        .missing("plugin.owner")
        .missing("plugins.0.description");
    assert!(detail.assert_inertia().page().encrypt_history);

    app.get(PLUGINS)
        .acting_as(&bob)
        .await
        .assert_inertia()
        .has_count("plugins", 0);
    app.get(&path).acting_as(&bob).await.assert_not_found();
    app.patch(&path)
        .acting_as(&bob)
        .json(json!({"name":null}))
        .await
        .assert_not_found();
    app.patch(&path)
        .acting_as(&bob)
        .json(form("evil"))
        .await
        .assert_not_found();
    app.get(&path)
        .acting_as(&unverified)
        .await
        .assert_redirect_to("/verify-email");
    let changed =
        json!({"plugin_key":"renamed","owner_id":bob.id,"name":"果园二期","category":"example","description":"新版"});
    app.patch(&path)
        .acting_as(&alice)
        .json(changed)
        .await
        .assert_redirect_to(&path);
    let changed = Plugin::find_or_fail(plugin.id).await?;
    assert_eq!(changed.plugin_key, "Apple-Tree");
    assert_eq!(changed.owner_id, alice.id);
    assert_eq!(changed.name, "果园二期");
    assert!(changed.required.is_empty() && changed.optional.is_empty());
    assert!(!changed.default_enabled);
    let snapshot = snapshot::current().await?.unwrap();
    assert_eq!(snapshot.id, active);
    assert_eq!(snapshot.catalog.as_bytes(), archive.catalog_bytes());
    Ok(())
}

#[laravel::test]
async fn plugin_conflicts_and_bad_dependencies_return_field_errors(app: Application) -> laravel::Result<()> {
    let alice = User::factory().create().await?;
    let bob = User::factory().create().await?;
    app.post(PLUGINS)
        .acting_as(&alice)
        .json(form("A-B"))
        .await
        .assert_redirect();
    for key in release::BUILTINS
        .into_iter()
        .chain(["MARKETPLACE", "GiftManager", "a_B", "A-B", "a-b", "3x", "../x"])
    {
        app.post(PLUGINS)
            .acting_as(&bob)
            .json(form(key))
            .await
            .assert_invalid(&["plugin_key"]);
    }
    for (field, value) in [
        ("name", json!("new\nline")),
        ("category", json!("oops")),
        ("description", json!("")),
        ("description", json!("bad\0text")),
        ("required", json!(["orchard"])),
        ("optional", json!(["log"])),
        ("required", json!(["dict", "dict"])),
        ("optional", json!(["bad/id"])),
    ] {
        let mut input = form("orchard");
        input[field] = value;
        app.post(PLUGINS)
            .acting_as(&bob)
            .json(input)
            .await
            .assert_invalid(&[field]);
    }
    app.assert_database_count("plugins", 1).await;
    Ok(())
}
