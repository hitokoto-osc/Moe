use crate::registry::{Error, Result, model::Fingerprint};
use axum::http::{HeaderValue, uri::Scheme};
use config::{Config, Environment, File};
use ipnet::Ipv4Net;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, num::NonZeroU16, path::PathBuf};
use strum::{EnumString, IntoStaticStr};
use url::Url;

#[derive(Clone, Copy, EnumString, IntoStaticStr)]
pub enum Secret {
    #[strum(serialize = "MOE_NEXT_GATEWAY_KEY")]
    GatewayKey,
    #[strum(serialize = "MOE_NEXT_PROBE_PEM")]
    ProbePem,
    #[strum(serialize = "MOE_NEXT_ISSUER_CA_PEM")]
    IssuerCaPem,
}
impl Secret {
    pub fn read(self) -> Option<zeroize::Zeroizing<String>> {
        let key: &'static str = self.into();
        std::env::var_os(key).map(|s| zeroize::Zeroizing::new(s.into_string().unwrap_or_default()))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct AdminOrigin(String);
impl TryFrom<String> for AdminOrigin {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        let url = Url::parse(&value).map_err(|_| Error::Invalid)?;
        if Scheme::HTTPS.as_str() != url.scheme() || url.origin().ascii_serialization() != value {
            return Err(Error::Invalid);
        }
        Ok(Self(value))
    }
}
impl AdminOrigin {
    pub fn accepts(&self, origin: &HeaderValue) -> bool {
        self.0.as_bytes() == origin.as_bytes()
    }
}

#[derive(Clone, Copy, EnumString)]
#[strum(serialize_all = "lowercase")]
enum Driver {
    Sqlite,
    #[strum(serialize = "postgres", serialize = "postgresql")]
    Postgres,
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct DatabaseUrl(zeroize::Zeroizing<String>);
impl TryFrom<String> for DatabaseUrl {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        let url = Url::parse(&value).map_err(|_| Error::Invalid)?;
        let driver = url.scheme().parse::<Driver>().map_err(|_| Error::Invalid)?;
        if !value.starts_with(&format!("{}://", url.scheme()))
            || url.cannot_be_a_base()
            || url.fragment().is_some()
            || (url.host().is_none() && url.path().is_empty())
            || (matches!(driver, Driver::Postgres) && url.host().is_none())
        {
            return Err(Error::Invalid);
        }
        Ok(Self(zeroize::Zeroizing::new(value)))
    }
}
impl DatabaseUrl {
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) issuer: Option<crate::issuer::Authority>,
    #[serde(default)]
    pub tsdb: crate::tsdb::Settings,
    pub public: Listener,
    pub internal: InternalListener,
    #[schemars(with = "String", regex(pattern = "^(sqlite|postgres|postgresql)://.+"))]
    pub database: DatabaseUrl,
    pub security: Security,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listener {
    pub host: IpAddr,
    pub port: NonZeroU16,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InternalListener {
    pub host: IpAddr,
    pub port: NonZeroU16,
    #[serde(default)]
    pub allow_non_loopback: bool,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Security {
    #[schemars(with = "String")]
    pub origin: AdminOrigin,
    #[schemars(with = "String")]
    pub allowed_cidr: Ipv4Net,
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub additional_cidrs: Vec<Ipv4Net>,
    pub probe_ca: Option<PathBuf>,
    #[schemars(with = "Option<String>")]
    pub central_fingerprint: Option<Fingerprint>,
}
fn allowed_internal_host(host: IpAddr, allow_non_loopback: bool) -> bool {
    if host.is_loopback() {
        return true;
    }
    if !allow_non_loopback {
        return false;
    }
    match host {
        IpAddr::V4(v4) => v4.is_unspecified() || v4.is_private(),
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_unique_local(),
    }
}
pub fn load() -> Result<Settings> {
    let env = std::env::vars_os()
        .filter_map(|(key, value)| {
            let key = key.into_string().ok()?;
            if !key.starts_with("MOE_NEXT_") || key.parse::<Secret>().is_ok() {
                return None;
            }
            Some((key, value.into_string().ok()?))
        })
        .collect();
    let mut settings: Settings = Config::builder()
        .add_source(File::with_name("config.yml"))
        .add_source(
            Environment::with_prefix("MOE_NEXT")
                .prefix_separator("_")
                .separator("__")
                .source(Some(env)),
        )
        .build()
        .and_then(Config::try_deserialize)
        .map_err(|_| Error::Invalid)?;
    if !allowed_internal_host(settings.internal.host, settings.internal.allow_non_loopback) {
        return Err(Error::Invalid);
    }
    settings.issuer = crate::issuer::Authority::load()?;
    Ok(settings)
}
pub fn schema() -> Result<String> {
    serde_json::to_string_pretty(&schemars::schema_for!(Settings)).map_err(|_| Error::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::allowed_internal_host;
    use std::net::IpAddr;

    #[test]
    fn internal_listener_requires_opt_in_for_non_loopback_and_rejects_public_ips() {
        for addr in ["127.0.0.1", "::1"] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(allowed_internal_host(ip, false));
            assert!(allowed_internal_host(ip, true));
        }
        for addr in [
            "0.0.0.0",
            "::",
            "10.24.0.5",
            "172.18.0.2",
            "192.168.1.10",
            "fd00::1",
        ] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(
                !allowed_internal_host(ip, false),
                "{addr} must fail closed by default"
            );
            assert!(
                allowed_internal_host(ip, true),
                "{addr} should be allowed with opt-in"
            );
        }
        for addr in ["8.8.8.8", "1.1.1.1", "2001:4860:4860::8888"] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(!allowed_internal_host(ip, false));
            assert!(
                !allowed_internal_host(ip, true),
                "{addr} public IP must stay rejected"
            );
        }
    }
}
