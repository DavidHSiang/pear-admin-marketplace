use crate::release::{self, Catalog, Download, Plugin};
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::PathBuf};

pub(crate) struct Upload {
    pub driver: String,
    pub path: PathBuf,
    pub size: i64,
    pub sha256: String,
}

fn issue(field: &str, reason: &str) -> Value {
    json!({"field":field,"reason":reason.chars().filter(|c|!c.is_control()).take(360).collect::<String>()})
}

fn manifest_issues(expected: &Plugin, actual: &Plugin) -> Vec<Value> {
    [
        ("id", expected.id == actual.id),
        ("name", expected.name == actual.name),
        ("version", expected.version == actual.version),
        ("category", expected.category == actual.category),
        ("required", expected.required == actual.required),
        ("optional", expected.optional == actual.optional),
        ("default_enabled", expected.default_enabled == actual.default_enabled),
    ]
    .into_iter()
    .filter(|(_, ok)| !*ok)
    .map(|(field, _)| issue(field, "plugin.toml 与本次修订的资料不一致"))
    .collect()
}

#[derive(Debug)]
pub(crate) struct Inspected {
    pub bytes: Vec<u8>,
    preview: Option<ThemePreview>,
}

impl Inspected {
    pub(crate) fn theme_target(&self) -> Option<&str> {
        self.preview.as_ref().map(|preview| preview.target.as_str())
    }
}

#[derive(Debug)]
struct ThemePreview {
    target: String,
    sha256: String,
    author: String,
    png: Vec<u8>,
}

pub(crate) fn inspect_upload(expected: &Plugin, upload: &Upload) -> std::io::Result<Result<Inspected, Vec<Value>>> {
    let meta = upload.path.symlink_metadata()?;
    if !meta.is_file() || !(1..=release::MAX_PACKAGE as i64).contains(&upload.size) || meta.len() != upload.size as u64
    {
        return Ok(Err(vec![issue("size", "文件大小与上传记录不一致")]));
    }
    let mut bytes = Vec::with_capacity(upload.size as usize);
    File::open(&upload.path)?
        .take(upload.size as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() != upload.size as usize || release::sha256(&bytes) != upload.sha256 {
        return Ok(Err(vec![issue("sha256", "文件摘要与上传记录不一致")]));
    }
    if upload.driver == "universal" {
        let theme = match crate::theme_package::parse(&bytes) {
            Ok(package) => package,
            Err(reason) => return Ok(Err(vec![issue("package", &reason.to_string())])),
        };
        for (field, matches) in [
            ("id", theme.id == expected.id),
            ("name", theme.name == expected.name),
            ("version", theme.version == expected.version),
            ("description", theme.description == expected.description),
        ] {
            if !matches {
                return Ok(Err(vec![issue(field, "主题清单与本次修订不一致")]));
            }
        }
        return Ok(Ok(Inspected {
            bytes,
            preview: Some(ThemePreview {
                sha256: upload.sha256.clone(),
                target: theme.target,
                author: theme.author,
                png: theme.preview,
            }),
        }));
    }
    let actual = match release::inspect_plugin(&bytes) {
        Ok(plugin) => plugin,
        Err(message) => return Ok(Err(vec![issue("package", &message)])),
    };
    let errors = manifest_issues(expected, &actual);
    if errors.is_empty() {
        Ok(Ok(Inspected { bytes, preview: None }))
    } else {
        Ok(Err(errors))
    }
}

pub(crate) fn candidate(catalog: &str, plugin: Plugin, uploads: &[Upload]) -> Result<Vec<u8>, String> {
    let bytes = candidate_bytes(catalog, plugin, uploads)?;
    release::validate_catalog(&bytes)?;
    Ok(bytes)
}

fn add_download(plugin: &mut Plugin, driver: &str, size: i64, sha256: &str) {
    plugin.downloads.insert(
        driver.to_owned(),
        Download {
            file: format!("packages/{driver}/{}-{sha256}.zip", plugin.id),
            size: size as usize,
            sha256: sha256.to_owned(),
        },
    );
}

pub(crate) fn candidate_bytes(catalog: &str, mut plugin: Plugin, uploads: &[Upload]) -> Result<Vec<u8>, String> {
    plugin.downloads.clear();
    let Catalog {
        format,
        mut plugins,
        connector,
    } = release::validate_catalog(catalog.as_bytes())?;
    for variant in uploads {
        add_download(&mut plugin, &variant.driver, variant.size, &variant.sha256);
    }
    if let Some(old) = plugins.iter_mut().find(|p| p.id == plugin.id) {
        *old = plugin;
    } else {
        plugins.push(plugin);
    }
    serde_json::to_vec(&Catalog {
        format,
        plugins,
        connector,
    })
    .map_err(|_| "无法编码候选目录".into())
}

pub(crate) async fn private_dependencies(
    tx: &mut db::Transaction<'_>,
    owner: u64,
    replacing: &str,
) -> laravel::Result<Vec<Plugin>> {
    // The view selects the owner's active, published revision, never an edited draft.
    let rows = db::query!(
        tx,
        "SELECT r.metadata,p.version,f.driver,f.size,f.sha256
         FROM restricted_plugins p JOIN plugins x ON x.plugin_key=p.plugin_key
         JOIN plugin_revisions r ON r.id=p.revision_id
         JOIN revision_variants f ON f.revision_id=p.revision_id
         JOIN users u ON u.id=p.owner_id
         WHERE p.access='private' AND x.kind='plugin' AND p.owner_id={owner} AND p.plugin_key<>{replacing}
         AND u.role='official' AND u.email_verified_at IS NOT NULL
         AND NOT EXISTS (SELECT FROM disabled_hashes h WHERE h.sha256=lower(f.sha256))"
    )
    .select_as::<(db::Json<Metadata>, String, String, i64, String)>()
    .await?;
    let mut plugins = std::collections::BTreeMap::new();
    for (meta, version, driver, size, sha) in rows {
        let plugin = plugins.entry(meta.id.clone()).or_insert_with(|| frozen(&meta, version));
        add_download(plugin, &driver, size, &sha);
    }
    Ok(plugins.into_values().collect())
}

fn validate(
    catalog: &str,
    plugin: Plugin,
    uploads: Vec<Upload>,
    digest_matches: bool,
    theme: bool,
    private: &[Plugin],
) -> std::io::Result<(Value, Option<ThemePreview>)> {
    let mut preview = None;
    let mut issues = Vec::new();
    let mut reports = Vec::new();
    let mut valid = true;
    for upload in &uploads {
        let errors = if (upload.driver == "universal") != theme {
            vec![issue("driver", "插件类型与包不匹配")]
        } else {
            match inspect_upload(&plugin, upload)? {
                Ok(checked) => {
                    preview = checked.preview;
                    Vec::new()
                }
                Err(errors) => errors,
            }
        };
        valid &= errors.is_empty();
        reports.push(json!({"driver":upload.driver,"ok":errors.is_empty(),"issues":errors}));
    }
    if !digest_matches {
        issues.push(issue("variant_set_sha256", "驱动包集合已改变，请重新提交修订"));
    }
    if theme {
        if uploads.len() != 1 {
            issues.push(issue("driver", "主题必须有且仅有一个通用包"));
        }
    } else if let Err(reason) = candidate_bytes(catalog, plugin, &uploads)
        .and_then(|bytes| release::validate_catalog_with_private(&bytes, private))
    {
        issues.push(issue("catalog", &reason));
    }
    Ok((
        json!({"ok":valid && issues.is_empty(),"variants":reports,"issues":issues}),
        preview,
    ))
}

use crate::models::{
    revision::{self, Metadata, PluginRevision, RevisionVariant},
    snapshot,
};
use laravel::{
    Error, db,
    queue::{Queueable, job},
};
use tokio::sync::Semaphore;

static VALIDATIONS: Semaphore = Semaphore::const_new(2);

#[derive(Queueable)]
pub struct ValidateRevision {
    pub revision_id: u64,
    pub variant_set_sha256: String,
    pub dispatch_generation: i32,
}

pub(crate) fn frozen(meta: &Metadata, version: String) -> Plugin {
    Plugin {
        id: meta.id.clone(),
        name: meta.name.clone(),
        description: meta.description.clone(),
        category: meta.category.clone(),
        default_enabled: meta.default_enabled,
        required: meta.required.clone(),
        optional: meta.optional.clone(),
        version,
        downloads: Default::default(),
    }
}

pub(crate) fn files(variants: &[RevisionVariant]) -> laravel::Result<Vec<Upload>> {
    variants
        .iter()
        .map(|v| {
            Ok(Upload {
                driver: v.driver.clone(),
                path: revision::quarantine_path(&v.private_key)?,
                sha256: v.sha256.clone(),
                size: v.size,
            })
        })
        .collect()
}

#[job(tries=3,backoff=[10.seconds(),1.minutes()],timeout=2.minutes())]
impl ValidateRevision {
    async fn handle(self) -> laravel::Result<()> {
        let id = self.revision_id;
        let Some(rev) = db::query!(
            "SELECT r.* FROM plugin_revisions r JOIN plugin_versions v ON r.version_id=v.id
             WHERE r.id={id} AND v.head_revision_id=r.id AND v.published_revision_id IS NULL AND r.state='pending'"
        )
        .select_one_as::<PluginRevision>()
        .await?
        else {
            return Ok(());
        };
        if rev.variant_set_sha256 != self.variant_set_sha256 || rev.dispatch_generation != self.dispatch_generation {
            return Ok(());
        }
        let version_id = rev.version_id;
        let owner = rev.author_id;
        let (version, is_private) = db::query!(
            "SELECT v.version, p.owner_id={owner} AND p.access='private' AND p.kind='plugin'
             FROM plugin_versions v JOIN plugins p ON p.id=v.plugin_id WHERE v.id={version_id}"
        )
        .select_one_as::<(String, bool)>()
        .await?
        .ok_or_else(|| Error::msg("版本不存在"))?;
        let variants = revision::variants(id).await?;
        let digest_matches = revision::variant_set_sha256(&variants) == self.variant_set_sha256;
        let uploads = files(&variants)?;
        let current = snapshot::current()
            .await?
            .ok_or_else(|| Error::msg("市场尚未激活目录"))?;
        let plugin = frozen(&rev.metadata, version);
        let private = if is_private {
            db::transaction(async |tx| private_dependencies(tx, owner, &plugin.id).await).await?
        } else {
            Vec::new()
        };
        let snapshot_id = current.id;
        let permit = VALIDATIONS.acquire().await?;
        let theme = rev.metadata.is_theme();
        let (report, preview) = tokio::task::spawn_blocking(move || {
            let _lease = permit;
            validate(&current.catalog, plugin, uploads, digest_matches, theme, &private)
        })
        .await??;
        let state = if report["ok"] == true { "ready" } else { "invalid" };
        finish(&self, state, Some(snapshot_id), report, preview).await
    }

    async fn failed(self, _error: &laravel::Error) -> laravel::Result<()> {
        finish(&self, "interrupted", None, interruption(), None).await
    }
}

fn interruption() -> Value {
    json!({"ok":false,"issues":[issue("worker","校验服务暂不可用，请稍后重试")],"variants":[]})
}

async fn lock_head(tx: &mut db::Transaction<'_>, id: u64) -> laravel::Result<bool> {
    Ok(db::query!(
        tx,
        "SELECT v.id FROM plugin_versions v JOIN plugin_revisions r ON r.version_id=v.id
         WHERE r.id={id} AND v.head_revision_id=r.id AND v.published_revision_id IS NULL FOR UPDATE OF v"
    )
    .scalar::<u64>()
    .await?
    .is_some())
}

async fn finish(
    job: &ValidateRevision,
    state: &str,
    snapshot_id: Option<u64>,
    report: Value,
    preview: Option<ThemePreview>,
) -> laravel::Result<()> {
    let id = job.revision_id;
    let hash = &job.variant_set_sha256;
    let generation = job.dispatch_generation;
    let payload = report.to_string();
    let target = preview.as_ref().filter(|_| state == "ready").map(|p| p.target.clone());
    db::transaction(async |tx| {
        if lock_head(tx, id).await? {
            let changed = db::query!(
                tx,
                "UPDATE plugin_revisions SET state={state}, target={target}, validation_snapshot_id={snapshot_id},
                validation_report=CAST({payload} AS JSONB), next_dispatch_at=NULL
             WHERE id={id} AND state='pending' AND dispatch_generation={generation} AND variant_set_sha256={hash}"
            )
            .update()
            .await?;
            if changed == 1
                && state == "ready"
                && let Some(ThemePreview {
                    sha256, author, png, ..
                }) = preview
            {
                db::query!(
                    tx,
                    "INSERT INTO theme_previews(revision_id,sha256,author,png)
                    VALUES ({id},{sha256},{author},{png})"
                )
                .statement()
                .await?;
            }
        }
        Ok(())
    })
    .await
}

async fn claim(id: u64) -> laravel::Result<Option<ValidateRevision>> {
    db::transaction(async |tx| {
        if !lock_head(tx, id).await? {
            return Ok(None);
        }
        let now = laravel::now().timestamp();
        let Some(rev) = db::query!(
            tx,
            "SELECT * FROM plugin_revisions WHERE id={id} AND state='pending' AND next_dispatch_at<={now} FOR UPDATE"
        )
        .select_one_as::<PluginRevision>()
        .await?
        else {
            return Ok(None);
        };
        if rev.redispatch_rounds >= 2 {
            let payload = interruption().to_string();
            db::query!(
                tx,
                "UPDATE plugin_revisions SET state='interrupted', validation_report=CAST({payload} AS JSONB),
                 next_dispatch_at=NULL WHERE id={id}"
            )
            .update()
            .await?;
            return Ok(None);
        }
        let next = revision::next_dispatch_at();
        let generation = rev.dispatch_generation + 1;
        db::query!(
            tx,
            "UPDATE plugin_revisions SET next_dispatch_at={next},dispatch_generation={generation},
             redispatch_rounds=redispatch_rounds+1 WHERE id={id}"
        )
        .update()
        .await?;
        Ok(Some(ValidateRevision {
            revision_id: id,
            dispatch_generation: generation,
            variant_set_sha256: rev.variant_set_sha256,
        }))
    })
    .await
}

pub async fn redispatch() -> laravel::Result<usize> {
    let now = laravel::now().timestamp();
    let ids = db::query!(
        "SELECT r.id FROM plugin_revisions r JOIN plugin_versions v ON v.head_revision_id=r.id
         WHERE r.state='pending' AND r.next_dispatch_at<={now} AND v.published_revision_id IS NULL
         ORDER BY r.next_dispatch_at, r.id LIMIT 32"
    )
    .select_as::<u64>()
    .await?;
    let mut count = 0;
    for id in ids {
        if let Some(job) = claim(id).await? {
            if job.dispatch().await.is_ok() {
                count += 1;
            } else {
                tracing::warn!(revision_id = id, "补派失败，已保留下次检查时间");
            }
        }
    }
    Ok(count)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_compares_all_frozen_manifest_fields_and_never_exposes_sources() {
        let mut actual = Plugin {
            id: "orchard".into(),
            name: "果园".into(),
            version: "0.1.0".into(),
            category: "example".into(),
            description: String::new(),
            default_enabled: false,
            required: vec!["dict".into(), "mail".into()],
            optional: vec![],
            downloads: Default::default(),
        };
        let mut expected = actual.clone();
        assert!(manifest_issues(&expected, &actual).is_empty());
        expected.name = "私人草稿".into();
        actual.required.reverse();
        expected.version = "0.2.0".into();
        let issues = manifest_issues(&expected, &actual);
        assert_eq!(
            issues.iter().map(|i| i["field"].as_str().unwrap()).collect::<Vec<_>>(),
            ["name", "version", "required"]
        );
        assert!(!serde_json::to_string(&issues).unwrap().contains("私人草稿"));
    }
}

#[cfg(test)]
mod checks;
