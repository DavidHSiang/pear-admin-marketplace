use app::models::{Plugin, User};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const PLUGINS: &str = "/developer/plugins";
const LIBRARY: &str = "/developer/library";

fn profile(key: &str, access: &str, cents: i64) -> Value {
    json!({"plugin_key":key,"category":"example","name":"季节","description":"记录四季","access":access,"price_cents":cents})
}

#[laravel::test]
async fn only_verified_official_accounts_can_create_private_or_paid_plugins(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let id = user.id;
    let unverified = User::factory().unverified().create().await?;
    let form = profile("seasons", "paid", 1990);
    app.command(&format!(
        "marketplace:role {} official --actor maintainer --reason publisher",
        unverified.id
    ))
    .await
    .assert_failed();
    app.get(LIBRARY).await.assert_redirect_to("/login");
    app.post(PLUGINS)
        .acting_as(&unverified)
        .json(profile("secret", "private", 0))
        .await
        .assert_forbidden();
    app.get(LIBRARY)
        .acting_as(&unverified)
        .await
        .assert_redirect_to("/verify-email");
    for role in ["developer", "operator", "reviewer", "official"] {
        app.command(&format!(
            "marketplace:role {id} {role} --actor maintainer --reason publisher"
        ))
        .await
        .assert_successful();
        let actor = User::find_or_fail(id).await?;
        app.get(PLUGINS)
            .acting_as(&actor)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("access_version", 1)
            .equals("can_publish_paid", role == "official")
            .equals("can_publish_private", role == "official")
            .equals("user.show_library", role == "official");
        if role != "official" {
            let mut private = profile("secret", "private", 0);
            private["role"] = json!("official");
            private["can_publish_private"] = json!(true);
            app.post(PLUGINS)
                .acting_as(&actor)
                .json(private)
                .await
                .assert_forbidden();
            app.get(LIBRARY).acting_as(&actor).await.assert_not_found();
        }
        let mut input = form.clone();
        input["role"] = json!("official");
        input["can_publish_paid"] = json!(true);
        let response = app.post(PLUGINS).acting_as(&actor).json(input).await;
        if role == "official" {
            response.assert_redirect();
        } else {
            response.assert_forbidden();
            app.assert_database_empty("plugins").await;
        }
    }
    app.assert_database_has(
        "role_changes",
        json!({"user_id":id,"to_role":"official","actor":"maintainer"}),
    )
    .await;
    let plugin = Plugin::query().first_or_fail().await?;
    let url = format!("{PLUGINS}/{}", plugin.id);
    let actor = User::find_or_fail(id).await?;
    app.get(&url)
        .acting_as(&actor)
        .await
        .assert_inertia()
        .equals("plugin.price_cents", 1990)
        .equals("plugin.access", "paid")
        .equals("plugin.has_release", false);
    app.post(format!("{url}/listing"))
        .acting_as(&actor)
        .json(json!({"listed":true}))
        .await
        .assert_not_found();
    app.get(LIBRARY)
        .acting_as(&actor)
        .await
        .assert_inertia()
        .has_count("plugins", 0);
    app.command(&format!(
        "marketplace:role {id} developer --actor maintainer --reason revoked"
    ))
    .await
    .assert_successful();
    let former = User::find_or_fail(id).await?;
    app.get(&url)
        .acting_as(&former)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("can_publish_paid", false);
    app.patch(&url).acting_as(&former).json(form).await.assert_not_found();
    app.post(format!("{url}/versions"))
        .acting_as(&former)
        .json(json!({"version":"1.0"}))
        .await
        .assert_not_found();
    app.post(format!("{url}/listing"))
        .acting_as(&former)
        .json(json!({"listed":true}))
        .await
        .assert_forbidden();
    Ok(())
}

#[laravel::test]
async fn prices_and_access_are_validated_on_the_server_and_cannot_be_switched(app: Application) -> laravel::Result<()> {
    let id = User::factory().create().await?.id;
    app.command(&format!(
        "marketplace:role {id} official --actor maintainer --reason publisher"
    ))
    .await
    .assert_successful();
    let user = User::find_or_fail(id).await?;
    for (access, price, field) in [
        ("free", 1, "price_cents"),
        ("private", 1, "price_cents"),
        ("paid", 0, "price_cents"),
        ("paid", -1, "price_cents"),
        ("paid", 100_000_000, "price_cents"),
        ("other", 0, "access"),
    ] {
        app.post(PLUGINS)
            .acting_as(&user)
            .json(profile("seasons", access, price))
            .await
            .assert_invalid(&[field]);
    }
    app.assert_database_empty("plugins").await;
    for (key, access, price) in [
        ("tiny", "paid", 1),
        ("maximal", "paid", 99_999_999),
        ("secret", "private", 0),
        ("public", "free", 0),
    ] {
        app.post(PLUGINS)
            .acting_as(&user)
            .json(profile(key, access, price))
            .await
            .assert_redirect();
        let plugin = Plugin::query()
            .filter(Plugin::plugin_key.eq(key))
            .first_or_fail()
            .await?;
        let path = format!("{PLUGINS}/{}", plugin.id);
        let changed = if access == "free" { "private" } else { "free" };
        app.patch(&path)
            .acting_as(&user)
            .json(profile(key, changed, 0))
            .await
            .assert_invalid(&["access"]);
        app.patch(&path)
            .acting_as(&user)
            .json(profile(key, access, price + 1))
            .await
            .assert_invalid(&["access"]);
        app.patch(&path)
            .acting_as(&user)
            .json(json!({"name":"新版","category":"example","description":"保留属性"}))
            .await
            .assert_redirect_to(&path);
        app.assert_database_has(
            "plugins",
            json!({"id":plugin.id,"access":access,"price_cents":price,"name":"新版"}),
        )
        .await;
    }
    Ok(())
}
