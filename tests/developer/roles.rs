use app::{models::User, release};
use laravel::{db, mail, testing::prelude::*};
use serde_json::json;

#[laravel::test]
async fn only_the_role_command_changes_verified_accounts_and_audits_each_change(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let id = user.id;
    for (before, after) in [
        ("developer", "reviewer"),
        ("reviewer", "operator"),
        ("operator", "developer"),
    ] {
        app.command(&format!(
            "marketplace:role {id} {after} --actor deploy --reason ticket-123"
        ))
        .await
        .assert_successful();
        app.assert_database_has("users", json!({"id":id,"role":after})).await;
        app.assert_database_has(
            "role_changes",
            json!({"user_id":id,"actor":"deploy","reason":"ticket-123","from_role":before,"to_role":after}),
        )
        .await;
    }
    let unverified = User::factory().unverified().create().await?;
    for (target, role) in [(unverified.id, "operator"), (id, "admin"), (0, "reviewer")] {
        app.command(&format!(
            "marketplace:role {target} {role} --actor deploy --reason ticket-123"
        ))
        .await
        .assert_failed();
    }
    app.command(&format!("marketplace:role {id} operator --actor deploy"))
        .await
        .assert_failed();
    app.assert_database_count("role_changes", 3).await;
    Ok(())
}

#[laravel::test]
async fn registration_cannot_set_privileged_fields(app: Application) -> laravel::Result<()> {
    let _mail = mail::fake();
    let mut fields = super::registration().to_vec();
    fields.extend([
        ("role", "operator"),
        ("email_verified_at", "2026-01-01"),
        ("owner_id", "1"),
    ]);
    app.post("/register").form(fields).await.assert_authenticated();
    let user = User::query()
        .filter(User::email.eq("alice@example.test"))
        .first_or_fail()
        .await?;
    assert!(user.email_verified_at.is_none());
    app.assert_database_has("users", json!({"id":user.id,"role":"developer"}))
        .await;
    app.assert_database_empty("role_changes").await;
    app.post("/developer/role")
        .acting_as(&user)
        .form([("role", "reviewer")])
        .await
        .assert_not_found();
    Ok(())
}

#[laravel::test]
async fn official_ids_and_module_aliases_are_reserved_without_activation(app: Application) -> laravel::Result<()> {
    let archive = release::verify(std::env::var_os("PEAR_MARKET_ARCHIVE").expect("请提供正式归档")).unwrap();
    let user = User::factory().create().await?;
    let owner = user.id;
    let catalog = archive.catalog();
    let keys = catalog
        .plugins
        .iter()
        .map(|p| p.id.as_str())
        .chain(release::BUILTINS)
        .chain([catalog.connector.as_ref().unwrap().id.as_str()]);
    for key in keys {
        let module = release::module_name(key);
        for id in [key.to_owned(), key.to_ascii_uppercase()] {
            let result = db::transaction(async |tx| {
                db::query!(tx,"INSERT INTO plugins(owner_id,plugin_key,module_name,name,category,description,required,optional,default_enabled,created_at,updated_at)
                     VALUES ({owner},{id},{module},'Demo','example','test','[]','[]',false,now(),now())")
                    .insert().await?;
                Ok(())
            }).await;
            let error = result.expect_err("不能占用官方模块");
            assert!(db::is_check_violation(&error), "{key}: {error}");
        }
    }
    app.assert_database_empty("plugins").await;
    Ok(())
}
