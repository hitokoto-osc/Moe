use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "node_registry")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub node_id: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub revision: i64,
    pub name: String,
    pub legacy_name: Option<String>,
    pub region: String,
    pub server_id: String,
    pub instance_id: Option<String>,
    pub snapshot_addr: Option<String>,
    pub metrics_target: String,
    pub mode: crate::Mode,
    pub weight: i64,
    pub public: i64,
    pub auth_fp: Option<String>,
    pub source_id: String,
    pub state: crate::Lifecycle,
    pub valid_from: i64,
    pub valid_to: Option<i64>,
    pub active_at: Option<i64>,
    pub drained_at: Option<i64>,
    pub retired_at: Option<i64>,
    pub changed_by: String,
    pub reason: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
