use super::User;
use laravel::{
    auth::{Access, policy},
    db::Json,
    model::{BelongsTo, Faker, IntoCreate, create, factory, model},
    time::Timestamp,
};

#[model]
pub struct Plugin {
    pub id: u64,
    #[serde(skip)]
    pub owner_id: u64,
    pub plugin_key: String,
    #[serde(skip)]
    pub module_name: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub required: Json<Vec<String>>,
    pub optional: Json<Vec<String>>,
    pub default_enabled: bool,
    #[default]
    pub kind: String,
    #[default]
    pub access: String,
    #[default]
    pub price_cents: i64,
    #[default]
    pub listed: bool,
    #[serde(skip)]
    pub restricted_revision_id: Option<u64>,
    #[serde(skip)]
    pub created_at: Timestamp,
    #[serde(skip)]
    pub updated_at: Timestamp,
    #[belongs_to]
    pub owner: BelongsTo<User>,
}

impl Plugin {
    pub async fn owned_by(user: &User, id: u64) -> laravel::Result<Self> {
        if id > i64::MAX as u64 {
            return Err(laravel::abort(404));
        }
        Self::query()
            .filter(Self::owner_id.eq(user.id) & Self::id.eq(id))
            .first_or_fail()
            .await
    }
}

pub struct PluginPolicy;

#[policy]
impl PluginPolicy {
    pub fn view(user: &User, plugin: &Plugin) -> Access {
        Self::owned_by(user, plugin)
    }
    pub async fn update(user: &User, plugin: &Plugin) -> laravel::Result<Access> {
        if plugin.access == "paid" && !user.can_publish_paid().await? {
            return Ok(Access::deny_as_not_found());
        }
        Ok(Self::owned_by(user, plugin))
    }
}

impl PluginPolicy {
    fn owned_by(user: &User, plugin: &Plugin) -> Access {
        if plugin.owner_id == user.id
            && user.email_verified_at.is_some()
            && (plugin.plugin_key != "photo" || user.is_official())
            && (plugin.access != "private" || user.can_publish_private())
        {
            Access::allow()
        } else {
            Access::deny_as_not_found()
        }
    }
}

#[factory(Plugin)]
pub struct PluginFactory;

impl PluginFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Plugin> {
        let key = format!("plugin{}", fake.unique().alphanumeric(12));
        create!(Plugin {
            owner: User::factory(),
            plugin_key: &key,
            module_name: crate::release::module_name(&key),
            name: fake.name(),
            category: "example",
            description: fake.sentence(),
            required: Vec::<String>::new(),
            optional: Vec::<String>::new(),
            default_enabled: false,
        })
    }
}
