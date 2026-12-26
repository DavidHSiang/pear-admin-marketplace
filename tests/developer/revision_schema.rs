use app::models::{Plugin, User};
use laravel::{db, testing::prelude::*};

#[laravel::test(app=super::isolated_storage)]
async fn revision_pointers_cannot_cross_versions(_app: Application) -> laravel::Result<()> {
    let author = User::factory().create().await?;
    let plugin = Plugin::factory().for_(Plugin::owner, &author).create().await?;
    let owner = author.id;
    let plugin_id = plugin.id;
    let first = db::query!("INSERT INTO plugin_versions(plugin_id, version) VALUES({plugin_id}, '1') RETURNING id")
        .scalar::<u64>()
        .await?
        .unwrap();
    let second = db::query!("INSERT INTO plugin_versions(plugin_id, version) VALUES({plugin_id}, '2') RETURNING id")
        .scalar::<u64>()
        .await?
        .unwrap();
    let meta = serde_json::json!({"id": plugin.plugin_key});
    let digest = app::release::sha256(b"[]");
    let id = db::query!(
        "INSERT INTO plugin_revisions(version_id,revision_no,author_id,metadata,changelog,state,variant_set_sha256)
         VALUES ({first},1,{owner},{meta},'','draft',{digest}) RETURNING id"
    )
    .scalar::<u64>()
    .await?
    .unwrap();
    db::query!("UPDATE plugin_versions SET head_revision_id={id} WHERE id={first}")
        .update()
        .await?;
    let head = db::transaction(async |tx| {
        db::query!(tx, "UPDATE plugin_versions SET head_revision_id={id} WHERE id={second}")
            .update()
            .await
    })
    .await;
    assert!(head.is_err());
    let published = db::transaction(async |tx| {
        db::query!(
            tx,
            "UPDATE plugin_versions SET published_revision_id={id} WHERE id={second}"
        )
        .update()
        .await
    })
    .await;
    assert!(published.is_err());
    let parent = db::transaction(async |tx| {
        db::query!(tx,"INSERT INTO plugin_revisions(version_id,revision_no,author_id,metadata,changelog,state,variant_set_sha256,parent_revision_id)
         VALUES ({second},1,{owner},{meta},'','draft',{digest},{id})").insert().await
    }).await;
    assert!(parent.is_err());
    Ok(())
}
