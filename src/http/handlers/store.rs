use laravel::{
    head::{self, Head},
    inertia::{self, Page, props},
    prelude::*,
};

use crate::models::{access, withdrawal};

pub async fn index() -> laravel::Result<Page> {
    head::merge(metadata(
        "插件市场",
        "按功能和项目数据库查找 Pear Admin Laravel 插件。",
        "/store",
    ));
    let offers = access::offers(None).await?;
    Ok(inertia::render(
        "Marketplace/Store",
        props! { catalogUrl => "/marketplace/catalog.json", offers },
    ))
}

pub async fn themes(request: Request) -> laravel::Result<Page> {
    let standalone = request.path() == "/marketplace/themes";
    let themes = crate::models::themes::catalog(true).await?;
    head::merge(metadata(
        "主题市场",
        "预览和下载 Pear Admin Laravel 前台、后台及全站主题。",
        request.path(),
    ));
    Ok(inertia::render("Marketplace/Themes", props! {themes,standalone}))
}

pub async fn show(Params(id): Params<String>) -> Page {
    let catalog = match withdrawal::current_with_catalog().await {
        Ok(Some((_, catalog))) => catalog,
        Ok(None) => return unavailable(StatusCode::NOT_FOUND),
        Err(error) => {
            laravel::report(error);
            return unavailable(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    let Some(plugin) = catalog.plugins.iter().find(|plugin| plugin.id == id) else {
        return paid_detail(id, false).await;
    };
    head::merge(metadata(
        &format!("{} · 插件市场", plugin.name),
        &plugin.description,
        &format!("/store/plugins/{}", plugin.id),
    ));
    inertia::render("Marketplace/Show", props! { pluginId => id, catalog })
}

pub async fn standalone(Params(id): Params<String>) -> Page {
    paid_detail(id, true).await
}

async fn paid_detail(id: String, standalone: bool) -> Page {
    let base = if standalone { "marketplace" } else { "store" };
    let offer = match access::offers(Some(&id)).await {
        Ok(mut offers) => match offers.pop() {
            Some(offer) => offer,
            None => return unavailable(StatusCode::NOT_FOUND),
        },
        Err(error) => {
            laravel::report(error);
            return unavailable(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    head::merge(metadata(
        &format!("{} · 插件市场", offer.name),
        &offer.description,
        &format!("/{base}/plugins/{id}"),
    ));
    inertia::render("Marketplace/Show", props! {pluginId => id, offer, standalone})
}

fn metadata(title: &str, description: &str, path: &str) -> Head {
    let config = laravel::config();
    let origin = config.app.url.trim_end_matches('/');
    Head::new()
        .exact_title(format!("{title} · Pear Admin Laravel"))
        .description(description)
        .canonical_url(format!("{origin}{path}"))
}

fn unavailable(status: StatusCode) -> Page {
    inertia::render("Marketplace/Show", props! { problem => status.as_u16() }).with_status(status)
}
