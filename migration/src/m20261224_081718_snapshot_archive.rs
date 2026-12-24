use entity::{anchor_evidence as evidence, node_status_cache as status};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(status::Entity)
                    .add_column(ColumnDef::new(status::Column::LastError).text().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(evidence::Entity)
                    .add_column(
                        ColumnDef::new(evidence::Column::ReceiptSequence)
                            .big_integer()
                            .null(),
                    )
                    .to_owned(),
            )
            .await
    }
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(evidence::Entity)
                    .drop_column(evidence::Column::ReceiptSequence)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(status::Entity)
                    .drop_column(status::Column::LastError)
                    .to_owned(),
            )
            .await
    }
}
