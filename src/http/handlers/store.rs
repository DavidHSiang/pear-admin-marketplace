use laravel::{
    head::{self, Head},
    inertia::{self, Page, props},
    prelude::*,
};

use crate::models::withdrawal;

pub async fn index() -> Page {
    head::merge(metadata(
        "插件市场",
        "按功能和项目数据库查找 Pear Admin Laravel 插件。",
        "/store",
    ));
    inertia::render(
        "Marketplace/Store",
        props! { catalogUrl => "/marketplace/catalog.json" },
    )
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
        return unavailable(StatusCode::NOT_FOUND);
    };
    head::merge(metadata(
        &format!("{} · 插件市场", plugin.name),
        &plugin.description,
        &format!("/store/plugins/{}", plugin.id),
    ));
    inertia::render("Marketplace/Show", props! { pluginId => id, catalog })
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
