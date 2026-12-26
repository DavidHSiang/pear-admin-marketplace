use crate::models::{
    User,
    downloads::{self, Filters},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde_json::json;

pub async fn index(Authenticated(user): Authenticated<User>, Query(filters): Query<Filters>) -> laravel::Result<Page> {
    let rows = downloads::report(&user, &filters).await?;
    let total = rows.iter().map(|row| row.requests).sum::<i64>();
    let user = json!({"id":user.id,"name":user.name,"email":user.email,"role":user.role});
    let filters = json!({"from":filters.from,"to":filters.to,"plugin":filters.plugin,"driver":filters.driver,"version":filters.version});
    Ok(inertia::render("Statistics", props! {user,filters,rows,total}))
}
