use std::{fs::File, io::Read};

use laravel::{db, task};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use super::{
    review::Item,
    revision::{self, RevisionHistory},
    snapshot, themes,
};
use crate::{jobs, release};

static PREFLIGHTS: Semaphore = Semaphore::const_new(2);

#[derive(db::FromRow)]
struct Active {
    id: u64,
    generation: u64,
    catalog_sha256: String,
    catalog: String,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    generation: u64,
    catalog_sha256: Option<String>,
    count: usize,
    bytes: usize,
    issues: Vec<String>,
}

struct Candidate {
    catalog: String,
    count: usize,
}

async fn active() -> laravel::Result<Option<Active>> {
    db::query!(
        "SELECT s.id,c.generation,s.catalog_sha256,s.catalog FROM current_snapshot c
        JOIN snapshots s ON s.id=c.snapshot_id WHERE c.id=1"
    )
    .select_one_as()
    .await
}

pub(crate) async fn preview(
    item: &Item,
    submission: &RevisionHistory,
) -> laravel::Result<(Option<release::Plugin>, Preview)> {
    let active = active().await?;
    let current = if item.access == "free" && item.kind != "theme" {
        active
            .as_ref()
            .and_then(|s| release::validate_catalog(s.catalog.as_bytes()).ok())
            .and_then(|c| c.plugins.into_iter().find(|plugin| plugin.id == item.plugin_key))
    } else {
        restricted_current(item).await?
    };
    let generation = active.as_ref().map_or(0, |s| s.generation);
    let result = match active {
        Some(base) => prepare(&base, item, submission, None).await,
        None => Err("尚无已激活目录。".into()),
    };
    let preview = match result {
        Ok(candidate) => Preview {
            generation,
            catalog_sha256: Some(preview_digest(item, candidate.catalog.as_bytes())),
            count: candidate.count,
            bytes: candidate.catalog.len(),
            issues: Vec::new(),
        },
        Err(reason) => Preview {
            generation,
            catalog_sha256: None,
            count: 0,
            bytes: 0,
            issues: vec![reason],
        },
    };
    Ok((current, preview))
}

async fn restricted_current(item: &Item) -> laravel::Result<Option<release::Plugin>> {
    let Some(id) = item.restricted_revision_id else {
        return Ok(None);
    };
    let key = &item.plugin_key;
    let (metadata, version) = db::query!(
        "SELECT r.metadata,v.version FROM plugin_revisions r
         JOIN plugin_versions v ON v.id=r.version_id AND v.published_revision_id=r.id
         JOIN plugins p ON p.id=v.plugin_id
         WHERE r.id={id} AND r.state='published' AND p.plugin_key={key}"
    )
    .select_one_as::<(db::Json<revision::Metadata>, String)>()
    .await?
    .ok_or_else(|| laravel::Error::msg("未找到已发布的受限版本"))?;
    let mut plugin = jobs::frozen(&metadata, version);
    for variant in revision::variants(id).await? {
        let driver = variant.driver;
        plugin.downloads.insert(
            driver.clone(),
            release::Download {
                file: if item.access == "free" {
                    themes::path(key, &variant.sha256)
                } else {
                    format!("/developer/library/{id}/{driver}")
                },
                size: variant.size as usize,
                sha256: variant.sha256,
            },
        );
    }
    Ok(Some(plugin))
}

fn preview_digest(item: &Item, catalog: &[u8]) -> String {
    let digest = release::sha256(catalog);
    if item.access == "free" && item.kind != "theme" {
        return digest;
    }
    // A restricted replacement does not advance the public generation.
    let previous = item.restricted_revision_id.unwrap_or_default();
    release::sha256(format!("{}:{}:{previous}:{digest}", item.access, item.price_cents).as_bytes())
}

fn intact(submission: &RevisionHistory) -> bool {
    let revision = &submission.revision;
    let compatible = if revision.metadata.is_theme() {
        revision.target.is_some() && submission.variants.len() == 1 && submission.variants[0].driver == "universal"
    } else {
        submission
            .variants
            .iter()
            .all(|f| release::DRIVERS.contains(&f.driver.as_str()))
    };
    compatible
        && revision.validation_snapshot_id.is_some()
        && revision::complete_report(revision, &submission.variants)
        && revision.variant_set_sha256 == revision::variant_set_sha256(&submission.variants)
}

async fn destinations_available(tx: &mut db::Transaction<'_>, plugin: &release::Plugin) -> laravel::Result<bool> {
    let key = &plugin.id;
    let version = &plugin.version;
    for (driver, file) in &plugin.downloads {
        let path = &file.file;
        let hash = &file.sha256;
        let size = file.size as i64;
        let conflict = db::query!(
            tx,
            "SELECT EXISTS (
            SELECT 1 FROM packages p LEFT JOIN package_identities i ON i.package_id=p.id
            WHERE p.path={path} AND (
                p.sha256<>{hash} OR p.size<>{size}
                OR i.plugin_key IS DISTINCT FROM {key} OR i.version IS DISTINCT FROM {version}
                OR i.driver IS DISTINCT FROM {driver}
            )
        )"
        )
        .scalar::<bool>()
        .await?;
        if conflict != Some(false) {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn verify_candidate(
    tx: &mut db::Transaction<'_>,
    base: &Active,
    key: &str,
    restricted: bool,
    parsed: &release::Catalog,
) -> laravel::Result<bool> {
    let id = base.id;
    if db::query!(
        tx,
        "SELECT generation FROM current_snapshot WHERE id=1 AND snapshot_id={id} FOR SHARE"
    )
    .scalar::<u64>()
    .await?
        != Some(base.generation)
    {
        return Err(laravel::Error::msg("目录已变化"));
    }
    let active = db::query!(tx, "SELECT * FROM snapshots WHERE id={id}")
        .select_one_as::<snapshot::Snapshot>()
        .await?
        .ok_or_else(|| laravel::Error::msg("缺少当前快照"))?;
    if active.catalog_sha256 != base.catalog_sha256 {
        return Err(laravel::Error::msg("快照目录摘要已变化"));
    }
    snapshot::verify_registration(tx, &active).await?;
    snapshot::ensure_enabled(tx, parsed).await?;
    // Public identities keep serving historical downloads even after delisting.
    if restricted
        && db::query!(
            tx,
            "SELECT EXISTS (SELECT FROM package_identities WHERE plugin_key={key})"
        )
        .scalar::<bool>()
        .await?
            != Some(false)
    {
        return Ok(false);
    }
    let candidate = parsed
        .plugins
        .iter()
        .find(|p| p.id == key)
        .ok_or_else(|| laravel::Error::msg("缺少候选插件"))?;
    destinations_available(tx, candidate).await
}

async fn prepare(
    base: &Active,
    item: &Item,
    submission: &RevisionHistory,
    confirmation: Option<&Confirmation>,
) -> Result<Candidate, String> {
    let revision = &submission.revision;
    let id = revision.id;
    if release::sha256(base.catalog.as_bytes()) != base.catalog_sha256 {
        return Err("当前目录的摘要不符，已阻止发布。".into());
    }
    if id != item.id
        || revision.version_id != item.version_id
        || revision.metadata.id != item.plugin_key
        || revision.metadata.is_theme() != (item.kind == "theme")
        || revision.target != item.target
        || !intact(submission)
    {
        return Err("插件资料、变体集合或校验报告已变更，请重新送审。".into());
    }
    let version_id = revision.version_id;
    let submitter = revision.submitted_by;
    let digest = &revision.variant_set_sha256;
    let event = db::query!(
        "SELECT id FROM submission_events WHERE revision_id={id} AND version_id={version_id}
        AND actor_id={submitter} AND variant_set_sha256={digest}"
    )
    .scalar::<u64>()
    .await;
    if !matches!(event, Ok(Some(_))) {
        return Err("送审记录与本次修订不一致。".into());
    }
    let expected = jobs::frozen(&revision.metadata, item.version.clone());
    let uploads = jobs::files(&submission.variants).map_err(|_| "请核对送审附件。")?;
    let theme = revision.metadata.is_theme();
    let bytes = if theme {
        serde_json::to_vec(&(id, &expected, digest, &revision.target)).map_err(|_| "无法编码主题候选版本")?
    } else {
        jobs::candidate(&base.catalog, expected.clone(), &uploads)?
    };
    let stage = confirmation.is_some();
    if let Some(confirmed) = confirmation
        && (confirmed.generation != base.generation
            || confirmed.variant_set_sha256 != revision.variant_set_sha256
            || confirmed.catalog_sha256 != preview_digest(item, &bytes))
    {
        return Err("预览已过期。".into());
    }
    if theme {
        let eligible = db::transaction(async |tx| {
            themes::eligible(tx, id, &item.plugin_key, &submission.variants[0].sha256).await
        })
        .await;
        if !matches!(eligible, Ok(true)) {
            return Err("主题已撤回或无法核对预览图。".into());
        }
        let permit = PREFLIGHTS.acquire().await.map_err(|_| "暂时无法校验，请重试。")?;
        let target = revision.target.clone();
        task::spawn_blocking(move || {
            let _permit = permit;
            inspect_uploads(&expected, &uploads, stage, target.as_deref())
        })
        .await
        .map_err(|_| "校验中断，请重试。")??;
        return Ok(Candidate {
            catalog: String::from_utf8(bytes).map_err(|_| "目录编码错误。")?,
            count: 1,
        });
    }
    let parsed = release::validate_catalog(&bytes)?;
    let count = parsed.plugins.len();
    let eligible =
        db::transaction(async |tx| verify_candidate(tx, base, &item.plugin_key, item.access != "free", &parsed).await)
            .await;
    if matches!(eligible, Ok(false)) {
        return Err("候选包路径已绑定不同内容或插件身份，请重新送审。".into());
    }
    if eligible.is_err() {
        return Err("目录或包登记已变化、包已撤回或禁用记录不可用，请重新预览。".into());
    }
    let permit = PREFLIGHTS.acquire().await.map_err(|_| "暂时无法校验，请重试。")?;
    task::spawn_blocking(move || {
        let _permit = permit;
        inspect_uploads(&expected, &uploads, stage, None)?;
        for download in parsed
            .plugins
            .iter()
            .filter(|plugin| plugin.id != expected.id)
            .flat_map(|plugin| plugin.downloads.values())
            .chain(parsed.connector.iter().map(|entry| &entry.download))
        {
            if !matches!(verify_retained(download), Ok(true)) {
                return Err(format!("线上包 {} 缺失或摘要不符。", download.file));
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| "校验中断，请重试。")??;
    Ok(Candidate {
        catalog: String::from_utf8(bytes).map_err(|_| "目录编码错误。")?,
        count,
    })
}

fn inspect_uploads(
    expected: &release::Plugin,
    uploads: &[jobs::Upload],
    stage: bool,
    target: Option<&str>,
) -> Result<(), String> {
    for upload in uploads {
        let Ok(Ok(checked)) = jobs::inspect_upload(expected, upload) else {
            return Err(format!("{} 安装包无法读取或校验失败。", upload.driver));
        };
        if checked.theme_target() != target {
            return Err("主题的适用范围与校验结果不符。".into());
        }
        if stage {
            snapshot::store_blob(&upload.sha256, &checked.bytes).map_err(|_| "未通过私有包回读校验。".to_owned())?;
        }
    }
    Ok(())
}

fn verify_retained(download: &release::Download) -> laravel::Result<bool> {
    let path = snapshot::blob_path(&download.sha256.to_ascii_lowercase())?;
    if !path.symlink_metadata()?.is_file() {
        return Ok(false);
    }
    let mut file = File::open(path)?.take(download.size as u64 + 1);
    let mut digest = Sha256::new();
    let mut bytes = 0;
    let mut chunk = [0u8; 16384];
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        digest.update(&chunk[..count]);
        bytes += count as u64;
    }
    Ok(bytes == download.size as u64 && hex::encode(digest.finalize()).eq_ignore_ascii_case(&download.sha256))
}

use super::{
    User,
    review::{self, Audit},
    revision::RevisionVariant,
};
use laravel::validation::invalid;

pub(crate) async fn save_private(
    user: &User,
    plugin_id: u64,
    version_id: u64,
    revision_id: u64,
) -> laravel::Result<()> {
    let plugin = revision::owned_plugin(user, plugin_id).await?;
    laravel::abort_unless(plugin.access == "private" && version_id <= i64::MAX as u64, 404)?;
    let version = revision::PluginVersion::find_or_fail(version_id).await?;
    laravel::abort_unless(version.plugin_id == plugin_id, 404)?;
    if version.head_revision_id != Some(revision_id) || version.published_revision_id.is_some() {
        invalid!(revision_id => "当前修订已变更或已保存，请刷新后核对。");
    }
    let head = revision::PluginRevision::find_or_fail(revision_id).await?;
    laravel::abort_unless(head.author_id == user.id && head.version_id == version_id, 404)?;
    let ready = RevisionHistory {
        revision: head,
        variants: revision::variants(revision_id).await?,
    };
    if ready.revision.state != "ready"
        || ready.revision.metadata.id != plugin.plugin_key
        || ready.revision.metadata.is_theme() != (plugin.kind == "theme")
        || !intact(&ready)
    {
        invalid!(revision_id => "请先完成当前修订的安装包校验。");
    }
    let Some(base) = active().await? else {
        invalid!(revision_id => "没有已激活目录，暂时无法保存。");
    };
    let expected = jobs::frozen(&ready.revision.metadata, version.version.clone());
    let uploads = jobs::files(&ready.variants)?;
    let candidate = if ready.revision.metadata.is_theme() {
        None
    } else {
        let Ok(bytes) = jobs::candidate_bytes(&base.catalog, expected.clone(), &uploads) else {
            invalid!(revision_id => "当前目录与插件不兼容，请核对依赖。");
        };
        Some(bytes)
    };
    // Read and verify all bytes before taking any row locks.
    let permit = PREFLIGHTS.acquire().await?;
    let target = ready.revision.target.clone();
    let result = task::spawn_blocking(move || {
        let _permit = permit;
        inspect_uploads(&expected, &uploads, true, target.as_deref())
    })
    .await?;
    if let Err(reason) = result {
        invalid!(revision_id => reason);
    }

    db::transaction(async |tx| {
        let key = &plugin.plugin_key;
        let eligible = if let Some(bytes) = candidate {
            // Serialize saves by owner before reading dependencies so concurrent updates cannot create a cycle.
            let owner = user.id;
            db::query!(tx, "SELECT true FROM pg_advisory_xact_lock({owner}::bigint)").scalar::<bool>().await?;
            let private = jobs::private_dependencies(tx, owner, key).await?;
            let Ok(parsed) = release::validate_catalog_with_private(&bytes, &private) else {
                invalid!(revision_id => "当前目录或私有库与插件不兼容，请核对依赖。");
            };
            verify_candidate(tx, &base, key, true, &parsed).await
        } else {
            themes::eligible(tx, revision_id, key, &ready.variants[0].sha256).await
        };
        if !matches!(eligible, Ok(true)) {
            invalid!(revision_id => "目录或安装包状态已变化，请重新校验。");
        }
        let (_, head) = revision::locked_head(user, plugin_id, version_id, revision_id).await?;
        let variants = db::query!(
            tx,
            "SELECT * FROM revision_variants WHERE revision_id={revision_id} ORDER BY driver FOR SHARE"
        )
        .select_as::<RevisionVariant>()
        .await?;
        if head.state != "ready"
            || head.target != ready.revision.target
            || head.metadata.0 != ready.revision.metadata.0
            || head.variant_set_sha256 != ready.revision.variant_set_sha256
            || !intact(&RevisionHistory {
                revision: head,
                variants,
            })
        {
            invalid!(revision_id => "当前修订或校验结果已变化，请重新校验。");
        }
        let actor = user.lock_verified(tx).await?;
        laravel::abort_unless(actor.can_publish_private(), 404)?;
        let owner = actor.id;
        let previous = plugin.restricted_revision_id;
        let number = &version.version;
        let kind=&plugin.kind;
        let changed = db::query!(
            tx,
            "UPDATE plugins SET restricted_revision_id={revision_id}
             WHERE id={plugin_id} AND owner_id={owner} AND kind={kind} AND access='private' AND price_cents=0 AND plugin_key={key}
             AND restricted_revision_id IS NOT DISTINCT FROM {previous}
             AND EXISTS (SELECT FROM plugin_versions WHERE id={version_id} AND version={number})"
        )
        .update()
        .await?;
        if changed != 1 {
            invalid!(revision_id => "插件或当前版本已变化，请刷新后核对。");
        }
        mark_published(tx, version_id, revision_id).await
    })
    .await
}

async fn mark_published(tx: &mut db::Transaction<'_>, version_id: u64, id: u64) -> laravel::Result<()> {
    db::query!(tx, "UPDATE plugin_revisions SET state='published' WHERE id={id}")
        .update()
        .await?;
    db::query!(
        tx,
        "UPDATE plugin_versions SET published_revision_id={id} WHERE id={version_id}"
    )
    .update()
    .await?;
    Ok(())
}

pub(crate) struct Confirmation {
    pub generation: u64,
    pub variant_set_sha256: String,
    pub catalog_sha256: String,
}

pub(crate) async fn publish(user: &User, id: u64, confirmed: Confirmation) -> laravel::Result<()> {
    let submission = review::submission(user, id).await?;
    let Some(item) = review::queue(user).await?.into_iter().find(|entry| entry.id == id) else {
        invalid!(preview=>"此稿已变更，请刷新审核队列。");
    };
    let Some(base) = active().await? else {
        invalid!(preview=>"没有已激活目录，请刷新审核队列。");
    };
    let Ok(candidate) = prepare(&base, &item, &submission, Some(&confirmed)).await else {
        invalid!(preview=>"预览已过期或安装包校验失败，请重新预览。");
    };
    db::transaction(async |tx| {
        let locked = review::lock_submission(tx, user.id, id).await?;
        if locked.active != Some(base.id)
            || locked.generation != base.generation
            || locked.version.version != item.version
            || locked.access != item.access
            || locked.price_cents != item.price_cents
            || locked.restricted_revision_id != item.restricted_revision_id
            || locked.submission.target != submission.revision.target
            || locked.submission.metadata.0 != submission.revision.metadata.0
            || locked.submission.variant_set_sha256 != confirmed.variant_set_sha256
        {
            invalid!(preview=>"修订或目录已变化，请重新预览。");
        }
        let variants = db::query!(
            tx,
            "SELECT * FROM revision_variants WHERE revision_id={id} ORDER BY driver FOR SHARE"
        )
        .select_as::<RevisionVariant>()
        .await?;
        if !intact(&RevisionHistory {
            revision: locked.submission,
            variants,
        }) {
            invalid!(preview=>"送审包或校验报告已变化，请重新送审。");
        }
        let version_id = locked.version.id;
        mark_published(tx, version_id, id).await?;
        let mut details = serde_json::json!({
            "variant_set_sha256": confirmed.variant_set_sha256,
            "version_id": version_id,
            "plugin_key": item.plugin_key,
            "version": item.version,
        });
        let (action, snapshot_id, generation) = match (locked.access.as_str(), locked.price_cents) {
            ("free", 0) | ("paid", 1..=99_999_999) if item.kind == "theme" => {
                details["target"] = serde_json::json!(submission.revision.target);
                if !themes::publish(tx, &item, locked.version.plugin_id, &submission.variants[0]).await? {
                    invalid!(preview=>"主题或预览图已变化，请重新预览。");
                }
                details["access"] = locked.access.into();
                details["price_cents"] = locked.price_cents.into();
                details["previous_revision_id"] = locked.restricted_revision_id.into();
                details["preview_sha256"] = confirmed.catalog_sha256.into();
                ("theme_published", base.id, locked.generation)
            }
            ("free", 0) if locked.restricted_revision_id.is_none() => {
                let snapshot_id = match snapshot::write_catalog(tx, &candidate.catalog, Some(id)).await {
                    Ok(snapshot_id) => snapshot_id,
                    Err(error) => {
                        laravel::report(error);
                        invalid!(preview=>"目录、包身份或禁用状态已变化，请重新预览。");
                    }
                };
                details["catalog_sha256"] = confirmed.catalog_sha256.into();
                ("published", snapshot_id, snapshot::switch(tx, snapshot_id).await?)
            }
            ("paid", 1..=99_999_999) => {
                let parsed = release::validate_catalog(candidate.catalog.as_bytes()).map_err(laravel::Error::msg)?;
                if !matches!(
                    verify_candidate(tx, &base, &item.plugin_key, true, &parsed).await,
                    Ok(true)
                ) {
                    invalid!(preview=>"目录、包身份或禁用状态已变化，请重新预览。");
                }
                let plugin_id = locked.version.plugin_id;
                db::query!(
                    tx,
                    "UPDATE plugins SET restricted_revision_id={id} WHERE id={plugin_id}"
                )
                .update()
                .await?;
                details["access"] = locked.access.into();
                details["price_cents"] = locked.price_cents.into();
                details["previous_revision_id"] = locked.restricted_revision_id.into();
                details["preview_sha256"] = confirmed.catalog_sha256.into();
                ("restricted_published", base.id, locked.generation)
            }
            _ => invalid!(preview=>"插件的访问方式或价格无效，无法发布。"),
        };
        review::record(
            tx,
            Audit {
                actor_id: Some(user.id),
                actor: locked.reviewer.name,
                action: action.into(),
                reason: "审核通过并发布".into(),
                revision_id: Some(id),
                from_snapshot_id: locked.active,
                to_snapshot_id: Some(snapshot_id),
                generation,
                details,
            },
        )
        .await
    })
    .await
}
