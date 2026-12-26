use laravel::db::{Transaction, col};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("snapshots", |table| {
            table.id();
            table.string("archive_sha256").length(64).nullable().unique();
            table.string("catalog_sha256").length(64);
            table.text("catalog");
            table.timestamp("created_at").use_current();
        })
        .await?;
    tx.schema()
        .create("packages", |table| {
            table.id();
            table.text("path").unique();
            table.string("sha256").length(64);
            table.big_integer("size");
            table.check("packages_positive_size", col("size").gt(0));
        })
        .await?;
    tx.schema()
        .create("snapshot_packages", |table| {
            table.foreign_id("snapshot_id").constrained();
            table.foreign_id("package_id").constrained();
            table.primary(["snapshot_id", "package_id"]);
            table.index("package_id");
        })
        .await?;
    tx.schema()
        .create("current_snapshot", |table| {
            table.integer("id").primary();
            table.check("current_snapshot_singleton", col("id").eq(1));
            table.foreign_id("snapshot_id").nullable().constrained();
        })
        .await
}
