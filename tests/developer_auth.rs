#[path = "developer/plugins.rs"]
mod plugins;
#[path = "developer/roles.rs"]
mod roles;

use app::models::User;
use laravel::{auth::VerificationEmail, mail, testing::prelude::*};
use serde_json::json;

fn registration() -> [(&'static str, &'static str); 4] {
    [
        ("name", "Alice"),
        ("email", "Alice@EXAMPLE.test"),
        ("password", "test-fixture-password"),
        ("password_confirmation", "test-fixture-password"),
    ]
}

#[laravel::test]
async fn an_author_verifies_signs_out_and_logs_back_in(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    app.get("/developer").await.assert_redirect_to("/login");
    for (url, mode) in [("/login", "login"), ("/register", "register")] {
        app.get(url)
            .await
            .assert_ok()
            .assert_header("x-frame-options", "DENY")
            .assert_header_contains("cache-control", "no-store")
            .assert_inertia()
            .component("Developer/Account")
            .equals("mode", mode)
            .equals("email", serde_json::Value::Null);
    }
    let registered = app.post("/register").form(registration()).await;
    registered.assert_authenticated().assert_redirect_to("/verify-email");
    let user = User::query()
        .filter(User::email.eq("alice@example.test"))
        .first_or_fail()
        .await?;
    assert!(user.email_verified_at.is_none());
    app.get("/developer")
        .with_cookies_from(&registered)
        .await
        .assert_redirect_to("/verify-email");
    let notice = app.get("/verify-email").with_cookies_from(&registered).await;
    notice
        .assert_ok()
        .assert_header("x-frame-options", "DENY")
        .assert_inertia()
        .component("Developer/Account")
        .equals("mode", "verify")
        .equals("email", &user.email);

    let messages = mail.queued::<VerificationEmail>();
    assert_eq!(messages.len(), 1);
    let link = &messages[0].mailable().url;
    let verified = app.get(link).with_cookies_from(&registered).await;
    verified.assert_redirect_to("/developer");
    let timestamp = User::find_or_fail(user.id).await?.email_verified_at.unwrap();
    app.get(link)
        .with_cookies_from(&registered)
        .await
        .assert_redirect_to("/developer");
    assert_eq!(User::find_or_fail(user.id).await?.email_verified_at, Some(timestamp));

    let workspace = app.get("/developer").with_cookies_from(&registered).await;
    workspace
        .assert_ok()
        .assert_header("x-frame-options", "DENY")
        .assert_header_contains("cache-control", "no-store")
        .assert_inertia()
        .missing("password")
        .missing("remember_token");
    assert!(workspace.assert_inertia().page().encrypt_history);

    let logout = app.post("/logout").with_cookies_from(&registered).await;
    logout.assert_guest().assert_redirect_to("/login");
    let guest = app.get("/login").with_cookies_from(&logout).await;
    assert!(guest.assert_inertia().page().clear_history);
    app.get("/developer")
        .with_cookies_from(&logout)
        .await
        .assert_redirect_to("/login");
    let login = app.post("/login").form([registration()[1], registration()[2]]).await;
    login
        .assert_authenticated_as(&user)
        .assert_redirect_to("/developer")
        .assert_cookie_missing("remember_web");
    app.get("/developer").with_cookies_from(&login).await.assert_ok();
    Ok(())
}

#[laravel::test]
async fn remembered_cli_login_restores_the_workspace_until_logout(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let login = app
        .post("/login")
        .json(json!({"email": user.email, "password": "password", "remember": true}))
        .await;
    login.assert_authenticated_as(&user).assert_redirect_to("/developer");
    let remember = login.cookie("remember_web").expect("persistent login cookie");

    app.travel(7.days());
    let restored = app.get("/developer").cookie("remember_web", &remember).await;
    restored
        .assert_ok()
        .assert_authenticated_as(&user)
        .assert_inertia()
        .equals("user.id", user.id);
    app.get("/developer")
        .with_cookies_from(&restored)
        .await
        .assert_authenticated_as(&user);

    app.post("/logout")
        .with_cookies_from(&restored)
        .cookie("remember_web", &remember)
        .await
        .assert_redirect_to("/login")
        .assert_cookie_expired("remember_web");
    app.get("/developer")
        .cookie("remember_web", &remember)
        .await
        .assert_guest()
        .assert_redirect_to("/login");
    Ok(())
}

#[laravel::test]
async fn persistent_login_requires_valid_credentials_and_explicit_opt_in(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.post("/login")
        .json(json!({"email": user.email, "password": "password", "remember": "invalid"}))
        .await
        .assert_invalid(&["remember"])
        .assert_cookie_missing("remember_web");
    app.post("/login")
        .json(json!({"email": user.email, "password": "wrong", "remember": true}))
        .await
        .assert_invalid(&["email"])
        .assert_cookie_missing("remember_web");
    app.post("/login")
        .json(json!({"email": user.email, "password": "password", "remember": false}))
        .await
        .assert_authenticated_as(&user)
        .assert_cookie_missing("remember_web");
    Ok(())
}

#[laravel::test]
async fn verification_rejects_tampering_expiry_and_other_accounts(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let user = User::factory().unverified().create().await?;
    let other = User::factory().unverified().create().await?;
    app.post("/verify-email")
        .acting_as(&user)
        .await
        .assert_redirect_to("/verify-email");
    let messages = mail.queued::<VerificationEmail>();
    let link = &messages[0].mailable().url;
    app.get(link)
        .acting_as(&other)
        .await
        .assert_redirect_to("/verify-email");
    app.get(format!("{link}x"))
        .acting_as(&user)
        .await
        .assert_redirect_to("/verify-email");
    app.travel(2.hours());
    app.get(link)
        .acting_as(&user)
        .await
        .assert_redirect_to("/verify-email")
        .assert_session_has("status", "链接已失效，请重发邮件。");
    assert!(User::find_or_fail(user.id).await?.email_verified_at.is_none());
    assert!(User::find_or_fail(other.id).await?.email_verified_at.is_none());
    app.post("/verify-email")
        .acting_as(&user)
        .await
        .assert_redirect_to("/verify-email");
    let fresh = mail.queued::<VerificationEmail>();
    assert_eq!(fresh.len(), 2);
    app.get(&fresh[1].mailable().url)
        .acting_as(&user)
        .await
        .assert_redirect_to("/developer");
    Ok(())
}

#[laravel::test]
async fn login_registration_and_verification_are_limited(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let mut mismatch = registration();
    mismatch[3].1 = "incorrect";
    app.post("/register").form(mismatch).await.assert_invalid(&["password"]);
    app.post("/register").form(registration()).await.assert_authenticated();
    app.post("/register")
        .form(registration())
        .await
        .assert_invalid(&["email"]);
    let user = User::query()
        .filter(User::email.eq("alice@example.test"))
        .first_or_fail()
        .await?;
    for _ in 0..5 {
        app.post("/login")
            .form([registration()[1], ("password", "wrong")])
            .await
            .assert_invalid(&["email"]);
    }
    app.post("/login")
        .form([registration()[1], registration()[2]])
        .await
        .assert_invalid(&["email"]);
    for _ in 0..6 {
        app.post("/verify-email").acting_as(&user).await.assert_redirect();
    }
    app.post("/verify-email").acting_as(&user).await.assert_status(429);
    let messages = mail.queued::<VerificationEmail>();
    assert_eq!(messages.len(), 7);
    app.get(&messages[0].mailable().url)
        .acting_as(&user)
        .await
        .assert_redirect_to("/developer");
    Ok(())
}
