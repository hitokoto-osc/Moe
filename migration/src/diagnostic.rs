//! Retain only fixed labels and PostgreSQL SQLSTATE. Driver messages may
//! contain credentials, hostnames, SQL and row values, even in Debug output.
use crate::m20261226_000001_ingest::INCOMPATIBLE_HISTORY;
use sea_orm::{DbErr, RuntimeErr, SqlxError, SqlxPostgresError};
use std::fmt;

#[derive(Debug, Clone, Copy, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Stage {
    Directory,
    Connect,
    Migrate,
    ConnectReader,
    History,
}

#[derive(Debug)]
pub struct DatabaseFailure {
    stage: Stage,
    reason: &'static str,
    sqlstate: Option<[u8; 5]>,
}

impl DatabaseFailure {
    pub fn directory(_: std::io::Error) -> Self {
        Self::new(Stage::Directory, "cannot create database directory")
    }

    fn new(stage: Stage, reason: &'static str) -> Self {
        Self {
            stage,
            reason,
            sqlstate: None,
        }
    }

    pub fn classify(stage: Stage, error: DbErr) -> Self {
        let driver = match &error {
            DbErr::Conn(RuntimeErr::SqlxError(e))
            | DbErr::Query(RuntimeErr::SqlxError(e))
            | DbErr::Exec(RuntimeErr::SqlxError(e)) => e.as_ref(),
            DbErr::Custom(message) if message == INCOMPATIBLE_HISTORY => {
                return Self::new(stage, INCOMPATIBLE_HISTORY);
            }
            DbErr::ConnectionAcquire(_) => return Self::new(stage, "connection pool unavailable"),
            DbErr::Migration(_) => return Self::new(stage, "migration history mismatch"),
            _ => return Self::new(stage, "database operation failed"),
        };
        let reason = match driver {
            SqlxError::Database(e) => {
                if let Some(pg) = e.try_downcast_ref::<SqlxPostgresError>() {
                    return Self::postgres(stage, pg.code());
                }
                "database rejected operation"
            }
            SqlxError::Configuration(_) => "invalid connection settings",
            SqlxError::Io(_) => "connection or file I/O error",
            SqlxError::Tls(_) => "TLS negotiation failed",
            SqlxError::PoolTimedOut => "connection timed out",
            SqlxError::PoolClosed => "connection pool closed",
            SqlxError::Protocol(_) => "database protocol error",
            _ => "database driver error",
        };
        Self::new(stage, reason)
    }

    fn postgres(stage: Stage, code: &str) -> Self {
        let reason = match code {
            "42501" => "insufficient privileges or object ownership",
            "28P01" | "28000" => "authentication failed",
            "3D000" => "database does not exist",
            "25006" => "read-only transaction",
            "55P03" => "lock unavailable",
            "57014" => "statement cancelled or timed out",
            "2BP01" => "dependent objects exist",
            "42701" => "duplicate column",
            "42P01" => "undefined table",
            "42P07" => "duplicate relation",
            "26000" | "42P05" => "prepared statement conflict, check transaction pooling",
            "0A000" => "unsupported operation or cached plan change",
            _ => "PostgreSQL error",
        };
        let sqlstate = code.as_bytes().try_into().ok().filter(|bytes: &[u8; 5]| {
            bytes
                .iter()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        });
        Self {
            stage,
            reason,
            sqlstate,
        }
    }
}

impl fmt::Display for DatabaseFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed: {}", self.stage, self.reason)?;
        if let Some(code) = &self.sqlstate {
            write!(
                f,
                ", SQLSTATE {}",
                std::str::from_utf8(code).map_err(|_| fmt::Error)?
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_drops_untrusted_text() {
        let marker = "redaction-marker";
        for error in [
            DatabaseFailure::classify(
                Stage::Connect,
                DbErr::Conn(RuntimeErr::Internal(marker.into())),
            ),
            DatabaseFailure::classify(Stage::Migrate, DbErr::Custom(marker.into())),
            DatabaseFailure::postgres(Stage::Migrate, marker),
        ] {
            assert!(!format!("{error} {error:?}").contains(marker));
        }
        let failure = DatabaseFailure::postgres(Stage::Migrate, "42501");
        assert!(failure.to_string().contains("SQLSTATE 42501"));
    }
}
