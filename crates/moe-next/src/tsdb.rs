mod prw;
mod vm;
use crate::registry::{Error, Result};
pub use prw::{ENCODING, Forwarder, MEDIA, Machine, VERSION, VERSION_HEADER};
use reqwest::{Client, redirect::Policy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU16, path::PathBuf, time::Duration};
use strum::{EnumString, IntoStaticStr};
pub use vm::{Gateway, Series, TsdbReader, Window};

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
    pub write_port: NonZeroU16,
    pub read_port: NonZeroU16,
    pub receipt: Option<PathBuf>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            backend: Backend::default(),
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
}
impl TryFrom<String> for Metric {
    type Error = strum::ParseError;
    fn try_from(v: String) -> std::result::Result<Self, Self::Error> {
        v.parse()
    }
}
const JOB: &str = "hitokoto";
