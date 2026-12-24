mod database;
mod observation;
mod read;
mod write;
use crate::registry::{Proof, Result, model::*};
pub use database::{Reader, open};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(sea_orm::FromQueryResult, Serialize, ToSchema)]
pub struct Mark {
    scope: String,
    sealed_before: i64,
    generation: i64,
    migration_id: String,
    manifest_hash: String,
}
#[derive(sea_orm::FromQueryResult, Serialize, ToSchema)]
pub struct Gap {
    node_id: String,
    site: String,
    hour_utc: i64,
    observed_s: i64,
    expected_s: i64,
}

pub trait LedgerStore {
    async fn watermarks(&self) -> Result<Vec<Mark>>;
    async fn gaps(&self) -> Result<Vec<Gap>>;
}
pub trait RegistryStore {
    async fn nodes(&self) -> Result<Vec<Node>>;
    async fn previous(&self, c: &Command) -> Result<Option<Receipt>>;
    async fn matches(&self, id: &NodeId, fp: &Fingerprint, now: i64) -> Result<bool>;
}
pub trait RegistryWriter: Send + 'static {
    fn observe(
        &mut self,
        obs: &crate::collector::Observation,
    ) -> impl std::future::Future<Output = Result<()>> + Send;
    fn execute(
        &mut self,
        c: &Command,
        proof: Option<Proof>,
        now: i64,
    ) -> impl std::future::Future<Output = Result<Receipt>> + Send;
}
