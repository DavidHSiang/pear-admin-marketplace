use super::{User, snapshot, themes};
use laravel::{db, validation::invalid};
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
         WHERE p.access='paid' AND p.listed AND EXISTS(SELECT FROM plugins x WHERE x.plugin_key=p.plugin_key AND x.kind='plugin') AND ({key}::text IS NULL OR plugin_key={key})
         ORDER BY p.revision_id DESC"
    )
    .select_as()
    .await
}

#[derive(Serialize, db::FromRow)]
pub(crate) struct LibraryItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    kind: String,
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
        "SELECT x.kind,r.target,p.plugin_key,p.name,p.version,p.access,p.price_cents,p.revision_id,
            (SELECT jsonb_agg(jsonb_build_object('driver',driver,'size',size,'sha256',sha256) ORDER BY driver)
             FROM revision_variants WHERE revision_id=p.revision_id) AS downloads
         FROM restricted_plugins p JOIN plugins x ON x.plugin_key=p.plugin_key
         JOIN plugin_revisions r ON r.id=p.revision_id WHERE p.owner_id={owner} AND (p.access='paid' OR {private})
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
    if revision > i64::MAX as u64 || (driver != "universal" && !crate::release::DRIVERS.contains(&driver)) {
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
    db::transaction(async |tx| {
        if listed {
            snapshot::lock_current(tx).await?;
        }
        let changed = db::query!(
            tx,
            "UPDATE plugins p SET listed={listed},updated_at=CURRENT_TIMESTAMP
        WHERE p.owner_id={owner} AND p.id={plugin} AND p.restricted_revision_id IS NOT NULL
        AND ((p.access='paid' AND EXISTS(SELECT FROM paid_publishers u WHERE u.id=p.owner_id))
         OR (p.kind='theme' AND p.access='free'))
        RETURNING p.kind,p.access,p.plugin_key,p.restricted_revision_id"
        )
        .select_one_as::<(String, String, String, u64)>()
        .await?;
        let Some((kind, access, key, id)) = changed else {
            return Err(laravel::abort(404));
        };
        if listed && kind == "theme" {
            let sha = db::query!(tx, "SELECT sha256 FROM theme_previews WHERE revision_id={id}")
                .scalar::<String>()
                .await?
                .ok_or_else(|| laravel::abort(404))?;
            if !themes::eligible(tx, id, &key, &sha).await? {
                invalid!(listed=>"该主题已被运营停发，请提交新版本。");
            }
            if access == "free" {
                themes::ensure_capacity(tx).await?;
            }
        }
        Ok(())
    })
    .await
}
