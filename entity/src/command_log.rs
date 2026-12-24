use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "command_log")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub actor: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub command_key: String,
    pub digest: String,
    pub node_id: String,
    pub action: crate::AuditKind,
    pub reason: String,
    pub before_revision: i64,
    pub after_revision: i64,
    pub receipt: String,
    pub committed_at: i64,
    pub heartbeat_seq: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
