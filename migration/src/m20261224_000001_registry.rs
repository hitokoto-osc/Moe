use super::*;
use entity::{
    AuditKind, Lifecycle, Mode, anchor_evidence, anchor_receipts, command_log, corrections,
    credential_grants, hourly_rollups, lifetime_totals, migration_manifests, node_credentials,
    node_registry, node_status_cache, settlement_watermarks,
};
use sea_orm::DbBackend;
use strum::VariantArray;

#[derive(DeriveMigrationName)]
pub struct Migration;

const SQLITE_STRICT: &str = "STRICT";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for mut table in tables() {
            if manager.get_database_backend() == DbBackend::Sqlite {
                table.extra(SQLITE_STRICT);
            }
            manager.create_table(table).await?;
        }
        use node_registry::Column as C;
        for (name, col) in [
            ("current_node", C::NodeId),
            ("unique_instance", C::InstanceId),
            ("unique_source", C::SourceId),
            ("unique_endpoint", C::SnapshotAddr),
            ("unique_leaf", C::AuthFp),
        ] {
            let mut index = Index::create()
                .name(name)
                .table(node_registry::Entity)
                .col(col)
                .unique()
                .if_not_exists()
                .to_owned();
            index.and_where(Expr::col(C::ValidTo).is_null());
            if matches!(col, C::SnapshotAddr) {
                index.and_where(Expr::col(C::State).ne(Lifecycle::Retired.as_ref()));
            }
            manager.create_index(index).await?;
        }
        use command_log::Column as Log;
        let mut audit = Index::create()
            .name("enrollment_audit")
            .table(command_log::Entity)
            .col(Log::NodeId)
            .unique()
            .if_not_exists()
            .to_owned();
        audit.and_where(
            Expr::col(Log::Action)
                .is_in([AuditKind::Register.as_ref(), AuditKind::Create.as_ref()]),
        );
        manager.create_index(audit).await?;
        Ok(())
    }
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in tables().into_iter().rev() {
            let name = table
                .get_table_name()
                .ok_or_else(|| DbErr::Custom("missing table name".into()))?;
            manager
                .drop_table(Table::drop().table(name.clone()).to_owned())
                .await?;
        }
        Ok(())
    }
}

fn tables() -> Vec<TableCreateStatement> {
    vec![
        node_registry(),
        credential_grants(),
        node_credentials(),
        node_status_cache(),
        command_log(),
        migration_manifests(),
        anchor_evidence(),
        anchor_receipts(),
        hourly_rollups(),
        lifetime_totals(),
        settlement_watermarks(),
        corrections(),
    ]
}

fn node_registry() -> TableCreateStatement {
    use node_registry::Column as C;
    Table::create()
        .table(node_registry::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::Revision).big_integer().not_null())
        .col(ColumnDef::new(C::Name).text().not_null())
        .col(ColumnDef::new(C::LegacyName).text().null())
        .col(ColumnDef::new(C::Region).text().not_null())
        .col(ColumnDef::new(C::ServerId).text().not_null())
        .col(ColumnDef::new(C::InstanceId).text().not_null())
        .col(ColumnDef::new(C::SnapshotAddr).text().not_null())
        .col(ColumnDef::new(C::MetricsTarget).text().not_null())
        .col(ColumnDef::new(C::Mode).text().not_null())
        .col(ColumnDef::new(C::Weight).big_integer().not_null())
        .col(ColumnDef::new(C::Public).big_integer().not_null())
        .col(ColumnDef::new(C::AuthFp).text().not_null())
        .col(ColumnDef::new(C::SourceId).text().not_null())
        .col(ColumnDef::new(C::State).text().not_null())
        .col(ColumnDef::new(C::ValidFrom).big_integer().not_null())
        .col(ColumnDef::new(C::ValidTo).big_integer().null())
        .col(ColumnDef::new(C::ActiveAt).big_integer().null())
        .col(ColumnDef::new(C::DrainedAt).big_integer().null())
        .col(ColumnDef::new(C::RetiredAt).big_integer().null())
        .col(ColumnDef::new(C::ChangedBy).text().not_null())
        .col(ColumnDef::new(C::Reason).text().not_null())
        .primary_key(Index::create().col(C::NodeId).col(C::Revision))
        .check(Expr::col(C::Revision).gt(0))
        .check(Expr::col(C::Mode).is_in(Mode::VARIANTS.iter().map(AsRef::<str>::as_ref)))
        .check(Expr::col(C::Weight).between(1, 65535))
        .check(Expr::col(C::Public).is_in([0, 1]))
        .check(Expr::col(C::State).is_in(Lifecycle::VARIANTS.iter().map(AsRef::<str>::as_ref)))
        .check(Expr::col(C::ValidFrom).gte(0))
        .check(Expr::col(C::ValidTo).gte(Expr::col(C::ValidFrom)))
        .to_owned()
}

fn credential_grants() -> TableCreateStatement {
    use credential_grants::Column as C;
    Table::create()
        .table(credential_grants::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::TokenHash).text().not_null())
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::InstanceId).text().not_null())
        .col(ColumnDef::new(C::SourceId).text().not_null())
        .col(ColumnDef::new(C::AuthFp).text().not_null())
        .col(ColumnDef::new(C::SnapshotAddr).text().not_null())
        .col(ColumnDef::new(C::ExpiresAt).big_integer().not_null())
        .col(ColumnDef::new(C::ConsumedAt).big_integer().null())
        .col(ColumnDef::new(C::RevokedAt).big_integer().null())
        .primary_key(Index::create().col(C::TokenHash))
        .to_owned()
}

fn node_credentials() -> TableCreateStatement {
    use node_credentials::Column as C;
    Table::create()
        .table(node_credentials::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::AuthFp).text().not_null())
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::ExpiresAt).big_integer().null())
        .primary_key(Index::create().col(C::AuthFp))
        .to_owned()
}

fn node_status_cache() -> TableCreateStatement {
    use node_status_cache::Column as C;
    Table::create()
        .table(node_status_cache::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::HeartbeatAt).big_integer().null())
        .col(ColumnDef::new(C::Version).text().null())
        .col(ColumnDef::new(C::LastOk).big_integer().null())
        .col(ColumnDef::new(C::DownSince).big_integer().null())
        .col(ColumnDef::new(C::AsOf).big_integer().null())
        .col(ColumnDef::new(C::Payload).text().null())
        .col(ColumnDef::new(C::DurableAt).big_integer().null())
        .col(
            ColumnDef::new(C::Revision)
                .big_integer()
                .not_null()
                .default(0),
        )
        .primary_key(Index::create().col(C::NodeId))
        .check(Expr::col(C::Revision).gte(0))
        .to_owned()
}

fn command_log() -> TableCreateStatement {
    use command_log::Column as C;
    Table::create()
        .table(command_log::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::Actor).text().not_null())
        .col(ColumnDef::new(C::CommandKey).text().not_null())
        .col(ColumnDef::new(C::Digest).text().not_null())
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::Action).text().not_null())
        .col(ColumnDef::new(C::Reason).text().not_null())
        .col(ColumnDef::new(C::BeforeRevision).big_integer().not_null())
        .col(ColumnDef::new(C::AfterRevision).big_integer().not_null())
        .col(ColumnDef::new(C::Receipt).text().not_null())
        .col(ColumnDef::new(C::CommittedAt).big_integer().not_null())
        .primary_key(Index::create().col(C::Actor).col(C::CommandKey))
        .check(Expr::col(C::BeforeRevision).gte(0))
        .check(Expr::col(C::AfterRevision).gte(Expr::col(C::BeforeRevision)))
        .to_owned()
}

fn migration_manifests() -> TableCreateStatement {
    use migration_manifests::Column as C;
    Table::create()
        .table(migration_manifests::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::MigrationId).text().not_null())
        .col(
            ColumnDef::new(C::ManifestHash)
                .text()
                .not_null()
                .unique_key(),
        )
        .col(ColumnDef::new(C::Cutover).big_integer().not_null())
        .col(ColumnDef::new(C::Manifest).text().not_null())
        .primary_key(Index::create().col(C::MigrationId))
        .check(Expr::col(C::Cutover).gte(0))
        .check(Expr::col(C::Cutover).modulo(3600).eq(0))
        .index(
            Index::create()
                .unique()
                .col(C::MigrationId)
                .col(C::ManifestHash),
        )
        .to_owned()
}

fn anchor_evidence() -> TableCreateStatement {
    use anchor_evidence::Column as C;
    Table::create()
        .table(anchor_evidence::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::InstanceId).text().not_null())
        .col(ColumnDef::new(C::Generation).big_integer().not_null())
        .col(ColumnDef::new(C::SampledAtS).big_integer().not_null())
        .col(ColumnDef::new(C::SampleSeq).big_integer().not_null())
        .col(ColumnDef::new(C::Lifetime).text().not_null())
        .col(ColumnDef::new(C::Process).text().not_null())
        .col(ColumnDef::new(C::EvidenceHash).text().not_null())
        .primary_key(
            Index::create()
                .col(C::NodeId)
                .col(C::InstanceId)
                .col(C::Generation)
                .col(C::SampledAtS),
        )
        .check(Expr::col(C::Generation).gte(0))
        .check(Expr::col(C::SampledAtS).gte(0))
        .check(Expr::col(C::SampledAtS).modulo(3600).eq(0))
        .check(Expr::col(C::SampleSeq).gte(0))
        .to_owned()
}

fn anchor_receipts() -> TableCreateStatement {
    use anchor_receipts::Column as C;
    Table::create()
        .table(anchor_receipts::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::InstanceId).text().not_null())
        .col(ColumnDef::new(C::Generation).big_integer().not_null())
        .col(ColumnDef::new(C::Sequence).big_integer().not_null())
        .col(ColumnDef::new(C::ThroughSampleSeq).big_integer().not_null())
        .col(ColumnDef::new(C::LastSecond).big_integer().not_null())
        .primary_key(
            Index::create()
                .col(C::NodeId)
                .col(C::InstanceId)
                .col(C::Generation)
                .col(C::Sequence),
        )
        .check(Expr::col(C::Generation).gte(0))
        .check(Expr::col(C::Sequence).gte(0))
        .check(Expr::col(C::ThroughSampleSeq).gte(0))
        .check(Expr::col(C::LastSecond).gte(0))
        .to_owned()
}

fn hourly_rollups() -> TableCreateStatement {
    use hourly_rollups::Column as C;
    Table::create()
        .table(hourly_rollups::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::NodeId).text().not_null())
        .col(ColumnDef::new(C::Site).text().not_null())
        .col(ColumnDef::new(C::HourUtc).big_integer().not_null())
        .col(ColumnDef::new(C::Delta).big_integer().not_null())
        .col(ColumnDef::new(C::ObservedS).big_integer().not_null())
        .col(ColumnDef::new(C::ExpectedS).big_integer().not_null())
        .col(ColumnDef::new(C::Resets).big_integer().not_null())
        .col(ColumnDef::new(C::Estimated).big_integer().not_null())
        .col(ColumnDef::new(C::Revision).big_integer().not_null())
        .col(ColumnDef::new(C::Finalizable).big_integer().not_null())
        .col(ColumnDef::new(C::UpdatedAt).big_integer().not_null())
        .primary_key(Index::create().col(C::NodeId).col(C::Site).col(C::HourUtc))
        .check(Expr::col(C::HourUtc).gte(0))
        .check(Expr::col(C::HourUtc).modulo(3600).eq(0))
        .check(Expr::col(C::Delta).gte(0))
        .check(Expr::col(C::ObservedS).between(0, Expr::col(C::ExpectedS)))
        .check(Expr::col(C::ExpectedS).between(0, 3600))
        .check(Expr::col(C::Resets).gte(0))
        .check(Expr::col(C::Estimated).is_in([0, 1]))
        .check(Expr::col(C::Revision).gte(0))
        .check(Expr::col(C::Finalizable).is_in([0, 1]))
        .to_owned()
}

fn lifetime_totals() -> TableCreateStatement {
    use lifetime_totals::Column as C;
    Table::create()
        .table(lifetime_totals::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::Scope).text().not_null())
        .col(ColumnDef::new(C::BaseOffset).big_integer().not_null())
        .col(ColumnDef::new(C::ArchivedTotal).big_integer().not_null())
        .col(ColumnDef::new(C::UpdatedAt).big_integer().not_null())
        .primary_key(Index::create().col(C::Scope))
        .check(Expr::col(C::BaseOffset).gte(0))
        .check(Expr::col(C::ArchivedTotal).gte(Expr::col(C::BaseOffset)))
        .to_owned()
}

fn settlement_watermarks() -> TableCreateStatement {
    use settlement_watermarks::Column as C;
    Table::create()
        .table(settlement_watermarks::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::Scope).text().not_null())
        .col(ColumnDef::new(C::SealedBefore).big_integer().not_null())
        .col(ColumnDef::new(C::Generation).big_integer().not_null())
        .col(ColumnDef::new(C::MigrationId).text().not_null())
        .col(ColumnDef::new(C::ManifestHash).text().not_null())
        .primary_key(Index::create().col(C::Scope))
        .check(Expr::col(C::SealedBefore).gte(0))
        .check(Expr::col(C::SealedBefore).modulo(3600).eq(0))
        .check(Expr::col(C::Generation).gte(0))
        .foreign_key(
            ForeignKey::create()
                .from_col(C::Scope)
                .to(lifetime_totals::Entity, lifetime_totals::Column::Scope),
        )
        .foreign_key(
            ForeignKey::create()
                .from_col(C::MigrationId)
                .from_col(C::ManifestHash)
                .to_tbl(migration_manifests::Entity)
                .to_col(migration_manifests::Column::MigrationId)
                .to_col(migration_manifests::Column::ManifestHash),
        )
        .to_owned()
}

fn corrections() -> TableCreateStatement {
    use corrections::Column as C;
    Table::create()
        .table(corrections::Entity)
        .if_not_exists()
        .col(ColumnDef::new(C::CorrectionId).text().not_null())
        .col(ColumnDef::new(C::Scope).text().not_null())
        .col(ColumnDef::new(C::Amount).big_integer().not_null())
        .col(ColumnDef::new(C::EvidenceHash).text().not_null())
        .col(ColumnDef::new(C::ApprovedBy).text().not_null())
        .col(ColumnDef::new(C::Generation).big_integer().not_null())
        .primary_key(Index::create().col(C::CorrectionId))
        .check(Expr::col(C::Amount).gt(0))
        .check(Expr::col(C::Generation).gte(0))
        .foreign_key(
            ForeignKey::create()
                .from_col(C::Scope)
                .to(lifetime_totals::Entity, lifetime_totals::Column::Scope),
        )
        .to_owned()
}
