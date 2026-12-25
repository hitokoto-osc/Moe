mod diagnostic;

use crate::registry::{Error, Result, model::Fingerprint};
use axum::http::{HeaderValue, uri::Scheme};
use base64::{Engine, engine::general_purpose::STANDARD};
use config::{Config, Environment, File};
pub(crate) use diagnostic::Field;
pub use diagnostic::{StartupError, StartupResult};
use ipnet::Ipv4Net;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, num::NonZeroU16, path::PathBuf};
use strum::{EnumString, IntoStaticStr};
use url::Url;
use zeroize::Zeroizing;

const ENV_PREFIX: &str = "MOE_NEXT_";

#[derive(Clone, Copy, EnumString, IntoStaticStr, strum::EnumMessage)]
pub enum Secret {
    #[strum(
        serialize = "MOE_NEXT_GATEWAY_KEY",
        message = "expected 64 lowercase hex characters"
    )]
    GatewayKey,
    #[strum(
        serialize = "MOE_NEXT_PROBE_PEM",
        message = "expected a PEM certificate chain and matching private key paired with MOE_NEXT_PROBE_CA_PEM or security.probe_ca"
    )]
    ProbePem,
    #[strum(
        serialize = "MOE_NEXT_PROBE_CA_PEM",
        message = "expected a PEM bundle of trusted snapshot CA certificates"
    )]
    ProbeCaPem,
    #[strum(
        serialize = "MOE_NEXT_ISSUER_CA_PEM",
        message = "expected a valid intermediate CA chain and one matching PKCS#8 private key"
    )]
    IssuerCaPem,
}
impl Secret {
    pub(crate) fn read(self) -> StartupResult<Option<Zeroizing<String>>> {
        let key: &'static str = self.into();
        let Some(raw) = std::env::var_os(key) else {
            return Ok(None);
        };
        let value = env_value(raw).ok_or_else(|| self.invalid())?;
        Ok(Some(match self {
            Self::GatewayKey => value,
            Self::ProbeCaPem if value.is_empty() => return Ok(None),
            Self::ProbePem | Self::ProbeCaPem | Self::IssuerCaPem => {
                normalize_pem(value).ok_or_else(|| self.invalid())?
            }
        }))
    }
}

// Some env_file readers preserve the delimiters. Remove at most one matched
// pair in place, before decoding PEM, without copying the enclosed credential.
fn env_value(raw: std::ffi::OsString) -> Option<Zeroizing<String>> {
    let mut value = Zeroizing::new(raw.into_string().ok()?);
    let start = value.len() - value.trim_start().len();
    let trimmed = value.trim();
    let quotes = match trimmed.as_bytes() {
        [b'"', .., b'"'] | [b'\'', .., b'\''] => 1,
        [b'"' | b'\'', ..] | [.., b'"' | b'\''] => return None,
        _ => 0,
    };
    let end = start + trimmed.len() - quotes;
    value.truncate(end);
    value.drain(..start + quotes);
    Some(value)
}

pub(crate) const PEM_BEGIN: &str = "-----BEGIN ";
fn normalize_pem(value: Zeroizing<String>) -> Option<Zeroizing<String>> {
    if !value.trim_start().starts_with(PEM_BEGIN) {
        let mut decoded = Zeroizing::new(Vec::new());
        STANDARD.decode_vec(value.as_bytes(), &mut decoded).ok()?;
        let pem = std::str::from_utf8(&decoded).ok()?;
        return pem
            .trim_start()
            .starts_with(PEM_BEGIN)
            .then(|| Zeroizing::new(pem.to_owned()));
    }
    if value.contains(['\r', '\n']) || !value.contains(r"\n") {
        return Some(value);
    }
    // Only expand the two line separators. All intermediate buffers are zeroized.
    let mut result = Zeroizing::new(String::with_capacity(value.len()));
    for line in value.split_inclusive(r"\n") {
        if let Some(text) = line.strip_suffix(r"\n") {
            result.push_str(text.strip_suffix(r"\r").unwrap_or(text));
            result.push('\n');
        } else {
            result.push_str(line);
        }
    }
    Some(result)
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
pub struct DatabaseUrl {
    value: Zeroizing<String>,
    pub(crate) sqlite_file: Option<PathBuf>,
}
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
        // Use the same URL parser as the driver so query strings and escaped
        // filenames resolve identically when creating the parent directory.
        let sqlite_file = if matches!(driver, Driver::Sqlite)
            && !url.query_pairs().any(|(k, v)| k == "mode" && v == "memory")
        {
            let options = value
                .parse::<sea_orm::sqlx::sqlite::SqliteConnectOptions>()
                .map_err(|_| Error::Invalid)?;
            Some(options.get_filename().to_owned())
        } else {
            None
        };
        Ok(Self {
            value: Zeroizing::new(value),
            sqlite_file,
        })
    }
}
impl DatabaseUrl {
    pub(crate) fn expose(&self) -> &str {
        &self.value
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) issuer: Option<crate::issuer::Authority>,
    #[serde(default)]
    pub(crate) logging: crate::logging::Settings,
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
pub fn load() -> StartupResult<Settings> {
    let mut env = std::collections::HashMap::new();
    for (key, value) in std::env::vars_os() {
        let Ok(key) = key.into_string() else { continue };
        let Some(suffix) = key.strip_prefix(ENV_PREFIX) else {
            continue;
        };
        if key.parse::<Secret>().is_ok() {
            continue;
        }
        let mut value = env_value(value).ok_or_else(|| {
            suffix
                .to_ascii_lowercase()
                .replace("__", ".")
                .parse::<Field>()
                .unwrap_or(Field::File)
                .problem("expected a UTF-8 environment value with balanced outer quotes")
        })?;
        env.insert(key, std::mem::take(&mut *value));
    }
    let source = Config::builder()
        .add_source(File::with_name("config.yml"))
        .add_source(
            Environment::with_prefix(ENV_PREFIX.trim_end_matches('_'))
                .prefix_separator("_")
                .separator("__")
                .source(Some(env)),
        )
        .build()
        .map_err(|_| Field::File.invalid())?;
    let mut settings: Settings =
        serde_path_to_error::deserialize(source).map_err(StartupError::decode)?;
    if !allowed_internal_host(settings.internal.host, settings.internal.allow_non_loopback) {
        return Err(Field::InternalHost.invalid());
    }
    settings.logging.validate()?;
    settings.issuer = crate::issuer::Authority::load()?;
    Ok(settings)
}
/// Template checks may omit runtime credentials. Validate any that are supplied.
pub fn check() -> StartupResult<()> {
    let settings = load()?;
    crate::Probe::check_config(&settings.security)?;
    if let Some(raw) = Secret::GatewayKey.read()? {
        crate::http::Gateway::new(
            raw,
            settings.security.origin,
            settings.security.central_fingerprint,
        )
        .map_err(|_| Secret::GatewayKey.invalid())?;
    }
    Ok(())
}

pub fn schema() -> Result<String> {
    serde_json::to_string_pretty(&schemars::schema_for!(Settings)).map_err(|_| Error::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::{Secret, Settings, StartupError, allowed_internal_host, env_value, normalize_pem};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::net::IpAddr;
    use zeroize::Zeroizing;

    #[test]
    fn env_delimiters_are_trimmed_once_without_unescaping_contents() {
        for (input, expected) in [
            ("  unquoted\t", "unquoted"),
            ("  'quoted' \n", "quoted"),
            ("\" 'nested' \"", " 'nested' "),
            ("\"'nested'\"", "'nested'"),
            ("'a\"b'", "a\"b"),
            ("\"\"", ""),
            (" \t ", ""),
            ("　'配置'　", "配置"),
        ] {
            assert_eq!(env_value(input.into()).unwrap().as_str(), expected);
        }
        for input in ["\"", "'", "'partial", "partial\"", "'mixed\""] {
            assert!(env_value(input.into()).is_none());
        }
    }

    #[test]
    fn pem_transport_preserves_multiline_and_expands_only_single_line_separators() {
        let pem = "-----BEGIN CERTIFICATE-----\nTEST\n-----END CERTIFICATE-----\n";
        for text in [
            pem.to_owned(),
            pem.replace('\n', r"\n"),
            pem.replace('\n', r"\r\n"),
            STANDARD.encode(pem),
        ] {
            assert_eq!(normalize_pem(Zeroizing::new(text)).unwrap().as_str(), pem);
        }
        let mixed = pem.replacen('\n', r"\n", 1);
        assert_eq!(
            normalize_pem(Zeroizing::new(mixed.clone()))
                .unwrap()
                .as_str(),
            mixed
        );
        for bad in [
            "not-base64!".to_owned(),
            STANDARD.encode("not PEM"),
            STANDARD.encode([0xff]),
        ] {
            assert!(normalize_pem(Zeroizing::new(bad)).is_none());
        }
    }

    #[test]
    fn decode_errors_discard_untrusted_values_and_keys() {
        for yaml in [
            "database: redaction-marker",
            "security: {origin: redaction-marker}",
            "redaction-marker: true",
        ] {
            let source = config::Config::builder()
                .add_source(config::File::from_str(yaml, config::FileFormat::Yaml))
                .build()
                .unwrap();
            let Err(error) = serde_path_to_error::deserialize::<_, Settings>(source) else {
                panic!("invalid configuration accepted");
            };
            let error = StartupError::decode(error);
            assert!(!format!("{error:?} {error}").contains("redaction-marker"));
        }
    }

    #[test]
    fn secret_diagnostics_only_contain_the_static_name_and_hint() {
        for secret in [
            Secret::GatewayKey,
            Secret::ProbePem,
            Secret::ProbeCaPem,
            Secret::IssuerCaPem,
        ] {
            let name: &'static str = secret.into();
            assert!(
                secret
                    .invalid()
                    .to_string()
                    .starts_with(&format!("invalid config: {name} (expected "))
            );
        }
    }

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
