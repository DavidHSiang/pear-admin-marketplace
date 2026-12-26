use laravel::console::{Console, command};

/// 重新投递到期但仍未完成的版本校验。
#[command("marketplace:redispatch")]
async fn redispatch(console: &mut Console) -> laravel::Result<()> {
    let count = crate::jobs::redispatch().await?;
    console.line(format!("已补派 {count} 个校验任务"));
    Ok(())
}
