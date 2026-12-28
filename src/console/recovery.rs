use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use laravel::{
    Error,
    console::{Console, command},
    db, task,
};

use crate::{
    models::{
        review::{self, Audit},
        snapshot::{self, Snapshot},
        withdrawal,
    },
    release,
};

/// 在隔离环境核对快照、重放禁用记录，或只导出允许公开的目录和安装包。
#[command("marketplace:recovery")]
async fn recovery(
    /// 核验活动快照、历史下载和最新禁用记录
    #[arg(long)]
    check: bool,
    /// 仅核验独立禁用记录，允许数据库暂不可用
    #[arg(long)]
    check_journal: bool,
    /// 指定本次新建的隔离还原库名
    #[arg(long)]
    restore_database: Option<String>,
    #[arg(long)] actor: Option<String>,
    #[arg(long)] reason: Option<String>,
    /// 导出到全新、尚不存在的绝对路径
    #[arg(long)]
    export: Option<PathBuf>,
    console: &mut Console,
) -> u8 {
    let actor = actor.as_deref().unwrap_or_default().trim();
    let reason = reason.as_deref().unwrap_or_default().trim();
    if [check, check_journal, restore_database.is_some(), export.is_some()]
        .into_iter()
        .filter(|yes| *yes)
        .count()
        != 1
        || restore_database.is_some()
            && (actor.is_empty() || actor.chars().count() > 255 || reason.is_empty() || reason.chars().count() > 2000)
    {
        console.error("须明确选择一种核验或还原模式。还原时必须提供操作者和原因。");
        return 2;
    }
    let result = if check_journal {
        withdrawal::journal_sequence()
            .await
            .map(|sequence| serde_json::json!({"sequence":sequence}))
    } else {
        run(restore_database.as_deref().map(Change::Restore), actor, reason, export).await
    };
    report(result, console)
}

/// 仅用于禁用事件已持久化、但当前水位尚未更新时的离线修复。
#[command("marketplace:repair-head")]
async fn repair_head(
    #[arg(long)] event_sha256: String,
    #[arg(long)] writes_paused: bool,
    #[arg(long)] actor: String,
    #[arg(long)] reason: String,
    console: &mut Console,
) -> u8 {
    let actor = actor.trim();
    let reason = reason.trim();
    if !writes_paused
        || event_sha256.len() != 64
        || !event_sha256.bytes().all(|c| c.is_ascii_hexdigit())
        || actor.is_empty()
        || actor.chars().count() > 255
        || reason.is_empty()
        || reason.chars().count() > 2000
    {
        console.error("须暂停全部写入，确认下一条记录文件的 SHA-256，并注明修复操作者和原因。");
        return 2;
    }
    report(
        run(Some(Change::Repair(&event_sha256)), actor, reason, None).await,
        console,
    )
}

#[derive(Clone, Copy)]
enum Change<'a> {
    Restore(&'a str),
    Repair(&'a str),
}

fn report(result: laravel::Result<serde_json::Value>, console: &mut Console) -> u8 {
    match result {
        Ok(summary) => {
            console.line(summary.to_string());
            0
        }
        Err(error) => {
            console.error(format!("隔离核验失败，请保持停止分发。{error}"));
            1
        }
    }
}

async fn run(
    change: Option<Change<'_>>,
    actor: &str,
    reason: &str,
    export: Option<PathBuf>,
) -> laravel::Result<serde_json::Value> {
    db::transaction(async |tx| {
        let from = snapshot::lock_current(tx)
            .await?
            .ok_or_else(|| Error::msg("当前没有已激活目录"))?;
        let mut current = find_snapshot(tx, from).await?;
        let mut catalog = verify_history(tx, &current).await?;
        match change {
            Some(Change::Restore(database)) => {
                require_restore_database(tx, database).await?;
                withdrawal::replay(tx).await?;
            }
            Some(Change::Repair(digest)) => withdrawal::repair_head(tx, digest).await?,
            None => {}
        }
        withdrawal::verify(tx).await?;
        let sequence = db::query!(tx, "SELECT coalesce(max(sequence),0) FROM disable_events")
            .scalar::<u64>()
            .await?
            .ok_or_else(|| Error::msg("缺少禁用记录水位"))?;
        if let Some(change) = change {
            let (action, database, event_sha256) = match change {
                Change::Restore(name) => ("restored", Some(name), None),
                Change::Repair(digest) => ("repaired", None, Some(digest)),
            };
            let filtered = withdrawal::filtered_catalog(tx, &catalog).await?;
            if filtered.plugins != catalog.plugins || filtered.connector.is_some() != catalog.connector.is_some() {
                let bytes = serde_json::to_string(&filtered)?;
                let id = snapshot::write_catalog(tx, &bytes, None).await?;
                current = find_snapshot(tx, id).await?;
                catalog = snapshot::verify_snapshot(tx, &current).await?;
            }
            snapshot::ensure_enabled(tx, &catalog).await?;
            // A newer withdrawal journal may already have advanced past the backup generation.
            db::query!(
                tx,
                "UPDATE current_snapshot SET generation=greatest(generation,
                 (SELECT coalesce(max((payload->>'generation')::bigint),0) FROM disable_events)) WHERE id=1"
            )
            .update()
            .await?;
            let generation = snapshot::switch(tx, current.id).await?;
            review::record(
                tx,
                Audit {
                    actor_id: None,
                    actor: actor.into(),
                    action: action.into(),
                    reason: reason.into(),
                    revision_id: None,
                    from_snapshot_id: Some(from),
                    to_snapshot_id: Some(current.id),
                    generation,
                    details: serde_json::json!({
                        "database":database, "sequence":sequence, "catalog_sha256":current.catalog_sha256,
                        "event_sha256":event_sha256
                    }),
                },
            )
            .await?;
        }
        snapshot::ensure_enabled(tx, &catalog).await?;
        let summary = serde_json::json!({
            "snapshot":current.id,
            "catalog_sha256":current.catalog_sha256,
            "generation":snapshot::generation(tx).await?,
            "sequence":sequence,
        });
        if let Some(path) = export {
            task::spawn_blocking(move || export_files(&path, &current.catalog, &catalog)).await??;
        }
        Ok(summary)
    })
    .await
}

async fn find_snapshot(tx: &mut db::Transaction<'_>, id: u64) -> laravel::Result<Snapshot> {
    db::query!(tx, "SELECT * FROM snapshots WHERE id={id}")
        .select_one_as::<Snapshot>()
        .await?
        .ok_or_else(|| Error::msg("缺少已登记快照"))
}

async fn verify_quarantine(tx: &mut db::Transaction<'_>) -> laravel::Result<()> {
    let entries = db::query!(
        tx,
        "SELECT DISTINCT v.private_key,v.size,v.sha256,
        (EXISTS(SELECT FROM restricted_plugins p WHERE p.revision_id=v.revision_id)
         OR EXISTS(SELECT FROM package_identities i WHERE i.driver='universal' AND i.revision_id=v.revision_id)) AS in_library
        FROM revision_variants v"
    )
    .select_as::<(String, u64, String, bool)>()
    .await?;
    task::spawn_blocking(move || -> laravel::Result<()> {
        for (key, size, hash, in_library) in entries {
            let path = crate::models::revision::quarantine_path(&key)?;
            if !path.symlink_metadata()?.is_file() || !(1..=release::MAX_PACKAGE as u64).contains(&size) {
                return Err(Error::msg("私有修订附件无效"));
            }
            let mut contents = Vec::with_capacity(size as usize);
            fs::File::open(path)?.take(size + 1).read_to_end(&mut contents)?;
            if contents.len() as u64 != size || release::sha256(&contents) != hash {
                return Err(Error::msg("私有修订附件校验失败"));
            }
            if in_library {
                drop(contents);
                snapshot::verified_bytes(&release::Download {
                    file: "个人库下载包".into(),
                    size: size as usize,
                    sha256: hash,
                })?;
            }
        }
        Ok(())
    })
    .await?
}

async fn require_restore_database(tx: &mut db::Transaction<'_>, database: &str) -> laravel::Result<()> {
    let isolated = db::query!(
        tx,
        "SELECT current_database()={database} AND current_database() ~ '^pear_market_restore_[a-z0-9_]+$'
        AND NOT EXISTS (SELECT FROM audit_events WHERE action='restored' AND details->>'database'=current_database())"
    )
    .scalar::<bool>()
    .await?;
    if isolated != Some(true) {
        return Err(Error::msg("仅可核对新建的指定隔离还原库"));
    }
    Ok(())
}

async fn verify_history(tx: &mut db::Transaction<'_>, current: &Snapshot) -> laravel::Result<release::Catalog> {
    verify_quarantine(tx).await?;
    let missing = db::query!(
        tx,
        "SELECT NOT EXISTS (
            SELECT FROM current_snapshot c JOIN audit_events a
                ON a.to_snapshot_id=c.snapshot_id AND a.generation=c.generation
            WHERE c.id=1
        ) OR EXISTS (
            SELECT FROM package_identities i WHERE NOT EXISTS (
                SELECT FROM snapshot_packages sp JOIN audit_events a ON a.to_snapshot_id=sp.snapshot_id
                WHERE sp.package_id=i.package_id
            ) AND NOT EXISTS (
                SELECT FROM audit_events a JOIN plugins p ON p.plugin_key=i.plugin_key
                JOIN plugin_versions v ON v.plugin_id=p.id AND v.version=i.version
                JOIN revision_variants f ON f.revision_id=v.published_revision_id AND f.driver=i.driver
                JOIN theme_previews t ON t.revision_id=f.revision_id AND t.sha256=f.sha256
                JOIN plugin_revisions r ON r.id=t.revision_id AND r.target=COALESCE(a.details->>'target','admin')
                JOIN packages b ON b.id=i.package_id AND b.sha256=f.sha256 AND b.size=f.size
                WHERE i.driver='universal' AND a.action='theme_published' AND a.revision_id=i.revision_id
                AND i.revision_id=v.published_revision_id AND p.kind='theme' AND p.access='free'
                AND b.path='themes/' || i.plugin_key || '-' || f.sha256 || '.zip'
            )
        )"
    )
    .scalar::<bool>()
    .await?;
    if missing != Some(false) {
        return Err(Error::msg("历史包缺少已激活快照的依据"));
    }
    let id = current.id;
    let history = db::query!(
        tx,
        "SELECT DISTINCT to_snapshot_id FROM audit_events WHERE to_snapshot_id<>{id}"
    )
    .select_as::<u64>()
    .await?;
    for prior in history {
        let snapshot = find_snapshot(tx, prior).await?;
        snapshot::verify_snapshot(tx, &snapshot).await?;
    }
    snapshot::verify_snapshot(tx, current).await
}

fn export_files(out: &Path, bytes: &str, catalog: &release::Catalog) -> laravel::Result<()> {
    if !out.is_absolute() || out.try_exists()? {
        return Err(Error::msg("须指定未使用的绝对导出路径"));
    }
    let parent = out
        .parent()
        .ok_or_else(|| Error::msg("无效的导出路径"))?
        .canonicalize()?;
    if parent.starts_with(snapshot::storage_root().canonicalize()?) || parent.starts_with(withdrawal::directory()?) {
        return Err(Error::msg("请将导出目录与私有卷、禁用记录分开"));
    }
    let stage = parent.join(format!(".market-{}", laravel::str::random(40)));
    fs::create_dir(&stage)?;
    let result = (|| -> laravel::Result<()> {
        let files = catalog
            .plugins
            .iter()
            .flat_map(|plugin| plugin.downloads.values())
            .chain(catalog.connector.iter().map(|entry| &entry.download));
        for file in files {
            let hash = file.sha256.to_ascii_lowercase();
            let src = snapshot::blob_path(&hash)?;
            let mut data = Vec::with_capacity(file.size);
            fs::File::open(src)?.take(file.size as u64 + 1).read_to_end(&mut data)?;
            if data.len() != file.size || release::sha256(&data) != hash {
                return Err(Error::msg("导出期间私有包发生变化"));
            }
            let path = stage.join(&file.file);
            fs::create_dir_all(path.parent().ok_or_else(|| Error::msg("无效的公开包路径"))?)?;
            fs::write(path, data)?;
        }
        fs::write(stage.join("catalog.json"), bytes)?;
        fs::rename(&stage, out)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}
