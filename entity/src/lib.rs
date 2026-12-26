#![forbid(unsafe_code)]
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};
use strum::{AsRefStr, EnumString, VariantArray};
use utoipa::ToSchema;

pub mod anchor_evidence;
pub mod anchor_receipts;
pub mod command_log;
pub mod corrections;
pub mod credential_grants;
pub mod hourly_rollups;
pub mod ledger_publications;
pub mod lifetime_totals;
pub mod migration_manifests;
pub mod node_credentials;
pub mod node_registry;
pub mod node_status_cache;
pub mod settlement_watermarks;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    EnumIter,
    DeriveActiveEnum,
    VariantArray,
    AsRefStr,
    EnumString,
    ToSchema,
)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Mode {
    EdgePush,
    CentralScrape,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    EnumIter,
    DeriveActiveEnum,
    VariantArray,
    AsRefStr,
    EnumString,
    ToSchema,
)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum CredentialKind {
    PushToken,
    MtlsCert,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    EnumIter,
    DeriveActiveEnum,
    VariantArray,
    AsRefStr,
    EnumString,
    ToSchema,
)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Lifecycle {
    Pending,
    Active,
    Draining,
    Retired,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    EnumIter,
    DeriveActiveEnum,
    VariantArray,
    AsRefStr,
    EnumString,
)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AuditKind {
    Grant,
    Register,
    Create,
    Heartbeat,
    Patch,
    Approve,
    Drain,
    Resume,
    Retire,
    Delete,
    Rotate,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    EnumIter,
    DeriveActiveEnum,
    VariantArray,
    AsRefStr,
    EnumString,
    ToSchema,
)]
#[sea_orm(rs_type = "String", db_type = "Text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum PollError {
    Timeout,
    Transport,
    Identity,
    InvalidSnapshot,
    EvidenceConflict,
}
