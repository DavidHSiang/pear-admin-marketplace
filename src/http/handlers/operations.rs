use crate::models::{User, withdrawal};
use laravel::{
    db,
    inertia::{self, Page, props},
    prelude::*,
    time::{Timestamp, civil::Date},
    validation::invalid,
};
use serde::Serialize;
use serde_json::json;

#[laravel::query]
pub struct Filters {
    #[default]
    from: String,
    #[default]
    to: String,
    #[default]
    actor: String,
    #[default]
    revision: String,
    mode: Option<String>,
    path: Option<String>,
}

#[derive(Serialize, db::FromRow)]
struct Event {
    action: String,
    actor: String,
    reason: String,
    revision_id: Option<u64>,
    original_revision_id: Option<u64>,
    from_snapshot_id: Option<u64>,
    to_snapshot_id: Option<u64>,
    path: Option<String>,
    generation: Option<u64>,
    created_at: Timestamp,
}

pub async fn index(Authenticated(user): Authenticated<User>, Query(query): Query<Filters>) -> laravel::Result<Page> {
    if !user.is_operator() {
        return Err(laravel::abort(403));
    }
    let events = audit(&query).await?;
    let packages = withdrawal::packages().await?;
    let preview = match (&query.mode, &query.path) {
        (Some(mode), Some(path)) => withdrawal::preview(mode, path).await?,
        _ => None,
    };
    let filters = json!({"from":query.from,"to":query.to,"actor":query.actor,"revision":query.revision});
    let user = json!({"id":user.id,"name":user.name,"email":user.email,"role":user.role});
    Ok(inertia::render(
        "Operations",
        props! {user, filters, packages, events, preview},
    ))
}

async fn audit(query: &Filters) -> laravel::Result<Vec<Event>> {
    let from = query.from.parse::<Date>().ok();
    let to = query.to.parse::<Date>().ok();
    let actor = &query.actor;
    let revision = query.revision.parse::<i64>().ok();
    if (!query.from.is_empty() && from.is_none())
        || (!query.to.is_empty() && to.is_none())
        || from.zip(to).is_some_and(|(a, b)| a > b)
        || (!query.revision.is_empty() && revision.is_none_or(|r| r <= 0))
        || actor.chars().count() > 255
        || actor.contains('\0')
    {
        return Err(laravel::abort(400));
    }
    db::query!(
        "SELECT action,actor,reason,revision_id,original_revision_id,from_snapshot_id,to_snapshot_id,path,generation,created_at FROM (
            SELECT id,action,actor,reason,revision_id,
                (details->>'original_revision_id')::bigint AS original_revision_id,from_snapshot_id,to_snapshot_id,details->>'path' AS path,generation,created_at FROM audit_events
            UNION ALL
            SELECT s.id,'submitted',u.name,'',s.revision_id,NULL,NULL,NULL,NULL,NULL::bigint,s.created_at
            FROM submission_events s JOIN users u ON u.id=s.actor_id
        ) audit WHERE ({from}::date IS NULL OR created_at::date>={from})
            AND ({to}::date IS NULL OR created_at::date<={to})
            AND strpos(lower(actor),lower({actor}))>0
            AND ({revision}::bigint IS NULL OR revision_id={revision} OR original_revision_id={revision})
        ORDER BY created_at DESC,id DESC,action"
    )
    .select_as()
    .await
}

pub mod withdrawals {
    use super::*;

    #[laravel::input]
    #[validate(authenticated)]
    pub struct Confirmation {
        #[validate(required,one_of(["delist","withdraw"]))]
        mode: String,
        #[validate(required, max_length(1024))]
        path: String,
        #[validate(required)]
        generation: u64,
        #[validate(required, max_length(64))]
        digest: String,
        #[validate(required.message("请填写操作原因。"),max_length(2000).message("操作原因请控制在 2000 字以内。"))]
        reason: String,
    }

    pub async fn store(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Redirect> {
        if !user.is_operator() {
            return Err(laravel::abort(403));
        }
        let form: Confirmation = request.validate().await?;
        if form.reason.contains('\0') {
            invalid!(reason => "原因包含无效字符。");
        }
        withdrawal::confirm(
            &user,
            &form.mode,
            &form.path,
            form.generation,
            &form.digest,
            &form.reason,
        )
        .await?;
        Ok(Redirect::to("/operations").with("status", "操作已记录，禁用范围已生效。"))
    }
}
