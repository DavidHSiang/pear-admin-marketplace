use crate::models::{User, access};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde_json::json;

pub(super) async fn account(user: &User) -> laravel::Result<serde_json::Value> {
    let show_library = user.can_publish_private() || access::has_paid_release(user.id).await?;
    Ok(json!({"id":user.id,"name":user.name,"email":user.email,"role":user.role,"show_library":show_library}))
}

pub async fn library(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let plugins = access::library(&user).await?;
    laravel::abort_unless(user.can_publish_private() || !plugins.is_empty(), 404)?;
    let user = account(&user).await?;
    Ok(inertia::render(
        "Developer/Library",
        props! {user,plugins,theme_api=>1, theme_targets => crate::models::themes::TARGETS},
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
    laravel::abort_unless(id <= i64::MAX as u64, 404)?;
    if !user.can_publish_paid().await? {
        let owner = user.id;
        let free_theme = laravel::db::query!(
            "SELECT EXISTS(SELECT FROM plugins WHERE owner_id={owner} AND id={id} AND kind='theme' AND access='free')"
        )
        .scalar::<bool>()
        .await?;
        laravel::abort_unless(free_theme == Some(true), 403)?;
    }
    access::set_listing(user.id, id, form.listed).await?;
    let status = if form.listed {
        "商品已上架。"
    } else {
        "商品已下架。"
    };
    Ok(Redirect::to(format!("/developer/plugins/{id}")).with("status", status))
}
