use app::models::{Plugin, User, revision::PluginVersion};
use laravel::{db, testing::prelude::*};

#[laravel::test]
async fn audit_search_joins_submission_and_decision_history(app: Application) -> laravel::Result<()> {
    let author = User::factory().create().await?;
    let actor = User::factory().create().await?;
    let reviewer = User::factory().create().await?;
    let operator_id = actor.id;
    let reviewer_id = reviewer.id;
    db::query!("UPDATE users SET role='operator' WHERE id={operator_id}")
        .update()
        .await?;
    db::query!("UPDATE users SET role='reviewer' WHERE id={reviewer_id}")
        .update()
        .await?;
    let actor = User::find_or_fail(operator_id).await?;
    let reviewer = User::find_or_fail(reviewer_id).await?;
    let plugin = Plugin::factory().for_(Plugin::owner, &author).create().await?;
    let workspace = format!("/developer/plugins/{}", plugin.id);
    app.post(format!("{workspace}/versions"))
        .acting_as(&author)
        .form([("version", "1.2"), ("changelog", "首次提交")])
        .await
        .assert_redirect_to(&workspace);
    let version = PluginVersion::query()
        .filter(PluginVersion::plugin_id.eq(plugin.id))
        .first_or_fail()
        .await?;
    let id = version.head_revision_id.unwrap();
    db::query!("INSERT INTO submission_events(version_id,revision_id,actor_id,variant_set_sha256,from_state,to_state,created_at)
        SELECT version_id,id,author_id,variant_set_sha256,'ready','submitted','2026-06-01 00:00:00'
        FROM plugin_revisions WHERE id={id}").insert().await?;
    db::query!(
        "INSERT INTO audit_events(actor,action,reason,revision_id,generation,details,created_at)
        VALUES ('Team-Review','returned','缺少截图',{id},5,jsonb_build_object(),'2026-06-01 23:59:59'),
        ('Team-Ops','restored','演练',NULL,6,jsonb_build_object(),'2026-06-02 00:00:00')"
    )
    .insert()
    .await?;
    app.get("/operations").acting_as(&reviewer).await.assert_forbidden();
    app.get(format!("/operations?from=2026-06-01&to=2026-06-01&revision={id}"))
        .acting_as(&actor)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("events", 2)
        .equals("events.0.action", "returned")
        .equals("events.0.reason", "缺少截图")
        .equals("events.1.action", "submitted")
        .equals("events.1.actor", &author.name)
        .equals("events.1.revision_id", id);
    app.get("/operations?actor=team-ops")
        .acting_as(&actor)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("events", 1)
        .equals("events.0.action", "restored");
    app.get("/operations?actor=%25")
        .acting_as(&actor)
        .await
        .assert_inertia()
        .has_count("events", 0);
    for query in [
        "revision=-1",
        "revision=x",
        "from=invalid",
        "to=2026-02-30",
        "from=2026-09-01&to=2026-01-01",
    ] {
        app.get(format!("/operations?{query}"))
            .acting_as(&actor)
            .await
            .assert_status(400);
    }
    db::query!(
        "INSERT INTO audit_events(actor,action,reason,generation,details)
        VALUES ('legacy-operator','withdrawn','备份后撤回',7,
            jsonb_build_object('replayed',true,'original_revision_id',90001))"
    )
    .insert()
    .await?;
    app.get("/operations?revision=90001")
        .acting_as(&actor)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("events", 1)
        .equals("events.0.action", "withdrawn")
        .equals("events.0.original_revision_id", 90001)
        .equals("events.0.revision_id", serde_json::Value::Null);
    app.assert_database_count("audit_events", 3).await;
    Ok(())
}
