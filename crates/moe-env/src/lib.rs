#![forbid(unsafe_code)]
//! Shared environment handling for the service and the migration CLI.
use std::{env, ffi::OsString};
use zeroize::Zeroizing;

pub const PREFIX: &str = "MOE_";
const LEGACY_PREFIX: &str = "MOE_NEXT_";
pub const DATABASE: &str = "MOE_DATABASE";

#[derive(Debug)]
pub struct InvalidValue;

pub fn suffix(key: &str) -> Option<&str> {
    key.strip_prefix(LEGACY_PREFIX)
        .or_else(|| key.strip_prefix(PREFIX))
}

fn legacy(key: &str) -> String {
    key.replacen(PREFIX, LEGACY_PREFIX, 1)
}

pub fn is_set(key: &str) -> bool {
    env::var_os(key).is_some() || env::var_os(legacy(key)).is_some()
}

pub fn read(key: &str) -> Result<Option<Zeroizing<String>>, InvalidValue> {
    select(key, |name| env::var_os(name))
}

// Keep an explicitly empty value when there is no fallback. Its own
// validator decides whether empty input is permitted for this setting.
fn select(
    key: &str,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<Option<Zeroizing<String>>, InvalidValue> {
    let get = |name: &str| {
        lookup(name)
            .map(|raw| env_value(raw).ok_or(InvalidValue))
            .transpose()
    };
    let primary = get(key)?;
    if primary.as_ref().is_some_and(|value| !value.is_empty()) {
        return Ok(primary);
    }
    Ok(get(&legacy(key))?.or(primary))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonempty_primary_wins_even_when_legacy_is_malformed() {
        let value = select(DATABASE, |name| {
            Some(
                if name == DATABASE {
                    " 'primary' "
                } else {
                    "'broken"
                }
                .into(),
            )
        });
        assert_eq!(value.unwrap().unwrap().as_str(), "primary");
        assert!(
            select(DATABASE, |name| Some(
                if name == DATABASE {
                    "'broken"
                } else {
                    "legacy"
                }
                .into()
            ))
            .is_err()
        );
    }

    #[test]
    fn absent_or_empty_primary_uses_the_corresponding_legacy_value() {
        for primary in [None, Some(""), Some("  "), Some("''")] {
            let value = select(DATABASE, |name| match name {
                DATABASE => primary.map(OsString::from),
                "MOE_NEXT_DATABASE" => Some("'legacy'".into()),
                _ => None,
            });
            assert_eq!(value.unwrap().unwrap().as_str(), "legacy");
        }
        assert!(select(DATABASE, |_| None).unwrap().is_none());
    }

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
}
