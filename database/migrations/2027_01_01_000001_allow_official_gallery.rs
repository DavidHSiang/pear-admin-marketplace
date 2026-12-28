use laravel::db::{self, Transaction};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Keep the legacy module reserved, including case variants and theme names.
    db::query!(
        tx,
        "ALTER TABLE plugins DROP CONSTRAINT plugins_reserved_check,
         ADD CONSTRAINT plugins_reserved_check CHECK (
            module_name NOT IN ('dept','dict','giftmanager','helloworld','log','mail','monitor','photo','realip','replacepage','marketplace')
            OR (plugin_key='photo' AND kind='plugin' AND access='free'))"
    )
    .statement()
    .await?;
    // Lock the owner during registration so a concurrent role change cannot race the claim.
    db::query!(
        tx,
        "CREATE FUNCTION check_gallery_owner() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
            PERFORM id FROM users WHERE id=NEW.owner_id AND role='official' AND email_verified_at IS NOT NULL FOR SHARE;
            IF NOT FOUND THEN
                RAISE EXCEPTION 'photo requires a verified official owner' USING ERRCODE='23514';
            END IF;
            RETURN NEW;
         END
         $$"
    )
    .statement()
    .await?;
    db::query!(
        tx,
        "CREATE TRIGGER plugins_gallery_owner BEFORE INSERT OR UPDATE OF owner_id,plugin_key ON plugins
         FOR EACH ROW WHEN (NEW.plugin_key='photo') EXECUTE FUNCTION check_gallery_owner()"
    )
    .statement()
    .await?;
    Ok(())
}
