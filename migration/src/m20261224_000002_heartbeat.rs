use super::*;
use entity::{
    AuditKind,
    command_log::{Column as C, Entity as Log},
};
use sea_orm::{ColumnTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

#[derive(DeriveMigrationName)]
pub struct Migration;
const HISTORY: &str = "command_history";
const BY_ACTION: &str = "command_by_action";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table(Log)
                .add_column(ColumnDef::new(C::HeartbeatSeq).big_integer().null())
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .if_not_exists()
                .name(HISTORY)
                .table(Log)
                .col(C::Actor)
                .col(C::Action)
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .if_not_exists()
                .name(BY_ACTION)
                .table(Log)
                .col(C::Action)
                .to_owned(),
        )
        .await?;
        // Existing SQLite installations used rowid to order equal-second receipts.
        // Copy the last window to an explicit sequence shared with PostgreSQL.
        let db = m.get_connection();
        let actors = Log::find()
            .select_only()
            .column(C::Actor)
            .distinct()
            .filter(C::Action.eq(AuditKind::Heartbeat))
            .into_tuple::<String>()
            .all(db)
            .await?;
        for actor in actors {
            let scope = || C::Actor.eq(&actor).and(C::Action.eq(AuditKind::Heartbeat));
            let mut q = Log::find().filter(scope());
            q = if m.get_database_backend() == DbBackend::Sqlite {
                q.order_by_desc(Expr::col(Alias::new("rowid")))
            } else {
                q.order_by_desc(C::CommittedAt).order_by_desc(C::CommandKey)
            };
            let rows = q.limit(HEARTBEAT_WINDOW as u64).all(db).await?;
            for (idx, row) in rows.into_iter().rev().enumerate() {
                Log::update_many()
                    .col_expr(C::HeartbeatSeq, Expr::val(idx as i64 + 1))
                    .filter(scope())
                    .filter(C::CommandKey.eq(row.command_key))
                    .exec(db)
                    .await?;
            }
            Log::delete_many()
                .filter(scope())
                .filter(C::HeartbeatSeq.is_null())
                .exec(db)
                .await?;
        }
        Ok(())
    }
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for name in [HISTORY, BY_ACTION] {
            m.drop_index(Index::drop().table(Log).name(name).to_owned())
                .await?;
        }
        m.alter_table(
            Table::alter()
                .table(Log)
                .drop_column(C::HeartbeatSeq)
                .to_owned(),
        )
        .await
    }
}
