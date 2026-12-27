use super::User;
use laravel::db;
use serde::Serialize;

#[derive(Serialize, db::FromRow)]
pub(crate) struct Offer {
    pub plugin_key: String,
    pub name: String,
    pub description: String,
    category: String,
    version: String,
    price_cents: i64,
    drivers: db::Json<Vec<String>>,
}

pub(crate) async fn offers(key: Option<&str>) -> laravel::Result<Vec<Offer>> {
    db::query!(
        "SELECT p.plugin_key,p.name,p.description,p.category,p.version,p.price_cents,
          (SELECT jsonb_agg(driver ORDER BY driver) FROM revision_variants WHERE revision_id=p.revision_id) AS drivers
         FROM restricted_plugins p JOIN paid_publishers u ON u.id=p.owner_id
         WHERE p.access='paid' AND p.listed AND ({key}::text IS NULL OR plugin_key={key})
         ORDER BY p.revision_id DESC"
    )
    .select_as()
    .await
}

#[derive(Serialize, db::FromRow)]
pub(crate) struct LibraryItem {
    plugin_key: String,
    name: String,
    version: String,
    access: String,
    price_cents: i64,
    revision_id: u64,
    downloads: db::Json<serde_json::Value>,
}

pub(crate) async fn has_paid_release(owner: u64) -> laravel::Result<bool> {
    Ok(
        db::query!("SELECT EXISTS(SELECT FROM restricted_plugins WHERE owner_id={owner} AND access='paid')")
            .scalar::<bool>()
            .await?
            == Some(true),
    )
}

pub(crate) async fn library(user: &User) -> laravel::Result<Vec<LibraryItem>> {
    let owner = user.id;
    let private = user.can_publish_private();
    db::query!(
        "SELECT p.plugin_key,p.name,p.version,p.access,p.price_cents,p.revision_id,
            (SELECT jsonb_agg(jsonb_build_object('driver',driver,'size',size,'sha256',sha256) ORDER BY driver)
             FROM revision_variants WHERE revision_id=p.revision_id) AS downloads
         FROM restricted_plugins p WHERE p.owner_id={owner} AND (p.access='paid' OR {private})
         ORDER BY p.revision_id DESC"
    )
    .select_as()
    .await
}

#[derive(db::FromRow)]
pub(crate) struct Download {
    pub plugin_key: String,
    pub size: i64,
    pub sha256: String,
}

pub(crate) async fn download(user: &User, revision: u64, driver: &str) -> laravel::Result<Option<Download>> {
    let owner = user.id;
    let private = user.can_publish_private();
    if revision > i64::MAX as u64 || !crate::release::DRIVERS.contains(&driver) {
        return Ok(None);
    }
    db::query!(
        "SELECT p.plugin_key,f.size,f.sha256 FROM restricted_plugins p
        JOIN revision_variants f ON f.revision_id=p.revision_id
        WHERE p.owner_id={owner} AND (p.access='paid' OR {private})
        AND p.revision_id={revision} AND f.driver={driver}"
    )
    .select_one_as()
    .await
}

pub(crate) async fn set_listing(owner: u64, plugin: u64, listed: bool) -> laravel::Result<()> {
    let changed = db::query!(
        "UPDATE plugins p SET listed={listed},updated_at=CURRENT_TIMESTAMP
        FROM paid_publishers u WHERE p.owner_id={owner} AND u.id=p.owner_id
        AND p.id={plugin} AND p.access='paid' AND p.restricted_revision_id IS NOT NULL"
    )
    .update()
    .await?;
    laravel::abort_unless(changed == 1, 404)?;
    Ok(())
}
