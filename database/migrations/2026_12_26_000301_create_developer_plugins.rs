use laravel::db::{self, Transaction, col};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.string("role").default("developer");
            table.check(
                "users_role_check",
                col("role").is_in(["developer", "reviewer", "operator"]),
            );
        })
        .await?;
    tx.schema()
        .create("role_changes", |table| {
            table.id();
            table.foreign_id("user_id").constrained().restrict_on_delete();
            table.string("actor");
            table.text("reason");
            table.string("from_role");
            table.string("to_role");
            table.timestamp("created_at").use_current();
            table.index(["user_id", "id"]);
        })
        .await?;

    tx.schema()
        .create("plugins", |table| {
            table.id();
            table.foreign_id("owner_id").references("users").restrict_on_delete();
            table.string("plugin_key").length(64).unique();
            table.string("module_name").length(64).unique();
            table.string("name");
            table.string("category");
            table.text("description");
            table.jsonb("required");
            table.jsonb("optional");
            table.boolean("default_enabled");
            table.timestamps();
            table.index(["owner_id", "id"]);
            table.check(
                "plugins_category_check",
                col("category").is_in(["business", "extension", "example"]),
            );
        })
        .await?;

    // The v2.2.0 archive and built-ins share ten keys. Keep their reservation even after delisting.
    db::query!(tx, "ALTER TABLE plugins
        ADD CONSTRAINT plugins_id_check CHECK (plugin_key COLLATE \"C\" ~ '^[A-Za-z][A-Za-z0-9_-]*$'),
        ADD CONSTRAINT plugins_module_check CHECK (module_name = replace(lower(plugin_key COLLATE \"C\"), '-', '_')),
        ADD CONSTRAINT plugins_reserved_check CHECK (module_name NOT IN
            ('dept','dict','giftmanager','helloworld','log','mail','monitor','photo','realip','replacepage','marketplace'))")
        .statement().await?;
    Ok(())
}
