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
