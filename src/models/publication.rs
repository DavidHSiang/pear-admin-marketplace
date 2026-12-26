use std::{fs::File, io::Read};

use laravel::{db, task};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use super::{
    review::Item,
    revision::{self, RevisionHistory},
    snapshot,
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
    let current = active
        .as_ref()
        .and_then(|s| release::validate_catalog(s.catalog.as_bytes()).ok())
        .and_then(|c| c.plugins.into_iter().find(|plugin| plugin.id == item.plugin_key));
    let generation = active.as_ref().map_or(0, |s| s.generation);
    let result = match active {
        Some(base) => prepare(&base, item, submission).await,
        None => Err("尚无已激活目录。".into()),
    };
    let preview = match result {
        Ok(candidate) => Preview {
            generation,
            catalog_sha256: Some(release::sha256(candidate.catalog.as_bytes())),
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

fn intact(submission: &RevisionHistory) -> bool {
    let revision = &submission.revision;
    revision.validation_snapshot_id.is_some()
        && revision::complete_report(revision, &submission.variants)
        && revision.variant_set_sha256 == revision::variant_set_sha256(&submission.variants)
}

async fn prepare(base: &Active, item: &Item, submission: &RevisionHistory) -> Result<Candidate, String> {
    let revision = &submission.revision;
    let id = revision.id;
    if release::sha256(base.catalog.as_bytes()) != base.catalog_sha256 {
        return Err("当前目录的摘要不符，已阻止发布。".into());
    }
    if id != item.id
        || revision.version_id != item.version_id
        || revision.metadata.id != item.plugin_key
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
    let bytes = jobs::candidate(&base.catalog, expected.clone(), &uploads)?;
    let parsed = release::validate_catalog(&bytes)?;
    let count = parsed.plugins.len();
    let eligible = db::transaction(async |tx| {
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
        snapshot::ensure_enabled(tx, &parsed).await
    })
    .await;
    if eligible.is_err() {
        return Err("目录已变化、包已撤回或禁用记录不可用，请重新预览。".into());
    }
    let permit = PREFLIGHTS.acquire().await.map_err(|_| "暂时无法校验，请重试。")?;
    task::spawn_blocking(move || {
        let _permit = permit;
        for upload in &uploads {
            if !matches!(jobs::inspect_upload(&expected, upload), Ok(Ok(_))) {
                return Err(format!("{} 送审包无法读取或校验失败。", upload.driver));
            }
        }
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
