use crate::models::{User, access};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde_json::json;

fn account(user: &User) -> serde_json::Value {
    json!({"id":user.id,"name":user.name,"email":user.email,"role":user.role})
}

pub async fn library(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let plugins = access::library(user.id).await?;
    Ok(inertia::render(
        "Developer/Library",
        props! {user => account(&user),plugins},
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct Listing {
    listed: bool,
}

pub async fn update_listing(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    Valid(form): Valid<Listing>,
) -> laravel::Result<Redirect> {
    laravel::abort_unless(user.can_publish_paid().await?, 403)?;
    laravel::abort_unless(id <= i64::MAX as u64, 404)?;
    access::set_listing(user.id, id, form.listed).await?;
    let status = if form.listed {
        "商品已上架。"
    } else {
        "商品已下架。"
    };
    Ok(Redirect::to(format!("/developer/plugins/{id}")).with("status", status))
}
