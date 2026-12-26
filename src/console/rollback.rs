use crate::models::{
    review::{self, Audit},
    snapshot::{self, Snapshot},
};
use laravel::{
    Error,
    console::{Console, command},
    db,
};

struct Confirmation {
    generation: u64,
    catalog_sha256: String,
    actor: String,
    reason: String,
}

/// 核对已激活过的历史快照，或按预检结果切回该快照。
#[command("marketplace:rollback")]
#[allow(clippy::too_many_arguments)]
async fn rollback(
    /// 目标快照编号
    id: u64,
    /// 仅预检，输出当前代次及目标摘要
    #[arg(long)]
    dry_run: bool,
    /// 核验预检结果并切换
    #[arg(long)]
    activate: bool,
    /// 预检输出的当前代次
    #[arg(long)]
    generation: Option<u64>,
    /// 预检输出的目标目录 SHA-256
    #[arg(long)]
    catalog_sha256: Option<String>,
    /// 负责本次切换的操作者
    #[arg(long)]
    actor: Option<String>,
    /// 切换原因
    #[arg(long)]
    reason: Option<String>,
    console: &mut Console,
) -> u8 {
    let confirmation = match (dry_run, activate, generation, catalog_sha256, actor, reason) {
        (true, false, None, None, None, None) => None,
        (false, true, Some(generation), Some(catalog_sha256), Some(actor), Some(reason))
            if (1..=255).contains(&actor.trim().chars().count())
                && (1..=2000).contains(&reason.trim().chars().count()) =>
        {
            Some(Confirmation {
                generation,
                catalog_sha256,
                actor: actor.trim().to_owned(),
                reason: reason.trim().to_owned(),
            })
        }
        _ => {
            console
                .error("请先用 --dry-run 预检，切换时提供 --activate --generation --catalog-sha256 --actor --reason。");
            return 2;
        }
    };
    match check_and_switch(id, confirmation).await {
        Ok((generation, hash)) => {
            console.line(format!("snapshot={id} generation={generation} catalog_sha256={hash}"));
            if activate {
                console.success("已切换到已验证的历史快照。");
            } else {
                console.success("预检通过，未修改线上状态。");
            }
            0
        }
        Err(error) => {
            console.error(format!("拒绝切换，{error}"));
            1
        }
    }
}

async fn check_and_switch(id: u64, confirmation: Option<Confirmation>) -> laravel::Result<(u64, String)> {
    if id == 0 || id > i64::MAX as u64 {
        return Err(Error::msg("无效的快照编号"));
    }
    db::transaction(async |tx| {
        let base = snapshot::generation(tx).await?;
        let target = db::query!(
            tx,
            "SELECT s.* FROM snapshots s WHERE s.id={id}
            AND EXISTS (SELECT 1 FROM audit_events a WHERE a.to_snapshot_id=s.id
                AND a.action IN ('activated','initialized','published','withdrawn','delisted','restored','rollback'))
            FOR SHARE OF s"
        )
        .select_one_as::<Snapshot>()
        .await?
        .ok_or_else(|| Error::msg("未找到此快照的历史激活记录"))?;
        if confirmation
            .as_ref()
            .is_some_and(|input| input.generation != base || input.catalog_sha256 != target.catalog_sha256)
        {
            return Err(Error::msg("预检代次或目标摘要不符，请重新预检"));
        }
        let catalog = snapshot::verify_snapshot(tx, &target).await?;
        // Expensive file and manifest checks finish before the public pointer is locked.
        let current = snapshot::lock_current(tx)
            .await?
            .ok_or_else(|| Error::msg("未找到当前快照"))?;
        if snapshot::generation(tx).await? != base {
            return Err(Error::msg("预检期间目录代次已变化，请重新预检"));
        }
        snapshot::ensure_enabled(tx, &catalog).await?;
        let Some(input) = confirmation else {
            return Ok((base, target.catalog_sha256));
        };
        let generation = snapshot::switch(tx, id).await?;
        review::record(
            tx,
            Audit {
                actor_id: None,
                actor: input.actor,
                action: "rollback".into(),
                reason: input.reason,
                revision_id: None,
                from_snapshot_id: Some(current),
                to_snapshot_id: Some(id),
                generation,
                details: serde_json::json!({"catalog_sha256":target.catalog_sha256,"preview_generation":base}),
            },
        )
        .await?;
        Ok((generation, target.catalog_sha256))
    })
    .await
}
