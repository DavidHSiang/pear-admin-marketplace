use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Only free functional plugins use the legacy catalog. Other releases share the reviewed pointer.
    db::query!(
        tx,
        "ALTER TABLE plugins ADD COLUMN kind TEXT NOT NULL DEFAULT 'plugin' CHECK (kind IN ('plugin','theme')),
         DROP CONSTRAINT plugin_access_check,
         ADD CONSTRAINT plugin_access_check CHECK (
              (access='free' AND price_cents=0 AND (kind='theme' OR restricted_revision_id IS NULL))
           OR (access='private' AND price_cents=0)
           OR (access='paid' AND price_cents BETWEEN 1 AND 99999999)),
         ADD CONSTRAINT theme_profile_check CHECK (
            kind <> 'theme' OR (category='extension' AND NOT default_enabled AND required='[]'::jsonb AND optional='[]'::jsonb))"
    ).statement().await?;
    db::query!(
        tx,
        "ALTER TABLE revision_variants DROP CONSTRAINT revision_variants_driver_check,
         ADD CONSTRAINT revision_variants_driver_check CHECK (
            driver IN ('postgres','mysql','sqlite') OR (driver='universal' AND size BETWEEN 1 AND 8388608))"
    ).statement().await?;
    db::query!(
        tx,
        "CREATE TABLE theme_previews (
            revision_id BIGINT PRIMARY KEY REFERENCES plugin_revisions(id) ON DELETE CASCADE,
            sha256 TEXT NOT NULL, author TEXT NOT NULL, png BYTEA NOT NULL)"
    ).statement().await?;
    db::query!(
        tx,
        "CREATE VIEW published_themes AS
        SELECT p.plugin_key AS id, r.metadata->>'name' AS name, r.metadata->>'description' AS description,
               a.author, v.version, f.sha256, f.size, p.access, p.price_cents, r.id AS revision_id,
               'themes/' || p.plugin_key || '-' || f.sha256 AS stem
        FROM plugins p JOIN plugin_revisions r ON r.id=p.restricted_revision_id
        JOIN plugin_versions v ON v.id=r.version_id AND v.plugin_id=p.id AND v.published_revision_id=r.id
        JOIN revision_variants f ON f.revision_id=r.id AND f.driver='universal'
        JOIN theme_previews a ON a.revision_id=r.id AND a.sha256=f.sha256
        WHERE p.kind='theme' AND p.listed AND r.state='published' AND r.metadata->>'kind'='theme'
          AND r.author_id=p.owner_id AND r.submitted_by=p.owner_id
          AND (p.access='free' OR (p.access='paid' AND EXISTS(SELECT FROM paid_publishers u WHERE u.id=p.owner_id)))
          AND NOT EXISTS(SELECT FROM disabled_hashes h WHERE h.sha256=f.sha256)
          AND NOT EXISTS(SELECT FROM disabled_paths d WHERE d.path='themes/' || p.plugin_key || '-' || f.sha256 || '.zip')"
    ).statement().await?;
    Ok(())
}
