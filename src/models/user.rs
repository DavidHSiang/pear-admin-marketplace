use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::db;
use laravel::hash::PasswordHash;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

#[model]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[default]
    #[serde(skip)]
    pub role: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl User {
    pub fn is_official(&self) -> bool {
        self.email_verified_at.is_some() && self.role == "official"
    }

    pub fn can_publish_private(&self) -> bool {
        self.is_official()
    }

    // Upload validation and ZIP verification may outlive an account role change.
    pub(crate) async fn lock_verified(&self, tx: &mut db::Transaction<'_>) -> laravel::Result<Self> {
        let id = self.id;
        db::query!(
            tx,
            "SELECT * FROM users WHERE id={id} AND email_verified_at IS NOT NULL FOR SHARE"
        )
        .select_one_as::<Self>()
        .await?
        .ok_or_else(|| laravel::abort(404))
    }

    pub async fn can_publish_paid(&self) -> laravel::Result<bool> {
        let id = self.id;
        Ok(db::query!("SELECT id FROM paid_publishers WHERE id={id}")
            .scalar::<u64>()
            .await?
            .is_some())
    }

    pub fn is_reviewer(&self) -> bool {
        self.email_verified_at.is_some() && self.role == "reviewer"
    }

    pub fn is_operator(&self) -> bool {
        self.email_verified_at.is_some() && self.role == "operator"
    }
}

impl From<&User> for laravel::mail::Address {
    fn from(user: &User) -> Self {
        Self::new(&user.email).with_name(&user.name)
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }
}
