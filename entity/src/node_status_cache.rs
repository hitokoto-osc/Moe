use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "node_status_cache")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub node_id: String,
    pub heartbeat_at: Option<i64>,
    pub version: Option<String>,
    pub last_ok: Option<i64>,
    pub down_since: Option<i64>,
    pub last_error: Option<crate::PollError>,
    pub as_of: Option<i64>,
    pub last_report_at: Option<i64>,
    pub last_generation: Option<i64>,
    pub last_sample_seq: Option<i64>,
    pub last_payload_hash: Option<String>,
    pub preflight_instance_id: Option<String>,
    pub preflight_server_id: Option<String>,
    pub preflight_pending_import: Option<i64>,
    pub preflight_lifetime_all: Option<String>,
    pub preflight_seen_at: Option<i64>,
    pub payload: Option<String>,
    pub durable_at: Option<i64>,
    pub revision: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
