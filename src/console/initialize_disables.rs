use crate::models::withdrawal;
use laravel::console::{Console, command};

/// 只在原版旧库首次升级时建立独立禁用水位，禁止在恢复备份时执行。
#[command("marketplace:initialize-disables")]
async fn initialize_disables(
    /// 确认已核实从未有禁用记录，且当前库不是还原副本
    #[arg(long)]
    confirm_no_prior_disables: bool,
    /// 本次升级的操作者
    #[arg(long)]
    actor: String,
    console: &mut Console,
) -> u8 {
    let actor = actor.trim();
    if !confirm_no_prior_disables || actor.is_empty() || actor.chars().count() > 255 {
        console.error("仅用于旧库首次升级。请指定操作者并明确确认从未有禁用记录，禁止用于恢复。");
        return 2;
    }
    match withdrawal::initialize_legacy(actor).await {
        Ok(()) => {
            console.success("已登记首次升级，当前目录代次为 1。");
            0
        }
        Err(error) => {
            console.error(error.to_string());
            1
        }
    }
}
