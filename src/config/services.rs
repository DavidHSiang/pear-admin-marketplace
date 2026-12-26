use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Sentry {
    #[env("SENTRY_DSN")]
    pub dsn: Option<String>,
}

#[derive(Clone, Section)]
pub(crate) struct Website {
    #[env("MARKET_SITE_MODE")]
    pub enabled: Option<bool>,
    #[env("MARKET_TRUST_LOOPBACK_PROXY")]
    pub trust_loopback_proxy: Option<bool>,
}

#[derive(Clone, Section)]
pub(crate) struct MarketFrames {
    #[env("MARKET_FRAME_ANCESTORS")]
    ancestors: Option<String>,
}

impl MarketFrames {
    pub(crate) fn allowed_origins(&self, environment: &str) -> Option<String> {
        let origins = self.ancestors.as_deref()?;
        let local = matches!(environment, "local" | "testing");
        origins
            .split(',')
            .all(|origin| valid_origin(origin, local))
            .then(|| origins.replace(',', " "))
    }
}

fn valid_origin(origin: &str, local: bool) -> bool {
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    if url.origin().ascii_serialization() != origin || url.port() == Some(0) {
        return false;
    }

    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => {
            if !name.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
            }) {
                return false;
            }
            name == "localhost"
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => return false,
    };
    url.scheme() == "https" || (local && loopback && url.scheme() == "http" && url.port().is_some())
}

#[cfg(test)]
mod tests {
    use super::MarketFrames;

    #[test]
    fn loopback_http_is_limited_to_local_and_testing() {
        let frames = MarketFrames {
            ancestors: Some("http://127.0.0.1:32123".into()),
        };
        for environment in ["local", "testing"] {
            assert_eq!(frames.allowed_origins(environment), frames.ancestors);
        }
        for environment in ["production", "staging"] {
            assert!(frames.allowed_origins(environment).is_none());
        }
    }
}
