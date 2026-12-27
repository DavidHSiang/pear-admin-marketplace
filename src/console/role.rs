use crate::models::User;
use laravel::{
    Error,
    console::{Console, command},
    db,
};

/// 调整市场账户角色并记录操作依据。
#[command("marketplace:role")]
async fn role(
    user_id: u64,
    role: String,
    #[arg(long)] actor: String,
    #[arg(long)] reason: String,
    console: &mut Console,
) -> u8 {
    let actor = actor.trim();
    let reason = reason.trim();
    let role = role.as_str();
    if !matches!(role, "developer" | "reviewer" | "operator" | "official")
        || actor.is_empty()
        || actor.chars().count() > 255
        || reason.is_empty()
    {
        console.error("角色须为 developer、reviewer、operator 或 official，请提供操作者和原因。");
        return 2;
    }
    let result = db::transaction(async |tx| {
        let user = db::query!(tx, "SELECT * FROM users WHERE id={user_id} FOR UPDATE")
            .select_one_as::<User>()
            .await?
            .ok_or_else(|| Error::msg("账户不存在。"))?;
        if role != "developer" && user.email_verified_at.is_none() {
            return Err(Error::msg("请先验证此账户的邮箱。"));
        }
        let previous = user.role;
        if previous != role {
            db::query!(tx, "UPDATE users SET role={role}, updated_at=now() WHERE id={user_id}")
                .update()
                .await?;
            db::query!(
                tx,
                "INSERT INTO role_changes(user_id,actor,reason,from_role,to_role)
                VALUES ({user_id},{actor},{reason},{previous},{role})"
            )
            .insert()
            .await?;
        }
        Ok(())
    })
    .await;
    match result {
        Ok(()) => {
            console.success(format!("账户 {user_id} 当前角色为 {role}。"));
            0
        }
        Err(error) => {
            console.error(error.to_string());
            1
        }
    }
}
