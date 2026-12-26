use laravel::{
    auth::Auth,
    http::{Next, middleware},
    inertia::{self, Page, props},
    prelude::*,
};
use serde_json::json;

use crate::models::{User, review};
use crate::release;

#[middleware]
pub async fn require_reviewer(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    laravel::abort_unless(auth.user().await?.is_some_and(|user| user.is_reviewer()), 403)?;
    Ok(next.run(request).await)
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    workspace(user, None).await
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Page> {
    workspace(user, Some(id)).await
}

async fn workspace(user: User, selected: Option<u64>) -> laravel::Result<Page> {
    let queue = review::queue(&user).await?;
    let detail = if let Some(id) = selected {
        let item = queue.iter().find(|item| item.id == id).or_abort(404)?;
        let submission = review::submission(&user, id).await?;
        let mut detail = serde_json::to_value(item)?;
        let active = crate::models::snapshot::current().await?;
        let current = active
            .and_then(|s| release::validate_catalog(s.catalog.as_bytes()).ok())
            .and_then(|c| c.plugins.into_iter().find(|p| p.id == item.plugin_key));
        detail["current"] = json!(current);
        detail["revision"] = json!(submission);
        Some(detail)
    } else {
        None
    };
    let user = json!({"id":user.id,"name":user.name,"email":user.email,"role":user.role});
    Ok(inertia::render("Reviews", props! {user,queue,detail}))
}
