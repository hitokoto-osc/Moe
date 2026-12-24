use entity::{hourly_rollups as hours, ledger_publications as publications};
use sea_orm_migration::prelude::*;

const BY_HOUR: &str = "idx_rollups_hour_site";

#[derive(DeriveMigrationName)]
pub struct Migration;
#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        use publications::Column as C;
        let mut table = Table::create()
            .table(publications::Entity)
            .col(
                ColumnDef::new(C::Generation)
                    .big_integer()
                    .not_null()
                    .primary_key(),
            )
            .col(ColumnDef::new(C::Receipt).text().not_null())
            .check(Expr::col(C::Generation).gte(0))
            .to_owned();
        if m.get_database_backend() == sea_orm::DbBackend::Sqlite {
            table.extra("STRICT".to_owned());
        }
        m.create_table(table).await?;
        m.create_index(
            Index::create()
                .name(BY_HOUR)
                .table(hours::Entity)
                .col(hours::Column::HourUtc)
                .col(hours::Column::Site)
                .to_owned(),
        )
        .await
    }
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.drop_index(Index::drop().name(BY_HOUR).table(hours::Entity).to_owned())
            .await?;
        m.drop_table(Table::drop().table(publications::Entity).to_owned())
            .await
    }
}
