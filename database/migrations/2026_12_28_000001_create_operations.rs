use laravel::db::{self, Transaction, col};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("current_snapshot", |table| {
            table.big_integer("generation").default(0);
            table.check("snapshot_nonnegative_generation", col("generation").ge(0));
        })
        .await?;
    tx.schema()
        .create("audit_events", |table| {
            table.id();
            table.foreign_id("actor_id").nullable().references("users");
            table.text("actor");
            table.text("action");
            table.text("reason");
            table
                .foreign_id("revision_id")
                .nullable()
                .references("plugin_revisions");
            table.foreign_id("from_snapshot_id").nullable().references("snapshots");
            table.foreign_id("to_snapshot_id").nullable().references("snapshots");
            table.big_integer("generation");
            table.jsonb("details");
            table.timestamp("created_at").use_current();
            table.index("revision_id");
            table.index(["action", "created_at"]);
        })
        .await?;
    tx.schema()
        .create("package_identities", |table| {
            table.foreign_id("package_id").references("packages");
            table.primary(["package_id"]);
            table.text("plugin_key");
            table.text("version");
            table.text("driver");
            table
                .foreign_id("revision_id")
                .nullable()
                .references("plugin_revisions");
            table.index(["plugin_key", "version", "driver"]);
            table.index("revision_id");
        })
        .await?;
    tx.schema()
        .create("disable_events", |table| {
            table.big_integer("sequence").primary();
            table.check("disable_sequence_positive", col("sequence").gt(0));
            table.string("previous_sha256").length(64);
            table.string("sha256").length(64).unique();
            table.jsonb("payload");
            table.timestamp("created_at").use_current();
        })
        .await?;
    tx.schema()
        .create("disabled_paths", |table| {
            table.text("path").primary();
            table.big_integer("sequence");
            table.foreign(["sequence"]).references("disable_events", ["sequence"]);
        })
        .await?;
    tx.schema()
        .create("disabled_hashes", |table| {
            table.string("sha256").length(64).primary();
            table.big_integer("sequence");
            table.foreign(["sequence"]).references("disable_events", ["sequence"]);
        })
        .await?;
    tx.schema()
        .create("download_counts", |table| {
            table.date("day");
            table.foreign_id("package_id").references("packages");
            table.text("driver");
            table.big_integer("requests");
            table.check("download_requests_positive", col("requests").gt(0));
            table.primary(["day", "package_id", "driver"]);
            table.index("package_id");
        })
        .await?;
    // Only the previously active release has evidence of activation on upgrade.
    db::query!(tx, "WITH active AS (
        SELECT s.id, s.catalog::jsonb AS data FROM snapshots s
        JOIN current_snapshot c ON c.snapshot_id=s.id
    ), files AS (
        SELECT a.id, plugin->>'id' AS plugin_key, plugin->>'version' AS version, d.key AS driver, d.value AS entry
        FROM active a CROSS JOIN LATERAL jsonb_array_elements(a.data->'plugins') plugin
        CROSS JOIN LATERAL jsonb_each(plugin->'downloads') d
        UNION ALL
        SELECT id, data->'connector'->>'id', data->'connector'->>'version', 'connector', data->'connector'
        FROM active
    )
    INSERT INTO package_identities(package_id,plugin_key,version,driver)
    SELECT p.id,f.plugin_key,f.version,f.driver FROM files f
    JOIN packages p ON p.path=f.entry->>'file' AND p.sha256=lower(f.entry->>'sha256') AND p.size=(f.entry->>'size')::bigint
    JOIN snapshot_packages sp ON sp.snapshot_id=f.id AND sp.package_id=p.id").insert().await?;
    Ok(())
}
