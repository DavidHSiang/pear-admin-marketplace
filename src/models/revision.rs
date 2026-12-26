use std::{collections::BTreeMap, path::PathBuf};

use laravel::{Error, db, model::model, prelude::*, time::Timestamp, validation::invalid};
use serde::{Deserialize, Serialize};

use crate::{
    models::{Plugin, PluginPolicy, User, snapshot},
    release,
};

#[model]
pub struct PluginVersion {
    pub id: u64,
    pub plugin_id: u64,
    pub version: String,
    pub head_revision_id: Option<u64>,
    pub published_revision_id: Option<u64>,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Metadata {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub default_enabled: bool,
}

#[model]
pub struct PluginRevision {
    pub id: u64,
    pub version_id: u64,
    pub revision_no: i32,
    pub parent_revision_id: Option<u64>,
    pub author_id: u64,
    pub metadata: db::Json<Metadata>,
    pub changelog: String,
    pub state: String,
    pub variant_set_sha256: String,
    pub validation_snapshot_id: Option<u64>,
    pub validation_report: Option<db::Json<serde_json::Value>>,
    pub submitted_by: Option<u64>,
    pub submitted_at: Option<Timestamp>,
    pub return_reason: Option<String>,
    #[serde(skip)]
    pub dispatch_generation: i32,
    #[serde(skip)]
    pub redispatch_rounds: i32,
    #[serde(skip)]
    pub next_dispatch_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

#[model]
pub struct RevisionVariant {
    #[serde(skip)]
    pub id: u64,
    #[serde(skip)]
    pub revision_id: u64,
    pub driver: String,
    #[serde(skip)]
    pub private_key: String,
    pub size: i64,
    pub sha256: String,
    pub notes: String,
}

#[derive(Serialize)]
pub struct VersionHistory {
    pub id: u64,
    pub version: String,
    pub head_revision_id: Option<u64>,
    pub published_revision_id: Option<u64>,
    pub revisions: Vec<RevisionHistory>,
}

#[derive(Serialize)]
pub struct RevisionHistory {
    #[serde(flatten)]
    pub revision: PluginRevision,
    pub variants: Vec<RevisionVariant>,
}

pub async fn history(plugin_id: u64) -> laravel::Result<Vec<VersionHistory>> {
    let versions = PluginVersion::query()
        .filter(PluginVersion::plugin_id.eq(plugin_id))
        .order_by(PluginVersion::id.desc())
        .get()
        .await?;
    let revisions = db::query!(
        "SELECT r.* FROM plugin_revisions r JOIN plugin_versions v ON v.id=r.version_id
         WHERE v.plugin_id={plugin_id} ORDER BY r.revision_no DESC"
    )
    .select_as::<PluginRevision>()
    .await?;
    let variants = db::query!(
        "SELECT a.* FROM revision_variants a JOIN plugin_revisions r ON r.id=a.revision_id
         JOIN plugin_versions v ON v.id=r.version_id WHERE v.plugin_id={plugin_id} ORDER BY a.driver"
    )
    .select_as::<RevisionVariant>()
    .await?;
    let mut by_revision = BTreeMap::<_, Vec<_>>::new();
    for variant in variants {
        by_revision.entry(variant.revision_id).or_default().push(variant);
    }
    let mut by_version = BTreeMap::<_, Vec<_>>::new();
    for revision in revisions {
        by_version
            .entry(revision.version_id)
            .or_default()
            .push(RevisionHistory {
                variants: by_revision.remove(&revision.id).unwrap_or_default(),
                revision,
            });
    }
    Ok(versions
        .into_iter()
        .map(|version| VersionHistory {
            id: version.id,
            version: version.version,
            head_revision_id: version.head_revision_id,
            published_revision_id: version.published_revision_id,
            revisions: by_version.remove(&version.id).unwrap_or_default(),
        })
        .collect())
}

pub async fn variants(revision_id: u64) -> laravel::Result<Vec<RevisionVariant>> {
    RevisionVariant::query()
        .filter(RevisionVariant::revision_id.eq(revision_id))
        .order_by(RevisionVariant::driver.asc())
        .get()
        .await
}

pub fn variant_set_sha256(variants: &[RevisionVariant]) -> String {
    let mut entries: Vec<_> = variants.iter().map(|v| (&v.driver, v.size, &v.sha256)).collect();
    digest_entries(&mut entries)
}

fn digest_entries(entries: &mut [(&String, i64, &String)]) -> String {
    entries.sort_unstable();
    release::sha256(&serde_json::to_vec(&entries).expect("驱动、大小和摘要可序列化为 JSON"))
}

pub fn next_dispatch_at() -> Timestamp {
    laravel::now().timestamp().plus(10.minutes())
}

pub fn quarantine_path(key: &str) -> laravel::Result<PathBuf> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Error::msg("私有附件标识无效"));
    }
    let root = snapshot::storage_root();
    let dir = root.join("quarantine");
    let path = dir.join(key);
    if root.as_os_str().is_empty() || root.is_symlink() || dir.is_symlink() || path.is_symlink() {
        return Err(Error::msg("私有附件路径无效"));
    }
    if dir.try_exists()? {
        let canonical = dir.canonicalize()?;
        let cwd = std::env::current_dir()?;
        if canonical.starts_with(cwd.join("public")) || canonical.starts_with(cwd.join("storage/app/public")) {
            return Err(Error::msg("请将 MARKET_STORAGE 设置在公开目录外"));
        }
    }
    Ok(path)
}

impl From<&Plugin> for Metadata {
    fn from(plugin: &Plugin) -> Self {
        Self {
            id: plugin.plugin_key.clone(),
            name: plugin.name.clone(),
            category: plugin.category.clone(),
            description: plugin.description.clone(),
            required: plugin.required.0.clone(),
            optional: plugin.optional.0.clone(),
            default_enabled: plugin.default_enabled,
        }
    }
}

pub(crate) async fn owned_plugin(user: &User, plugin_id: u64) -> laravel::Result<Plugin> {
    let plugin = Plugin::owned_by(user, plugin_id).await?;
    user.authorize(PluginPolicy::update, &plugin).await?;
    Ok(plugin)
}

pub(crate) async fn new_version(user: &User, plugin_id: u64, version: &str, changelog: &str) -> laravel::Result<()> {
    db::transaction(async |tx| {
        let plugin = owned_plugin(user, plugin_id).await?;
        let Some(version_id) = db::query!(
            tx,
            "INSERT INTO plugin_versions(plugin_id,version) VALUES ({plugin_id},{version})
            ON CONFLICT(plugin_id,version) DO NOTHING RETURNING id"
        )
        .scalar::<u64>()
        .await?
        else {
            invalid!(version => "这个版本已存在，请选择已有版本或更改版本号。");
        };
        let author = user.id;
        let metadata = db::Json(Metadata::from(&plugin));
        let digest = variant_set_sha256(&[]);
        let draft = db::query!(
            tx,
            "INSERT INTO plugin_revisions(version_id,revision_no,author_id,metadata,changelog,state,variant_set_sha256)
            VALUES ({version_id},1,{author},{metadata},{changelog},'draft',{digest}) RETURNING id"
        )
        .scalar::<u64>()
        .await?
        .ok_or_else(|| Error::msg("未能创建草稿"))?;
        let changed = db::query!(
            tx,
            "UPDATE plugin_versions SET head_revision_id={draft} WHERE id={version_id} AND head_revision_id IS NULL"
        )
        .update()
        .await?;
        if changed != 1 {
            return Err(Error::msg("未能登记草稿"));
        }
        Ok(())
    })
    .await
}

async fn locked_head(
    user: &User,
    plugin_id: u64,
    version_id: u64,
    revision_id: u64,
) -> laravel::Result<(Plugin, PluginRevision)> {
    let version =
        db::query!("SELECT * FROM plugin_versions WHERE id={version_id} AND plugin_id={plugin_id} FOR UPDATE")
            .select_one_as::<PluginVersion>()
            .await?
            .or_abort(404)?;
    let revision =
        db::query!("SELECT * FROM plugin_revisions WHERE id={revision_id} AND version_id={version_id} FOR UPDATE")
            .select_one_as::<PluginRevision>()
            .await?
            .or_abort(404)?;
    let plugin = owned_plugin(user, plugin_id).await?;
    if version.published_revision_id.is_some() || version.head_revision_id != Some(revision_id) {
        invalid!(revision_id => "当前修订已变更或已发布，请刷新后核对。");
    }
    Ok((plugin, revision))
}

pub(crate) async fn ensure_editable(user: &User, plugin_id: u64, version_id: u64) -> laravel::Result<PluginVersion> {
    owned_plugin(user, plugin_id).await?;
    PluginVersion::query()
        .filter(PluginVersion::id.eq(version_id) & PluginVersion::plugin_id.eq(plugin_id))
        .first_or_fail()
        .await
}

#[derive(db::FromRow)]
pub(crate) struct UploadedVariant {
    pub driver: String,
    pub private_key: String,
    pub size: i64,
    pub sha256: String,
    pub notes: String,
}

pub(crate) async fn append(
    user: &User,
    plugin_id: u64,
    version_id: u64,
    revision_id: u64,
    changelog: &str,
    keep: &[&str],
    upload: Option<&UploadedVariant>,
) -> laravel::Result<PluginRevision> {
    db::transaction(async |tx| {
        let (plugin, current) = locked_head(user, plugin_id, version_id, revision_id).await?;
        if matches!(current.state.as_str(), "submitted" | "published" | "superseded") {
            invalid!(revision_id => "本修订已锁定，请刷新后核对。");
        }
        let mut retained = db::query!(tx,
            "SELECT driver,private_key,size,sha256,notes FROM revision_variants WHERE revision_id={revision_id}"
        ).select_as::<UploadedVariant>().await?;
        retained.retain(|file| keep.contains(&file.driver.as_str()));
        if retained.len() != keep.len() || upload.is_some_and(|file| keep.contains(&file.driver.as_str())) {
            invalid!(keep => "只能保留当前修订中已有的包，不能重复保留或同时替换同一个驱动。");
        }
        let files: Vec<_> = retained.iter().chain(upload).collect();
        let (state, generation, deadline) = if files.is_empty() {
            ("draft",0_i32,None)
        } else {
            ("pending",1_i32,Some(next_dispatch_at()))
        };
        let author = user.id;
        let metadata = db::Json(Metadata::from(&plugin));
        let mut entries: Vec<_> = files.iter().map(|file| (&file.driver, file.size, &file.sha256)).collect();
        let digest = digest_entries(&mut entries);
        let number = current.revision_no + 1;

        let next = db::query!(
            tx,
            "INSERT INTO plugin_revisions(version_id,revision_no,parent_revision_id,author_id,metadata,changelog,
                state,variant_set_sha256,dispatch_generation,next_dispatch_at)
            VALUES ({version_id},{number},{revision_id},{author},{metadata},{changelog},{state},{digest},{generation},{deadline})
            RETURNING *"
        )
        .insert_returning_as::<PluginRevision>()
        .await?
        .ok_or_else(|| Error::msg("未能登记修订"))?;
        let next_id = next.id;
        for file in files {
            let UploadedVariant {
                driver,
                private_key,
                size,
                sha256,
                notes,
                ..
            } = file;
            let size = *size;
            db::query!(
                tx,
                "INSERT INTO revision_variants(revision_id,driver,private_key,size,sha256,notes)
                 VALUES ({next_id},{driver},{private_key},{size},{sha256},{notes})"
            )
            .insert()
            .await?;
        }
        db::query!(
            tx,
            "UPDATE plugin_revisions SET state='superseded', next_dispatch_at=NULL
             WHERE id={revision_id} AND state IN ('draft','pending','ready','interrupted')"
        )
        .update()
        .await?;
        let changed = db::query!(
            tx,
            "UPDATE plugin_versions SET head_revision_id={next_id} WHERE id={version_id}
             AND head_revision_id={revision_id} AND published_revision_id IS NULL"
        )
        .update()
        .await?;
        if changed != 1 {
            invalid!(revision_id => "修订已变更，请刷新后核对。");
        }
        Ok(next)
    })
    .await
}
