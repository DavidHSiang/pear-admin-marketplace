use laravel::db;

pub struct Audit {
    pub actor_id: Option<u64>,
    pub actor: String,
    pub action: String,
    pub reason: String,
    pub revision_id: Option<u64>,
    pub from_snapshot_id: Option<u64>,
    pub to_snapshot_id: Option<u64>,
    pub generation: u64,
    pub details: serde_json::Value,
}

pub async fn record(tx: &mut db::Transaction<'_>, audit: Audit) -> laravel::Result<()> {
    let Audit {
        actor_id,
        actor,
        action,
        reason,
        revision_id,
        from_snapshot_id,
        to_snapshot_id,
        generation,
        details,
    } = audit;
    let details = db::Json(details);
    db::query!(tx,"INSERT INTO audit_events(actor_id,actor,action,reason,revision_id,from_snapshot_id,to_snapshot_id,generation,details)
    VALUES({actor_id},{actor},{action},{reason},{revision_id},{from_snapshot_id},{to_snapshot_id},{generation},{details})")
    .insert().await?;
    Ok(())
}

use super::{
    User,
    revision::{self, PluginRevision, RevisionHistory},
};
use laravel::{prelude::*, time::Timestamp};
use serde::Serialize;

#[derive(db::FromRow, Serialize)]
pub(crate) struct Item {
    pub id: u64,
    pub revision_no: i32,
    pub version_id: u64,
    pub version: String,
    pub plugin_key: String,
    pub name: String,
    pub author: String,
    pub submitted_at: Timestamp,
    pub drivers: db::Json<Vec<String>>,
}

pub(crate) async fn queue(user: &User) -> laravel::Result<Vec<Item>> {
    laravel::abort_unless(user.is_reviewer(), 403)?;
    let reviewer = user.id;
    db::query!("SELECT r.id, r.revision_no, r.version_id, v.version, p.plugin_key, r.metadata->>'name' AS name,
        a.name AS author, r.submitted_at,
        COALESCE((SELECT jsonb_agg(driver ORDER BY driver) FROM revision_variants WHERE revision_id=r.id),'[]'::jsonb) AS drivers
        FROM plugin_versions v JOIN plugin_revisions r ON r.id=v.head_revision_id AND r.version_id=v.id
        JOIN plugins p ON p.id=v.plugin_id JOIN users a ON a.id=r.author_id
        WHERE r.state='submitted' AND v.published_revision_id IS NULL AND r.submitted_at IS NOT NULL
            AND r.author_id<>{reviewer} AND r.submitted_by<>{reviewer} AND p.owner_id<>{reviewer}
        ORDER BY r.submitted_at, r.id").select_as().await
}

pub(crate) async fn submission(user: &User, id: u64) -> laravel::Result<RevisionHistory> {
    laravel::abort_unless(user.is_reviewer(), 403)?;
    laravel::abort_unless(id <= i64::MAX as u64, 404)?;
    let reviewer = user.id;
    let revision = db::query!(
        "SELECT r.* FROM plugin_revisions r JOIN plugin_versions v ON v.id=r.version_id
        JOIN plugins p ON p.id=v.plugin_id
        WHERE r.id={id} AND r.state='submitted' AND v.head_revision_id=r.id AND v.published_revision_id IS NULL
            AND r.author_id<>{reviewer} AND r.submitted_by<>{reviewer} AND p.owner_id<>{reviewer}"
    )
    .select_one_as::<PluginRevision>()
    .await?
    .or_abort(404)?;
    let variants = revision::variants(id).await?;
    Ok(RevisionHistory { revision, variants })
}
