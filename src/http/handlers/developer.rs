use std::collections::BTreeSet;

use laravel::{
    db,
    inertia::{self, Page, props},
    model::{create, update},
    prelude::*,
    validation::{InvalidInput, invalid},
};
use serde_json::json;

use crate::{
    models::{Plugin, PluginPolicy, User, revision},
    release,
};

#[laravel::auth::page(home)]
pub async fn home(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    workspace(user, None).await
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    workspace(user, None).await
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Page> {
    let plugin = Plugin::owned_by(&user, id).await?;
    user.authorize(PluginPolicy::view, &plugin).await?;
    workspace(user, Some(plugin)).await
}

#[derive(serde::Serialize, db::FromRow)]
struct PluginSummary {
    id: u64,
    plugin_key: String,
    name: String,
    category: String,
    kind: String,
    access: String,
    price_cents: i64,
}

async fn workspace(user: User, plugin: Option<Plugin>) -> laravel::Result<Page> {
    let owner = user.id;
    let official = user.is_official();
    let can_publish_private = user.can_publish_private();
    let plugins = db::query!(
        "SELECT id,plugin_key,name,category,kind,access,price_cents FROM plugins
        WHERE owner_id={owner} AND (access<>'private' OR {can_publish_private})
            AND (plugin_key<>'photo' OR {official}) ORDER BY id DESC"
    )
    .select_as::<PluginSummary>()
    .await?;
    let versions = match &plugin {
        Some(selected) => revision::history(selected.id).await?,
        None => Vec::new(),
    };
    let plugin = plugin.map(|selected| {
        let mut data = json!(selected);
        data["has_release"] = json!(selected.restricted_revision_id.is_some());
        data
    });
    let can_publish_paid = user.can_publish_paid().await?;
    let user = super::access::account(&user).await?;
    Ok(inertia::render(
        "Developer/Workspace",
        props! {user, plugins, plugin, versions, can_publish_private, can_publish_paid, access_version => 1, theme_api => 1, theme_targets => crate::models::themes::TARGETS},
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct Profile {
    plugin_key: Option<String>,
    access: Option<String>,
    kind: Option<String>,
    price_cents: Option<i64>,
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, one_of(["business","extension","example"]))]
    category: String,
    #[validate(required, max_length(10000))]
    description: String,
    #[serde(default)]
    #[validate(max_items(256))]
    required: Vec<String>,
    #[serde(default)]
    #[validate(max_items(256))]
    optional: Vec<String>,
    #[serde(default)]
    default_enabled: bool,
}

pub async fn store(Authenticated(user): Authenticated<User>, Valid(form): Valid<Profile>) -> laravel::Result<Redirect> {
    let key = form.plugin_key.as_deref().unwrap_or_default();
    if release::validate_id(key).is_err() {
        invalid!(plugin_key => "插件 ID 须以英文字母开头，限 64 位英文字母、数字、短横线和下划线。");
    }
    let module = release::module_name(key);
    let kind = form.kind.as_deref().unwrap_or("plugin");
    let access = form.access.as_deref().unwrap_or("free");
    let reserved = module == "marketplace" || release::BUILTINS.iter().any(|id| release::module_name(id) == module);
    let gallery = key == "photo" && kind == "plugin" && access == "free" && user.is_official();
    if reserved && !gallery {
        invalid!(plugin_key => "此 ID 为官方插件保留，请更换。");
    }
    form.validate_metadata(key, kind)?;
    let price_cents = form.price_cents.unwrap_or(0);
    laravel::abort_unless(access != "private" || user.can_publish_private(), 403)?;
    laravel::abort_unless(access != "paid" || user.can_publish_paid().await?, 403)?;
    match access {
        "free" | "private" if price_cents == 0 => (),
        "paid" if (1..=99_999_999).contains(&price_cents) => (),
        "paid" => invalid!(price_cents => "请输入 0.01 至 999999.99 元的价格。"),
        "free" | "private" => invalid!(price_cents => "仅付费插件可以定价。"),
        _ => invalid!(access => "请选择免费、私有或付费。"),
    }
    if Plugin::query().filter(Plugin::module_name.eq(&module)).exists().await? {
        invalid!(plugin_key => "此 ID 或对应的模块名已被使用。");
    }
    let plugin = match create!(Plugin {
        owner_id: user.id,
        kind: kind,
        access: access,
        price_cents: price_cents,
        plugin_key: key,
        module_name: module,
        name: form.name,
        category: form.category,
        description: form.description,
        required: form.required,
        optional: form.optional,
        default_enabled: form.default_enabled,
    })
    .await
    {
        Err(error) if gallery && db::is_check_violation(&error) => {
            invalid!(plugin_key => "仅已验证的官方账号可发布图库。")
        }
        Ok(plugin) => plugin,
        Err(error) if db::is_unique_violation(&error) => invalid!(plugin_key => "此 ID 或对应的模块名已被使用。"),
        Err(error) => return Err(error),
    };
    Ok(redirect!(show, &plugin).with("status", "插件资料已创建。"))
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    request: Request,
) -> laravel::Result<Redirect> {
    let mut plugin = Plugin::owned_by(&user, id).await?;
    user.authorize(PluginPolicy::update, &plugin).await?;
    let form: Profile = request.validate().await?;
    if form.access.as_ref().is_some_and(|access| *access != plugin.access)
        || form.price_cents.is_some_and(|price| price != plugin.price_cents)
    {
        invalid!(access => "创建后不能更改访问方式和价格。");
    }
    if form.kind.as_deref().is_some_and(|kind| kind != plugin.kind) {
        invalid!(kind => "创建后不能更改插件类型。");
    }
    form.validate_metadata(&plugin.plugin_key, &plugin.kind)?;
    update!(plugin {
        name: form.name,
        category: form.category,
        description: form.description,
        required: form.required,
        optional: form.optional,
        default_enabled: form.default_enabled,
    })
    .await?;
    Ok(redirect!(show, &plugin).with("status", "插件资料已保存。"))
}

impl Profile {
    fn validate_metadata(&self, key: &str, kind: &str) -> laravel::Result<()> {
        let mut errors = InvalidInput::new();
        if !matches!(kind, "plugin" | "theme") {
            errors.add("kind", "请选择功能插件或主题。");
        }
        if kind == "theme" {
            if self.category != "extension"
                || !self.required.is_empty()
                || !self.optional.is_empty()
                || self.default_enabled
            {
                errors.add("kind", "主题不能带功能依赖或默认启用。");
            }
            if key.eq_ignore_ascii_case("pear") {
                errors.add("plugin_key", "内置主题 ID 已保留。");
            }
            if self.name.chars().count() > 64 {
                errors.add("name", "主题名称限 64 字。");
            }
            if self.description.chars().count() > 500 || self.description.chars().any(char::is_control) {
                errors.add("description", "主题介绍限 500 字单行文本。");
            }
        }
        if self
            .name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            errors.add("name", "名称须为单行文本。");
        }
        if self.description.contains('\0') {
            errors.add("description", "插件介绍包含无效字符。");
        }
        let mut seen = BTreeSet::from([release::module_name(key)]);
        for (field, ids) in [("required", &self.required), ("optional", &self.optional)] {
            for id in ids {
                if release::validate_id(id).is_err() {
                    errors.add(field, "请输入有效的依赖插件 ID。");
                    break;
                }
                if !seen.insert(release::module_name(id)) {
                    errors.add(field, "依赖不能重复或指向插件自身。");
                    break;
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors.into());
        }
        Ok(())
    }
}
