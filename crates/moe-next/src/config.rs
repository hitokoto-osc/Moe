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
}
impl Secret {
    pub fn read(self) -> Option<zeroize::Zeroizing<String>> {
        let key: &'static str = self.into();
        std::env::var(key).ok().map(zeroize::Zeroizing::new)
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
    #[serde(default)]
    pub tsdb: crate::tsdb::Settings,
    pub public: Listener,
    pub internal: Listener,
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
    let settings: Settings = Config::builder()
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
    if !settings.internal.host.is_loopback() {
        return Err(Error::Invalid);
    }
    Ok(settings)
}
pub fn schema() -> Result<String> {
    serde_json::to_string_pretty(&schemars::schema_for!(Settings)).map_err(|_| Error::Unavailable)
}
