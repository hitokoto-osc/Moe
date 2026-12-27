//! Startup errors never retain the parser error, arbitrary keys or input values.
use super::{ENV_PREFIX, Secret};
use crate::registry::Error;
use config::ConfigError;
use std::fmt;
use strum::{EnumMessage, EnumString, IntoStaticStr};

pub type StartupResult<T> = Result<T, StartupError>;

#[derive(Debug)]
pub struct StartupError(Cause);

#[derive(Debug)]
enum Cause {
    Configuration { name: String, hint: &'static str },
    Database(migration::DatabaseFailure),
    Runtime(Error),
}

impl From<migration::DatabaseFailure> for StartupError {
    fn from(error: migration::DatabaseFailure) -> Self {
        Self(Cause::Database(error))
    }
}

impl From<Error> for StartupError {
    fn from(error: Error) -> Self {
        Self(Cause::Runtime(error))
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Cause::Configuration { name, hint } => write!(f, "invalid config: {name} ({hint})"),
            Cause::Database(error) => {
                write!(f, "invalid config: {} ({error})", Field::Database.name())
            }
            Cause::Runtime(error) => f.write_str(error.code()),
        }
    }
}
impl std::error::Error for StartupError {}

#[derive(Clone, Copy, EnumString, IntoStaticStr, EnumMessage)]
pub(crate) enum Field {
    #[strum(
        serialize = "config.yml",
        message = "expected a readable YAML configuration file"
    )]
    File,
    #[strum(serialize = "logging", message = "expected logging settings")]
    Logging,
    #[strum(
        serialize = "logging.level",
        message = "expected trace, debug, info, warn or error"
    )]
    LogLevel,
    #[strum(serialize = "logging.format", message = "expected text or json")]
    LogFormat,
    #[strum(serialize = "logging.stdout", message = "expected true or false")]
    LogStdout,
    #[strum(serialize = "logging.file", message = "expected file logging settings")]
    LogFile,
    #[strum(serialize = "logging.file.enabled", message = "expected true or false")]
    LogFileEnabled,
    #[strum(
        serialize = "logging.file.dir",
        message = "expected a readable and writable log directory"
    )]
    LogDir,
    #[strum(
        serialize = "logging.file.max_files",
        message = "expected a file count from 1 to 65535"
    )]
    LogMaxFiles,
    #[strum(
        serialize = "public",
        message = "expected a public listener with host and port"
    )]
    Public,
    #[strum(serialize = "public.host", message = "expected an IP address")]
    PublicHost,
    #[strum(serialize = "public.port", message = "expected a port from 1 to 65535")]
    PublicPort,
    #[strum(
        serialize = "internal",
        message = "expected a control listener with host and port"
    )]
    Internal,
    #[strum(
        serialize = "ingest.listen",
        message = "expected an ingest IP address and nonzero port"
    )]
    Ingest,
    #[strum(
        serialize = "internal.host",
        message = "expected a loopback IP, or an explicitly enabled private or wildcard bind address"
    )]
    InternalHost,
    #[strum(
        serialize = "internal.port",
        message = "expected a port from 1 to 65535"
    )]
    InternalPort,
    #[strum(
        serialize = "internal.allow_non_loopback",
        message = "expected true or false"
    )]
    AllowNonLoopback,
    #[strum(
        serialize = "database",
        message = "expected a sqlite://, postgres:// or postgresql:// URL"
    )]
    Database,
    #[strum(
        serialize = "security",
        message = "expected security settings with an origin"
    )]
    Security,
    #[strum(
        serialize = "security.origin",
        message = "expected an HTTPS origin without a path or trailing slash"
    )]
    Origin,
    #[strum(serialize = "security.allowed_cidr", message = "expected an IPv4 CIDR")]
    AllowedCidr,
    #[strum(
        serialize = "security.additional_cidrs",
        message = "expected a list of IPv4 CIDRs"
    )]
    AdditionalCidrs,
    #[strum(
        serialize = "security.probe_ca",
        message = "expected a readable CA certificate file or MOE_PROBE_CA_PEM paired with MOE_PROBE_PEM"
    )]
    ProbeCa,
    #[strum(
        serialize = "security.central_fingerprint",
        message = "expected 64 lowercase hex characters"
    )]
    CentralFingerprint,
    #[strum(serialize = "tsdb", message = "expected time-series database settings")]
    Tsdb,
    #[strum(
        serialize = "tsdb.backend",
        message = "expected victoria_metrics or greptime_db"
    )]
    Backend,
    #[strum(
        serialize = "tsdb.host",
        message = "expected a loopback or private IP address or DNS hostname without a scheme or port"
    )]
    TsdbHost,
    #[strum(
        serialize = "tsdb.write_port",
        message = "expected a port from 1 to 65535"
    )]
    WritePort,
    #[strum(
        serialize = "tsdb.read_port",
        message = "expected a port from 1 to 65535"
    )]
    ReadPort,
    #[strum(
        serialize = "tsdb.receipt",
        message = "expected a publication receipt file path"
    )]
    Receipt,
}

impl Field {
    fn name(self) -> String {
        let path: &'static str = self.into();
        let key = format!(
            "{ENV_PREFIX}{}",
            path.to_ascii_uppercase().replace('.', "__")
        );
        if !matches!(self, Self::File) && moe_env::is_set(&key) {
            key
        } else {
            path.to_owned()
        }
    }

    pub(crate) fn problem(self, hint: &'static str) -> StartupError {
        StartupError(Cause::Configuration {
            name: self.name(),
            hint,
        })
    }

    pub(crate) fn invalid(self) -> StartupError {
        self.problem(self.get_message().unwrap_or("invalid field"))
    }
}

impl Secret {
    pub(crate) fn invalid(self) -> StartupError {
        let key: &'static str = self.into();
        StartupError(Cause::Configuration {
            name: key.to_owned(),
            hint: self.get_message().unwrap_or("invalid credential"),
        })
    }
}

impl StartupError {
    pub(super) fn decode(error: serde_path_to_error::Error<ConfigError>) -> Self {
        // Missing fields have no input token, so the tracked path stops at their parent.
        // config attaches the full path to NotFound. Only emit names in our schema.
        let path = error.path().to_string();
        let field = match error.inner() {
            ConfigError::NotFound(key) => key
                .parse::<Field>()
                .ok()
                .or_else(|| format!("{path}.{key}").parse().ok()),
            _ => None,
        }
        .or_else(|| path.split('[').next()?.parse().ok());
        field.map(Field::invalid).unwrap_or_else(|| {
            Field::File
                .problem("unknown field or invalid structure, check config.yml and MOE_* overrides")
        })
    }
}
