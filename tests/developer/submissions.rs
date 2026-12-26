use super::{
    Draft,
    checks::{baseline, job, source},
    isolated_storage,
};
use app::{
    jobs::ValidateRevision,
    models::{Plugin, User, revision::PluginRevision, snapshot},
    release,
};
use laravel::{db, queue, testing::prelude::*};
use serde_json::json;

async fn ready(app: &Application, draft: &Draft) -> laravel::Result<PluginRevision> {
    let pending = draft.upload(app, "sqlite", "", source(&draft.plugin)).await?;
    app.job(job(&pending)).await.assert_succeeded();
    let ready = draft.head().await?;
    assert_eq!(ready.state, "ready");
    Ok(ready)
}

#[laravel::test(app=isolated_storage)]
async fn submitting_twice_records_one_event_and_returning_preserves_history(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let baseline_id = baseline().await?;
    let draft = Draft::create(&app).await?;
    let checked = ready(&app, &draft).await?;
    let id = checked.id;
    let submit = format!("{}/{id}/submissions", draft.revisions());
    for _ in 0..2 {
        app.post(&submit)
            .acting_as(&draft.user)
            .await
            .assert_redirect_to(&draft.workspace());
    }
    let submitted = draft.head().await?;
    assert_eq!(submitted.state, "submitted");
    assert_eq!(submitted.submitted_by, Some(draft.user.id));
    assert!(submitted.submitted_at.is_some());
    app.assert_database_count("submission_events", 1).await;
    app.assert_database_has(
        "submission_events",
        json!({
            "revision_id":id,"version_id":draft.version.id,"actor_id":draft.user.id,
            "variant_set_sha256":checked.variant_set_sha256,"from_state":"ready","to_state":"submitted"
        }),
    )
    .await;
    let reason = "请注明支持的版本。\n保留原始退回说明。";
    db::query!("UPDATE plugin_revisions SET state='returned', return_reason={reason} WHERE id={id}")
        .update()
        .await?;
    app.post(&submit)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    let revised = ready(&app, &draft).await?;
    assert_eq!(revised.parent_revision_id, Some(id));
    app.post(&submit)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    app.post(&format!("{}/{}/submissions", draft.revisions(), revised.id))
        .acting_as(&draft.user)
        .await
        .assert_redirect_to(&draft.workspace());
    app.assert_database_count("submission_events", 2).await;
    app.get(&draft.workspace())
        .acting_as(&draft.user)
        .await
        .assert_inertia()
        .equals("versions.0.revisions.0.state", "submitted")
        .equals("versions.0.revisions.1.state", "returned")
        .equals("versions.0.revisions.1.return_reason", reason)
        .equals("versions.0.revisions.1.validation_report.ok", true);
    assert_eq!(snapshot::current().await?.unwrap().id, baseline_id);
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn submission_requires_an_owned_current_complete_verified_set(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    baseline().await?;
    let draft = Draft::create(&app).await?;
    let first = draft.head().await?.id;
    let first_path = format!("{}/{first}/submissions", draft.revisions());
    app.post(&first_path)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    let good = json!({"ok":true,"issues":[],"variants":[]});
    let base = snapshot::current().await?.unwrap().id;
    db::query!("UPDATE plugin_revisions SET state='ready',validation_snapshot_id={base},validation_report={good} WHERE id={first}").update().await?;
    app.post(&first_path)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    let checked = ready(&app, &draft).await?;
    let id = checked.id;
    let version = checked.version_id;
    let stranger = User::factory().create().await?;
    let other = Plugin::factory().for_(Plugin::owner, &draft.user).create().await?;
    let submit = format!("{}/{id}/submissions", draft.revisions());
    app.post(&submit).acting_as(&stranger).await.assert_not_found();
    app.post(&format!(
        "/developer/plugins/{}/versions/{version}/revisions/{id}/submissions",
        other.id
    ))
    .acting_as(&draft.user)
    .await
    .assert_not_found();
    app.post(&format!("{}/99999999/submissions", draft.revisions()))
        .acting_as(&draft.user)
        .await
        .assert_not_found();
    for state in [
        "pending",
        "interrupted",
        "invalid",
        "superseded",
        "published",
        "returned",
        "draft",
    ] {
        db::query!("UPDATE plugin_revisions SET state={state} WHERE id={id}")
            .update()
            .await?;
        app.post(&submit)
            .acting_as(&draft.user)
            .await
            .assert_invalid(&["revision_id"]);
    }
    let hash = release::sha256(b"changed");
    db::query!("UPDATE plugin_revisions SET state='ready',variant_set_sha256={hash} WHERE id={id}")
        .update()
        .await?;
    app.post(&submit)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    let real_hash = checked.variant_set_sha256;
    for report in [
        json!({"ok":true}),
        json!({"ok":true,"issues":[],"variants":[{"driver":"mysql","ok":true,"issues":[]}]}),
        json!({"ok":true,"issues":[],"variants":[{"driver":"sqlite","ok":false,"issues":[]}]}),
        json!({"ok":true,"issues":[{"field":"catalog","reason":"invalid"}],"variants":[{"driver":"sqlite","ok":true,"issues":[]}]}),
    ] {
        db::query!(
            "UPDATE plugin_revisions SET variant_set_sha256={real_hash},validation_report={report} WHERE id={id}"
        )
        .update()
        .await?;
        app.post(&submit)
            .acting_as(&draft.user)
            .await
            .assert_invalid(&["revision_id"]);
    }
    let report = checked.validation_report.unwrap();
    db::query!("UPDATE plugin_revisions SET validation_report={report} WHERE id={id}")
        .update()
        .await?;
    db::query!("UPDATE plugin_versions SET published_revision_id={id} WHERE id={version}")
        .update()
        .await?;
    app.post(&submit)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    app.assert_database_empty("submission_events").await;
    Ok(())
}

#[laravel::test(app=isolated_storage)]
async fn only_the_owner_can_restart_an_interrupted_head_once(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let draft = Draft::create(&app).await?;
    let pending = draft.upload(&app, "sqlite", "", source(&draft.plugin)).await?;
    let id = pending.id;
    let retry = format!("{}/{id}/retries", draft.revisions());
    app.post(&retry)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    db::query!(
        "UPDATE plugin_revisions SET state='interrupted',redispatch_rounds=2,next_dispatch_at=NULL WHERE id={id}"
    )
    .update()
    .await?;
    let stranger = User::factory().create().await?;
    app.post(&retry).acting_as(&stranger).await.assert_not_found();
    app.post(&retry)
        .acting_as(&draft.user)
        .await
        .assert_redirect_to(&draft.workspace());
    app.post(&retry)
        .acting_as(&draft.user)
        .await
        .assert_invalid(&["revision_id"]);
    let retried = draft.head().await?;
    assert_eq!(retried.id, id);
    assert_eq!(retried.state, "pending");
    assert_eq!(retried.dispatch_generation, pending.dispatch_generation + 1);
    assert_eq!(retried.redispatch_rounds, 0);
    assert!(retried.next_dispatch_at.unwrap() > laravel::now().timestamp());
    queue.assert_pushed_where::<ValidateRevision>(|job| {
        job.revision_id == id
            && job.dispatch_generation == retried.dispatch_generation
            && job.variant_set_sha256 == pending.variant_set_sha256
    });
    app.assert_database_empty("submission_events").await;
    Ok(())
}
