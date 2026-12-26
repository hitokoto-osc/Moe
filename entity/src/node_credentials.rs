use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "node_credentials")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub auth_fp: String,
    pub node_id: String,
    pub kind: crate::CredentialKind,
    pub expires_at: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
