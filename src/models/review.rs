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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_target: Option<String>,
    pub kind: String,
    pub id: u64,
    pub revision_no: i32,
    pub version_id: u64,
    pub version: String,
    pub plugin_key: String,
    pub access: String,
    pub price_cents: i64,
    #[serde(skip)]
    pub restricted_revision_id: Option<u64>,
    pub name: String,
    pub author: String,
    pub submitted_at: Timestamp,
    pub drivers: db::Json<Vec<String>>,
}

pub(crate) async fn queue(user: &User) -> laravel::Result<Vec<Item>> {
    laravel::abort_unless(user.is_reviewer(), 403)?;
    let reviewer = user.id;
    db::query!("SELECT r.id, r.revision_no, r.version_id, v.version, p.plugin_key, r.metadata->>'name' AS name,
        r.target, (SELECT target FROM plugin_revisions WHERE id=p.restricted_revision_id) AS previous_target,
        p.kind, p.access, p.price_cents, p.restricted_revision_id, a.name AS author, r.submitted_at,
        COALESCE((SELECT jsonb_agg(driver ORDER BY driver) FROM revision_variants WHERE revision_id=r.id),'[]'::jsonb) AS drivers
        FROM plugin_versions v JOIN plugin_revisions r ON r.id=v.head_revision_id AND r.version_id=v.id
        JOIN plugins p ON p.id=v.plugin_id JOIN users a ON a.id=r.author_id
        WHERE (p.access='free' OR (p.access='paid' AND r.author_id=p.owner_id AND r.submitted_by=p.owner_id
            AND EXISTS(SELECT FROM paid_publishers WHERE id=p.owner_id)))
            AND (p.plugin_key<>'photo' OR (r.author_id=p.owner_id AND r.submitted_by=p.owner_id
                AND EXISTS(SELECT FROM users WHERE id=p.owner_id AND role='official' AND email_verified_at IS NOT NULL)))
            AND r.state='submitted' AND v.published_revision_id IS NULL AND r.submitted_at IS NOT NULL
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
        WHERE (p.access='free' OR (p.access='paid' AND r.author_id=p.owner_id AND r.submitted_by=p.owner_id
            AND EXISTS(SELECT FROM paid_publishers WHERE id=p.owner_id)))
            AND (p.plugin_key<>'photo' OR (r.author_id=p.owner_id AND r.submitted_by=p.owner_id
                AND EXISTS(SELECT FROM users WHERE id=p.owner_id AND role='official' AND email_verified_at IS NOT NULL)))
            AND r.id={id} AND r.state='submitted' AND v.head_revision_id=r.id AND v.published_revision_id IS NULL
            AND r.author_id<>{reviewer} AND r.submitted_by<>{reviewer} AND p.owner_id<>{reviewer}"
    )
    .select_one_as::<PluginRevision>()
    .await?
    .or_abort(404)?;
    let variants = revision::variants(id).await?;
    Ok(RevisionHistory { revision, variants })
}

use super::{revision::PluginVersion, snapshot};
use laravel::validation::invalid;

pub(crate) struct Locked {
    pub reviewer: User,
    pub version: PluginVersion,
    pub submission: PluginRevision,
    pub access: String,
    pub price_cents: i64,
    pub restricted_revision_id: Option<u64>,
    pub active: Option<u64>,
    pub generation: u64,
}

pub(crate) async fn lock_submission(tx: &mut db::Transaction<'_>, actor: u64, id: u64) -> laravel::Result<Locked> {
    laravel::abort_unless(id <= i64::MAX as u64, 404)?;
    let active = snapshot::lock_current(tx).await?;
    let generation = snapshot::generation(tx).await?;
    let version = db::query!(
        tx,
        "SELECT v.* FROM plugin_versions v JOIN plugin_revisions r ON v.id=r.version_id WHERE r.id={id} FOR UPDATE OF v"
    )
    .select_one_as::<PluginVersion>()
    .await?
    .or_abort(404)?;
    let submission = db::query!(tx, "SELECT * FROM plugin_revisions WHERE id={id} FOR UPDATE")
        .select_one_as::<PluginRevision>()
        .await?
        .or_abort(404)?;
    let plugin_id = version.plugin_id;
    let (owner, plugin_key, kind, access, price_cents, restricted_revision_id) = db::query!(
        tx,
        "SELECT owner_id,plugin_key,kind,access,price_cents,restricted_revision_id FROM plugins WHERE id={plugin_id} FOR UPDATE"
    )
    .select_one_as::<(u64, String, String, String, i64, Option<u64>)>()
    .await?
    .or_abort(404)?;
    let reviewer = db::query!(tx, "SELECT * FROM users WHERE id={actor} FOR UPDATE")
        .select_one_as::<User>()
        .await?
        .or_abort(403)?;
    laravel::abort_unless(reviewer.is_reviewer(), 403)?;
    laravel::abort_unless(
        matches!(access.as_str(), "free" | "paid")
            && actor != owner
            && actor != submission.author_id
            && submission.submitted_by != Some(actor),
        404,
    )?;

    if access == "paid" || plugin_key == "photo" {
        let publisher = if plugin_key == "photo" {
            db::query!(
                tx,
                "SELECT id FROM users WHERE id={owner} AND role='official' AND email_verified_at IS NOT NULL FOR SHARE"
            )
            .scalar::<u64>()
            .await?
        } else {
            db::query!(tx, "SELECT id FROM paid_publishers WHERE id={owner} FOR SHARE")
                .scalar::<u64>()
                .await?
        };
        laravel::abort_unless(
            publisher == Some(owner) && submission.author_id == owner && submission.submitted_by == Some(owner),
            404,
        )?;
    }
    if version.published_revision_id.is_some()
        || version.head_revision_id != Some(id)
        || submission.version_id != version.id
        || submission.state != "submitted"
        || submission.metadata.id != plugin_key
        || submission.metadata.is_theme() != (kind == "theme")
    {
        invalid!(preview=>"修订已发生变化，请刷新审核队列。");
    }
    let digest = &submission.variant_set_sha256;
    let submitter = submission.submitted_by;
    let version_id = version.id;
    if db::query!(
        tx,
        "SELECT id FROM submission_events WHERE version_id={version_id} AND revision_id={id}
        AND actor_id={submitter} AND variant_set_sha256={digest} FOR SHARE"
    )
    .scalar::<u64>()
    .await?
    .is_none()
    {
        invalid!(preview=>"无法核对原始送审记录，请刷新审核队列。");
    }
    Ok(Locked {
        reviewer,
        version,
        submission,
        access,
        price_cents,
        restricted_revision_id,
        active,
        generation,
    })
}

pub(crate) async fn send_back(user: &User, id: u64, reason: &str) -> laravel::Result<()> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 2000 || reason.contains('\0') {
        invalid!(reason=>"请填写 1 到 2000 字的退回原因。");
    }
    db::transaction(async |tx|{
        let locked=lock_submission(tx,user.id,id).await?;
        db::query!(tx,"UPDATE plugin_revisions SET state='returned',return_reason={reason} WHERE id={id}").update().await?;
        record(tx,Audit{
            actor_id:Some(locked.reviewer.id),actor:locked.reviewer.name,action:"returned".into(),reason:reason.to_owned(),revision_id:Some(id),
            from_snapshot_id:locked.active,to_snapshot_id:locked.active,generation:locked.generation,
            details:serde_json::json!({"version_id":locked.version.id,"variant_set_sha256":locked.submission.variant_set_sha256}),
        }).await
    }).await
}
