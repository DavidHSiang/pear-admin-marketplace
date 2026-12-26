// Copy to tests/market_host.rs in a disposable v2.2.0 host. No production route or password is added.
use laravel::testing::prelude::*;
use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};

#[tokio::test]
async fn issue_disposable_browser_sessions() {
    assert_eq!(std::env::var("APP_ENV").unwrap(), "testing");
    assert_eq!(std::env::var("SESSION_COOKIE").unwrap(), "pear_visual_fixture");
    let prefix = std::env::var("PEAR_FIXTURE").unwrap();
    let app = app::create();
    for (id, suffix) in [(1, ""), (2, ".limited")] {
        let response = app
            .get("/system/rights/configs")
            .with_session(json!({"pear":{"user_id":id,"permissions":[]}}))
            .await;
        response.assert_ok().assert_json_path("tab.max", 30);
        let cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|s| s.split(';').next()?.strip_prefix("pear_visual_fixture="))
            .unwrap();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(format!("{prefix}{suffix}"))
            .unwrap();
        file.write_all(cookie.as_bytes()).unwrap();
    }
}
