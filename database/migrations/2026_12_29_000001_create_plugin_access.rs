use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    db::query!(
        tx,
        "ALTER TABLE users DROP CONSTRAINT users_role_check,
        ADD CONSTRAINT users_role_check CHECK (role IN ('developer','reviewer','operator','official'))"
    )
    .statement()
    .await?;
    db::query!(
        tx,
        "ALTER TABLE plugins
        ADD COLUMN access TEXT NOT NULL DEFAULT 'free',
        ADD COLUMN price_cents BIGINT NOT NULL DEFAULT 0,
        ADD COLUMN listed BOOLEAN NOT NULL DEFAULT TRUE,
        ADD COLUMN restricted_revision_id BIGINT REFERENCES plugin_revisions(id),
        ADD CONSTRAINT plugin_access_check CHECK (
             (access='free' AND price_cents=0 AND restricted_revision_id IS NULL)
          OR (access='private' AND price_cents=0)
          OR (access='paid' AND price_cents BETWEEN 1 AND 99999999))"
    )
    .statement()
    .await?;
    // Sharing the eligibility rule keeps the workspace, review and storefront in sync.
    db::query!(
        tx,
        "CREATE VIEW paid_publishers AS
        SELECT id FROM users WHERE role='official' AND email_verified_at IS NOT NULL"
    )
    .statement()
    .await?;
    // The saved revision is the sole source of displayed metadata. Draft edits never go live.
    db::query!(
        tx,
        "CREATE VIEW restricted_plugins AS
        SELECT p.plugin_key,p.access,p.price_cents,p.listed,p.owner_id,r.id AS revision_id,
            r.metadata->>'name' AS name,r.metadata->>'description' AS description,
            r.metadata->>'category' AS category,v.version
        FROM plugins p JOIN plugin_revisions r ON r.id=p.restricted_revision_id
        JOIN plugin_versions v ON v.id=r.version_id AND v.plugin_id=p.id AND v.published_revision_id=r.id
        WHERE p.access IN ('private','paid') AND r.state='published' AND r.author_id=p.owner_id"
    )
    .statement()
    .await?;
    Ok(())
}
