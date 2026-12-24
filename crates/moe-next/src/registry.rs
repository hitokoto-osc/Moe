mod discovery;
pub mod model;
#[cfg(test)]
mod model_tests;
mod probe;
mod service;

pub use discovery::{Group, Labels, targets};
pub use probe::{Probe, Proof};
pub use service::{Registry, now, writer};

use model::Revision;
use snafu::Snafu;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Snafu)]
pub enum Error {
    Busy,
    Invalid,
    Unauthorized,
    Forbidden,
    Missing,
    Conflict,
    Stale { current: Revision },
    Precondition,
    Unavailable,
}
impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Busy => "too_many_requests",
            Self::Invalid => "invalid_request",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::Missing => "not_found",
            Self::Conflict => "conflict",
            Self::Stale { .. } => "stale_revision",
            Self::Precondition => "precondition_required",
            Self::Unavailable => "unavailable",
        }
    }
}
