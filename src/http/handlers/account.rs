use laravel::{
    auth::{Auth, EmailVerification, InvalidVerificationLink, MustVerifyEmail},
    hash::Password,
    inertia::{self, Page, props},
    model::create,
    prelude::*,
    rate_limit::Limit,
    url::InvalidSignature,
    validation::invalid,
};

use super::developer::home;
use crate::models::User;

fn account(mode: &'static str, email: Option<String>) -> Page {
    inertia::render("Developer/Account", props! { mode, email })
}

pub mod registrations {
    use super::*;

    pub async fn create() -> Page {
        account("register", None)
    }

    #[laravel::input]
    #[validate(anyone)]
    pub struct Registration {
        #[validate(required, max_length(255))]
        name: String,
        #[transform(lowercase)]
        #[validate(required, email, max_length(255), unique(User::email))]
        email: String,
        #[validate(required, password, confirmed)]
        password: Password,
    }

    pub async fn store(
        auth: Auth<User>,
        verification: EmailVerification<User>,
        Valid(form): Valid<Registration>,
    ) -> laravel::Result<Redirect> {
        if form.name.chars().any(char::is_control) {
            invalid!(name => "姓名须为单行文本。");
        }
        let user = match create!(User {
            name: &form.name,
            email: &form.email,
            password: &form.password,
        })
        .await
        {
            Ok(user) => user,
            Err(error) if laravel::db::is_unique_violation(&error) => invalid!(email => "这个邮箱已注册，请登录。"),
            Err(error) => return Err(error),
        };
        auth.login(&user).await?;
        verification.send_link(&user).await?;
        Ok(redirect!(verification::notice))
    }
}

pub mod sessions {
    use super::*;

    #[laravel::auth::page(login)]
    pub async fn create() -> Page {
        account("login", None)
    }

    #[laravel::input]
    #[validate(anyone)]
    pub struct Login {
        #[transform(lowercase)]
        #[validate(required, email, max_length(255))]
        email: String,
        #[validate(required)]
        password: Password,
        #[serde(default)]
        remember: bool,
    }

    pub async fn store(auth: Auth<User>, Valid(form): Valid<Login>) -> laravel::Result<Redirect> {
        auth.attempt(&form.email, &form.password)
            .remember(form.remember)
            .throttle(Limit::per_minute(5))
            .await?;
        Ok(Redirect::intended(home, ()))
    }

    pub async fn destroy(auth: Auth<User>) -> laravel::Result<Redirect> {
        auth.logout().await?;
        inertia::clear_history()?;
        Ok(redirect!(create))
    }
}

pub mod verification {
    use super::*;

    #[laravel::auth::page(verification_notice)]
    pub async fn notice(Authenticated(user): Authenticated<User>) -> Response {
        if user.has_verified_email() {
            return Redirect::intended(home, ()).into_response();
        }
        account("verify", Some(user.email)).into_response()
    }

    pub async fn resend(
        Authenticated(user): Authenticated<User>,
        verification: EmailVerification<User>,
    ) -> laravel::Result<Redirect> {
        if user.has_verified_email() {
            return Ok(Redirect::intended(home, ()));
        }
        verification.send_link(&user).await?;
        Ok(redirect!(notice).with("status", "验证邮件已重新发送。"))
    }

    #[laravel::auth::page(verify_email)]
    pub async fn verify(verification: EmailVerification<User>) -> laravel::Result<Redirect> {
        if let Err(error) = verification.verify().await {
            if error.is::<InvalidSignature>() || error.is::<InvalidVerificationLink>() {
                return Ok(redirect!(notice).with("status", "链接已失效，请重发邮件。"));
            }
            return Err(error);
        }
        Ok(Redirect::intended(home, ()).with("status", "邮箱验证成功。"))
    }
}
