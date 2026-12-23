use crate::registry::{Error, Result, model::Fingerprint};
use config::{Config, Environment, File};
use ipnet::Ipv4Net;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, num::NonZeroU16, path::PathBuf};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub public: Listener,
    pub internal: Listener,
    pub database: PathBuf,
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
    pub origin: String,
    #[schemars(with = "String")]
    pub allowed_cidr: Ipv4Net,
    pub probe_ca: Option<PathBuf>,
    #[schemars(with = "Option<String>")]
    pub central_fingerprint: Option<Fingerprint>,
}
pub fn load() -> Result<Settings> {
    let env = std::env::vars()
        .filter(|(k, _)| {
            k.starts_with("MOE_NEXT_")
                && !matches!(k.as_str(), "MOE_NEXT_GATEWAY_KEY" | "MOE_NEXT_PROBE_PEM")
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
    let origin = &settings.security.origin;
    let url = reqwest::Url::parse(origin).map_err(|_| Error::Invalid)?;
    if !settings.internal.host.is_loopback()
        || url.scheme() != "https"
        || url.origin().ascii_serialization() != *origin
    {
        return Err(Error::Invalid);
    }
    Ok(settings)
}
pub fn schema() -> Result<String> {
    serde_json::to_string_pretty(&schemars::schema_for!(Settings)).map_err(|_| Error::Unavailable)
}
