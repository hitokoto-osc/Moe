mod prw;
mod vm;
use crate::registry::{Error, Result};
pub use prw::{ENCODING, Forwarder, MEDIA, Machine, VERSION, VERSION_HEADER};
use reqwest::{Client, redirect::Policy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, num::NonZeroU16, path::PathBuf, time::Duration};
use strum::{EnumString, IntoStaticStr};
use url::Url;
pub use vm::{Gateway, Series, TsdbReader, Window};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct Host(String);

impl Default for Host {
    fn default() -> Self {
        Self("127.0.0.1".to_owned())
    }
}

impl TryFrom<String> for Host {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        if value.is_empty() || value.len() > 253 {
            return Err(Error::Invalid);
        }
        if let Ok(ip) = value.parse::<IpAddr>() {
            let ok = match ip {
                IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
                IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local(),
            };
            if !ok {
                return Err(Error::Invalid);
            }
            return Ok(Self(value));
        }
        if !value.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && label
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
                && label
                    .bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphanumeric())
        }) {
            return Err(Error::Invalid);
        }
        let parsed = Url::parse(&format!("http://{value}:8428")).map_err(|_| Error::Invalid)?;
        let expected = value.to_ascii_lowercase();
        if !matches!(parsed.host(), Some(url::Host::Domain(domain)) if domain == expected)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.path() != "/"
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(Error::Invalid);
        }
        Ok(Self(value))
    }
}

impl Host {
    pub(crate) fn endpoint(&self, port: NonZeroU16, path: &str) -> String {
        if self.0.parse::<IpAddr>().is_ok_and(|ip| ip.is_ipv6()) {
            format!("http://[{}]:{port}{path}", self.0)
        } else {
            format!("http://{}:{port}{path}", self.0)
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    #[default]
    VictoriaMetrics,
    GreptimeDb,
}
#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub backend: Backend,
    #[schemars(with = "String")]
    pub host: Host,
    pub write_port: NonZeroU16,
    pub read_port: NonZeroU16,
    pub receipt: Option<PathBuf>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            backend: Backend::default(),
            host: Host::default(),
            write_port: NonZeroU16::new(8428).expect("constant port"),
            read_port: NonZeroU16::new(9081).expect("constant port"),
            receipt: None,
        }
    }
}
fn client() -> Result<Client> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| Error::Unavailable)
}

#[derive(Clone, Copy, EnumString, IntoStaticStr, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
enum Metric {
    #[strum(serialize = "hitokoto_site_requests_total")]
    Site,
    #[strum(serialize = "process_start_time_seconds")]
    Start,
    #[strum(serialize = "hitokoto_http_requests_total")]
    Http,
    #[strum(serialize = "hitokoto_http_request_duration_seconds_bucket")]
    Bucket,
    #[strum(serialize = "hitokoto_http_request_duration_seconds_count")]
    Count,
    #[strum(serialize = "hitokoto_http_request_duration_seconds_sum")]
    Sum,
    #[strum(serialize = "process_resident_memory_bytes")]
    Memory,
    #[strum(serialize = "hitokoto_bundle_updated_timestamp_seconds")]
    Updated,
    #[strum(serialize = "hitokoto_bundle_sentences")]
    Sentences,
    #[strum(serialize = "hitokoto_requests_checkpoint_age_seconds")]
    CheckpointAge,
    #[strum(serialize = "hitokoto_node_scrape_up")]
    ScrapeUp,
}
impl TryFrom<String> for Metric {
    type Error = strum::ParseError;
    fn try_from(v: String) -> std::result::Result<Self, Self::Error> {
        v.parse()
    }
}
const JOB: &str = "hitokoto";

#[cfg(test)]
mod tests {
    use super::Host;
    use std::num::NonZeroU16;

    #[test]
    fn tsdb_host_accepts_loopback_private_ip_and_service_names() {
        let port = NonZeroU16::new(8428).unwrap();
        assert_eq!(
            Host::try_from("127.0.0.1".to_owned())
                .unwrap()
                .endpoint(port, "/api/v1/write"),
            "http://127.0.0.1:8428/api/v1/write"
        );
        assert_eq!(
            Host::try_from("::1".to_owned())
                .unwrap()
                .endpoint(port, "/api/v1/export"),
            "http://[::1]:8428/api/v1/export"
        );
        assert_eq!(
            Host::try_from("172.18.0.2".to_owned())
                .unwrap()
                .endpoint(port, "/api/v1/write"),
            "http://172.18.0.2:8428/api/v1/write"
        );
        assert_eq!(
            Host::try_from("victoriametrics".to_owned())
                .unwrap()
                .endpoint(port, "/api/v1/export"),
            "http://victoriametrics:8428/api/v1/export"
        );
        assert_eq!(
            Host::try_from("vm-read.center.internal".to_owned())
                .unwrap()
                .endpoint(port, "/api/v1/write"),
            "http://vm-read.center.internal:8428/api/v1/write"
        );
    }

    #[test]
    fn tsdb_host_rejects_public_unspecified_and_malformed_values() {
        for bad in [
            "",
            "0.0.0.0",
            "::",
            "8.8.8.8",
            "134744072",
            "0x08080808",
            "http://victoriametrics",
            "victoriametrics:8428",
            "user@victoriametrics",
            "victoriametrics/evil",
            "victoriametrics?x=1",
            "-bad",
            "bad-",
            "bad..host",
        ] {
            assert!(
                Host::try_from(bad.to_owned()).is_err(),
                "{bad} must be rejected as tsdb.host"
            );
        }
    }
}
