mod book;
mod inventory;
mod reporting;
mod settlement;
pub use inventory::Inventory;
pub use reporting::RollupStore;
mod database;
mod observation;
mod push;
pub(crate) use database::Writer;
pub(crate) use push::Slots;
mod read;
mod write;
use crate::registry::{Proof, Result, model::*};
pub use database::{Reader, inspect, open};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct Mark {
    /// Latest independently confirmed generation, or null before first publication.
    #[schema(required = true)]
    published_generation: Option<i64>,
    /// True until a backup receipt covers the current generation.
    awaiting_backup: bool,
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
    fn settle(
        &mut self,
        b: crate::ledger::rollup::Batch,
        at: i64,
    ) -> impl std::future::Future<Output = Result<crate::ledger::model::State>> + Send;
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
