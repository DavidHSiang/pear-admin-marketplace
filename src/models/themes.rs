use super::{User, review, revision::RevisionVariant, withdrawal};
use laravel::{
    db::{self, Transaction},
    prelude::*,
    validation::invalid,
};
use serde::Serialize;

pub(crate) const TARGETS: [&str; 3] = ["admin", "frontend", "both"];

pub(crate) fn path(key: &str, sha: &str) -> String {
    format!("themes/{key}-{sha}.zip")
}

pub(crate) async fn eligible(tx: &mut Transaction<'_>, revision: u64, key: &str, sha: &str) -> laravel::Result<bool> {
    if !withdrawal::file_allowed(tx, &path(key, sha), sha).await? {
        return Ok(false);
    }
    Ok(db::query!(
        tx,
        "SELECT revision_id FROM theme_previews WHERE revision_id={revision} AND sha256={sha} FOR SHARE"
    )
    .scalar::<u64>()
    .await?
    .is_some())
}

pub(crate) async fn publish(
    tx: &mut Transaction<'_>,
    item: &review::Item,
    plugin: u64,
    variant: &RevisionVariant,
) -> laravel::Result<bool> {
    let id = item.id;
    let sha = &variant.sha256;
    let key = &item.plugin_key;
    if !eligible(tx, id, key, sha).await? {
        return Ok(false);
    }
    if item.access == "free" {
        let file = path(key, sha);
        let size = variant.size;
        let version = &item.version;
        let Some(package) = db::query!(
            tx,
            "INSERT INTO packages(path,sha256,size) VALUES({file},{sha},{size})
            ON CONFLICT(path) DO NOTHING RETURNING id"
        )
        .scalar::<u64>()
        .await?
        else {
            return Ok(false);
        };
        db::query!(
            tx,
            "INSERT INTO package_identities(package_id,plugin_key,version,driver,revision_id)
            VALUES({package},{key},{version},'universal',{id})"
        )
        .statement()
        .await?;
    }
    db::query!(tx, "UPDATE plugins SET restricted_revision_id={id} WHERE id={plugin}")
        .update()
        .await?;
    if item.access == "free" {
        ensure_capacity(tx).await?;
    }
    Ok(true)
}

#[derive(Serialize, db::FromRow)]
pub(crate) struct Theme {
    id: String,
    name: String,
    description: String,
    author: String,
    version: String,
    api: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    price_cents: Option<i64>,
}

pub(crate) async fn catalog(include_paid: bool) -> laravel::Result<Vec<Theme>> {
    db::transaction(async |tx| {
        withdrawal::verify(tx).await?;
        entries(tx, include_paid).await
    })
    .await
}

pub(crate) async fn directory(legacy: bool) -> laravel::Result<String> {
    let mut themes = catalog(false).await?;
    if legacy {
        // Older clients reject unknown fields and cannot install packages with frontend declarations.
        themes.retain(|theme| theme.target.as_deref() == Some("admin"));
        for theme in &mut themes {
            theme.target = None;
        }
    }
    let format = if legacy { 1 } else { 2 };
    Ok(serde_json::json!({"format":format,"themes":themes}).to_string())
}

// The legacy catalog is a strict subset, so bounding the complete directory covers both.
pub(crate) async fn ensure_capacity(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let themes = entries(tx, false).await?;
    if themes.len() > 256 || serde_json::to_vec(&serde_json::json!({"format":2,"themes":themes}))?.len() > 1024 * 1024 {
        invalid!(preview=>"公开主题目录已达到 256 款或 1 MiB 上限。");
    }
    Ok(())
}

async fn entries(tx: &mut Transaction<'_>, include_paid: bool) -> laravel::Result<Vec<Theme>> {
    db::query!(
        tx,
        "SELECT t.id,name,description,author,version,1 AS api,r.target,stem || '.png' AS preview,
            CASE WHEN access='free' THEN stem || '.zip' END AS file,
            CASE WHEN access='free' THEN sha256 END AS sha256,
            CASE WHEN access='free' THEN size END AS size,
            CASE WHEN access='paid' THEN price_cents END AS price_cents
            FROM published_themes t JOIN plugin_revisions r ON r.id=t.revision_id
            WHERE r.target IS NOT NULL AND (access='free' OR {include_paid}) ORDER BY t.revision_id DESC"
    )
    .select_as()
    .await
}

pub(crate) async fn current_package(tx: &mut Transaction<'_>, package: u64) -> laravel::Result<bool> {
    Ok(db::query!(
        tx,
        "SELECT t.revision_id FROM published_themes t
        JOIN package_identities i ON i.revision_id=t.revision_id
        JOIN packages p ON p.id=i.package_id AND p.path=t.stem||'.zip' AND p.sha256=t.sha256 AND p.size=t.size
        WHERE p.id={package} AND t.access='free' AND i.driver='universal'"
    )
    .scalar::<u64>()
    .await?
    .is_some())
}

pub(crate) async fn published_preview(path: &str) -> laravel::Result<Option<Vec<u8>>> {
    db::transaction(async |tx| {
        withdrawal::verify(tx).await?;
        db::query!(
            tx,
            "SELECT a.png FROM published_themes t JOIN theme_previews a ON t.revision_id=a.revision_id
            WHERE t.stem||'.png'={path}"
        )
        .scalar()
        .await
    })
    .await
}

pub(crate) async fn draft_preview(user: &User, id: u64) -> laravel::Result<Vec<u8>> {
    laravel::abort_unless(id <= i64::MAX as u64, 404)?;
    let owner = user.id;
    let private = user.can_publish_private();
    let owned = db::query!(
        "SELECT EXISTS(SELECT FROM plugins p JOIN plugin_versions v ON p.id=v.plugin_id
        JOIN plugin_revisions r ON r.version_id=v.id WHERE p.kind='theme' AND r.id={id} AND p.owner_id={owner}
        AND (p.access<>'private' OR {private}))"
    )
    .scalar::<bool>()
    .await?;
    if owned != Some(true) {
        laravel::abort_unless(user.is_reviewer(), 404)?;
        review::submission(user, id).await?;
    }
    db::query!("SELECT png FROM theme_previews WHERE revision_id={id}")
        .scalar()
        .await?
        .or_abort(404)
}
