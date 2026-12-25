use crate::config::{Field, StartupResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{fs, io, num::NonZeroU16, path::PathBuf};
use strum::EnumString;
use tracing_appender::{
    non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard},
    rolling,
};
use tracing_subscriber::{
    filter::Targets,
    fmt::{
        self,
        writer::{BoxMakeWriter, MakeWriterExt},
    },
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

#[derive(Clone, Copy, Default, EnumString, Serialize, JsonSchema)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
enum Level {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl From<Level> for tracing::Level {
    fn from(level: Level) -> Self {
        match level {
            Level::Trace => Self::TRACE,
            Level::Debug => Self::DEBUG,
            Level::Info => Self::INFO,
            Level::Warn => Self::WARN,
            Level::Error => Self::ERROR,
        }
    }
}

#[derive(Clone, Copy, Default, EnumString, Serialize, JsonSchema)]
#[strum(serialize_all = "lowercase")]
#[serde(rename_all = "lowercase")]
enum Format {
    #[default]
    Text,
    Json,
}

fn parse_enum<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr<Err = strum::ParseError>,
{
    String::deserialize(input)?
        .parse()
        .map_err(serde::de::Error::custom)
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "Logging")]
pub(crate) struct Settings {
    #[serde(deserialize_with = "parse_enum")]
    #[schemars(with = "Level")]
    level: Level,
    #[serde(deserialize_with = "parse_enum")]
    #[schemars(with = "Format")]
    format: Format,
    stdout: bool,
    file: FileSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            level: Level::default(),
            format: Format::default(),
            stdout: true,
            file: FileSettings::default(),
        }
    }
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct FileSettings {
    enabled: bool,
    dir: PathBuf,
    max_files: NonZeroU16,
}

impl Default for FileSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: PathBuf::from("log"),
            max_files: NonZeroU16::new(7).expect("constant retention"),
        }
    }
}

impl Settings {
    pub(crate) fn validate(&self) -> StartupResult<()> {
        if self.file.dir.as_os_str().is_empty() {
            return Err(Field::LogDir.invalid());
        }
        Ok(())
    }
}

fn file_writer(settings: &FileSettings) -> StartupResult<(NonBlocking, WorkerGuard)> {
    // The retention scan runs before the appender's own directory creation.
    fs::create_dir_all(&settings.dir).map_err(|_| Field::LogDir.invalid())?;
    fs::read_dir(&settings.dir).map_err(|_| Field::LogDir.invalid())?;
    let file = rolling::Builder::new()
        .rotation(rolling::Rotation::DAILY)
        .max_log_files(usize::from(settings.max_files.get()))
        .filename_prefix("moe-next.log")
        .build(&settings.dir)
        .map_err(|_| Field::LogDir.invalid())?;
    Ok(NonBlockingBuilder::default()
        .buffered_lines_limit(1024)
        .finish(file))
}

pub(crate) fn start(settings: &Settings) -> StartupResult<Option<WorkerGuard>> {
    let (file, guard) = settings
        .file
        .enabled
        .then(|| file_writer(&settings.file))
        .transpose()?
        .unzip();
    let writer = match (settings.stdout, file) {
        (true, Some(file)) => BoxMakeWriter::new(io::stdout.and(file)),
        (true, None) => BoxMakeWriter::new(io::stdout),
        (false, Some(file)) => BoxMakeWriter::new(file),
        (false, None) => return Ok(None),
    };
    let registry = tracing_subscriber::registry()
        .with(Targets::new().with_target("moe_next", tracing::Level::from(settings.level)));
    let layer = fmt::layer().with_ansi(false).with_writer(writer);
    match settings.format {
        Format::Text => registry.with(layer).try_init(),
        Format::Json => registry.with(layer.json()).try_init(),
    }
    .map_err(|_| Field::Logging.problem("could not initialize tracing"))?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_keep_daily_files_and_enable_stdout() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.stdout && settings.file.enabled);
        assert!(matches!(settings.format, Format::Text));
        assert_eq!(tracing::Level::from(settings.level), tracing::Level::INFO);
        assert_eq!(settings.file.max_files.get(), 7);
        assert_eq!(settings.file.dir, std::path::Path::new("log"));
    }

    #[test]
    fn partial_file_overrides_preserve_other_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"level":"warn","format":"json","file":{"enabled":false}}"#)
                .unwrap();
        assert!(settings.stdout && !settings.file.enabled);
        assert!(matches!(settings.format, Format::Json));
        assert_eq!(tracing::Level::from(settings.level), tracing::Level::WARN);
        assert_eq!(settings.file.max_files.get(), 7);
    }
}
