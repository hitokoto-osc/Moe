use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "migration_manifests")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub migration_id: String,
    pub manifest_hash: String,
    pub cutover: i64,
    pub manifest: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
