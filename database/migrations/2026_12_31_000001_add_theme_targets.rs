use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    db::query!(
        tx,
        "ALTER TABLE plugin_revisions ADD COLUMN target TEXT
         CHECK (target IS NULL OR (metadata->>'kind' IS NOT DISTINCT FROM 'theme'
                AND target IN ('admin','frontend','both')))"
    )
    .statement()
    .await?;
    // Only validated theme revisions had a preview before scoped themes were introduced.
    db::query!(
        tx,
        "UPDATE plugin_revisions r SET target='admin' FROM theme_previews t
         WHERE r.id=t.revision_id AND r.metadata->>'kind'='theme'"
    )
    .update()
    .await?;
    Ok(())
}
