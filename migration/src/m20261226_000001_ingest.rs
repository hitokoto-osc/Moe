use entity::{
    CredentialKind, Lifecycle, Mode, node_credentials as creds, node_registry as nodes,
    node_status_cache as status,
};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, SelectExt};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const FIELDS: [(status::Column, bool); 9] = {
    use status::Column::*;
    [
        (LastReportAt, false),
        (LastGeneration, false),
        (LastSampleSeq, false),
        (LastPayloadHash, true),
        (PreflightInstanceId, true),
        (PreflightServerId, true),
        (PreflightPendingImport, false),
        (PreflightLifetimeAll, true),
        (PreflightSeenAt, false),
    ]
};

pub(super) const INCOMPATIBLE_HISTORY: &str =
    "cannot convert edge push history between incompatible protocols";

// The outer migration transaction covers the copy, constraints and history entry.
async fn endpoint_columns(m: &SchemaManager<'_>, up: bool) -> Result<(), DbErr> {
    use nodes::Column as C;
    let db = m.get_connection();
    if nodes::Entity::find()
        .filter(C::Mode.eq(Mode::EdgePush))
        .exists(db)
        .await?
    {
        return Err(DbErr::Custom(INCOMPATIBLE_HISTORY.into()));
    }
    let columns = [
        (C::InstanceId, "unique_instance"),
        (C::SnapshotAddr, "unique_endpoint"),
        (C::AuthFp, "unique_leaf"),
    ];
    if m.get_database_backend() == DbBackend::Postgres {
        // Only change nullability. Replacing columns would invalidate dependent
        // views and discard column grants, comments and non-Moe indexes.
        let mut alter = Table::alter();
        alter.table(nodes::Entity);
        for (col, _) in columns {
            let mut field = ColumnDef::new(col);
            alter.modify_column(if up { field.null() } else { field.not_null() });
        }
        return m.alter_table(alter).await;
    }
    // SQLite STRICT has no ALTER COLUMN DROP NOT NULL.
    for (col, name) in columns {
        m.drop_index(Index::drop().name(name).table(nodes::Entity).to_owned())
            .await?;
        let staging = Alias::new("staged_value");
        let mut field = ColumnDef::new(staging.clone());
        field.text();
        if up {
            field.null();
        } else {
            field.not_null().default("");
        }
        m.alter_table(
            Table::alter()
                .table(nodes::Entity)
                .add_column(&mut field)
                .to_owned(),
        )
        .await?;
        db.execute(
            Query::update()
                .table(nodes::Entity)
                .value(staging.clone(), Expr::col(col)),
        )
        .await?;
        m.alter_table(
            Table::alter()
                .table(nodes::Entity)
                .drop_column(col)
                .to_owned(),
        )
        .await?;
        m.alter_table(
            Table::alter()
                .table(nodes::Entity)
                .rename_column(staging, col)
                .to_owned(),
        )
        .await?;
        let mut index = Index::create()
            .name(name)
            .table(nodes::Entity)
            .col(col)
            .unique()
            .to_owned();
        index.and_where(Expr::col(C::ValidTo).is_null());
        if matches!(col, C::SnapshotAddr) {
            index.and_where(Expr::col(C::State).ne(Lifecycle::Retired.as_ref()));
        }
        m.create_index(index).await?;
    }
    Ok(())
}
#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        endpoint_columns(m, true).await?;
        m.alter_table(
            Table::alter()
                .table(creds::Entity)
                .add_column(
                    ColumnDef::new(creds::Column::Kind)
                        .text()
                        .not_null()
                        .default(CredentialKind::MtlsCert.as_ref()),
                )
                .to_owned(),
        )
        .await?;
        for (col, text) in FIELDS {
            let mut field = ColumnDef::new(col);
            if text {
                field.text();
            } else {
                field.big_integer();
            }
            m.alter_table(
                Table::alter()
                    .table(status::Entity)
                    .add_column(field.null())
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        endpoint_columns(m, false).await?;
        for (col, _) in FIELDS {
            m.alter_table(
                Table::alter()
                    .table(status::Entity)
                    .drop_column(col)
                    .to_owned(),
            )
            .await?;
        }
        m.alter_table(
            Table::alter()
                .table(creds::Entity)
                .drop_column(creds::Column::Kind)
                .to_owned(),
        )
        .await
    }
}
