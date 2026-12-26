use laravel::db::{Transaction, col};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("plugin_versions", |table| {
            table.id();
            table.foreign_id("plugin_id").constrained();
            table.string("version").length(128);
            table.foreign_id("head_revision_id").nullable();
            table.foreign_id("published_revision_id").nullable();
            table.timestamp("created_at").use_current();
            table.unique(["plugin_id", "version"]);
        })
        .await?;
    tx.schema()
        .create("plugin_revisions", |table| {
            table.id();
            table.foreign_id("version_id").references("plugin_versions");
            table.integer("revision_no");
            table.foreign_id("parent_revision_id").nullable();
            table.foreign_id("author_id").references("users");
            table.jsonb("metadata");
            table.text("changelog");
            table.string("variant_set_sha256").length(64);
            table.enumeration(
                "state",
                [
                    "draft",
                    "pending",
                    "invalid",
                    "ready",
                    "interrupted",
                    "superseded",
                    "submitted",
                    "returned",
                    "published",
                ],
            );
            table
                .foreign_id("validation_snapshot_id")
                .nullable()
                .references("snapshots");
            table.jsonb("validation_report").nullable();
            table.integer("dispatch_generation").default(0);
            table.integer("redispatch_rounds").default(0);
            table.timestamp("next_dispatch_at").nullable();
            table.foreign_id("submitted_by").nullable().references("users");
            table.timestamp("submitted_at").nullable();
            table.text("return_reason").nullable();
            table.timestamp("created_at").use_current();
            table.unique(["version_id", "revision_no"]);
            table.unique(["version_id", "id"]);
            table.index(["state", "next_dispatch_at"]);
            table.check("revision_positive_number", col("revision_no").gt(0));
            table.check("revision_dispatch_generation", col("dispatch_generation").ge(0));
            table.check(
                "revision_bounded_redispatch",
                col("redispatch_rounds").ge(0) & col("redispatch_rounds").le(2),
            );
        })
        .await?;
    tx.schema()
        .alter("plugin_revisions", |table| {
            table
                .foreign(["version_id", "parent_revision_id"])
                .references("plugin_revisions", ["version_id", "id"]);
        })
        .await?;
    tx.schema()
        .alter("plugin_versions", |table| {
            table
                .foreign(["id", "head_revision_id"])
                .references("plugin_revisions", ["version_id", "id"]);
            table
                .foreign(["id", "published_revision_id"])
                .references("plugin_revisions", ["version_id", "id"]);
        })
        .await?;
    tx.schema()
        .create("revision_variants", |table| {
            table.id();
            table.foreign_id("revision_id").references("plugin_revisions");
            table.enumeration("driver", ["postgres", "mysql", "sqlite"]);
            table.string("private_key").length(64);
            table.big_integer("size");
            table.string("sha256").length(64);
            table.text("notes").default("");
            table.unique(["revision_id", "driver"]);
            table.index("private_key");
            table.check("revision_package_size", col("size").gt(0) & col("size").le(67108864));
        })
        .await?;
    tx.schema()
        .create("submission_events", |table| {
            table.id();
            table.foreign_id("version_id");
            table.foreign_id("revision_id").unique();
            table
                .foreign(["version_id", "revision_id"])
                .references("plugin_revisions", ["version_id", "id"]);
            table.foreign_id("actor_id").references("users");
            table.string("variant_set_sha256").length(64);
            table.enumeration("from_state", ["ready"]);
            table.enumeration("to_state", ["submitted"]);
            table.timestamp("created_at").use_current();
        })
        .await
}
