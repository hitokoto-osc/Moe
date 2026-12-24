use crate::{
    collector::{Counts, Site},
    registry::{
        Error, Result,
        model::{Fingerprint, NodeId},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use strum::IntoEnumIterator;

pub const HOUR: i64 = 3600;
#[derive(strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
enum Global {
    All,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize, Default)]
#[serde(into = "&'static str", try_from = "String")]
pub enum Scope {
    #[default]
    All,
    Site(Site),
}
impl TryFrom<String> for Scope {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        if s.parse::<Global>().is_ok() {
            Ok(Self::All)
        } else {
            s.parse().map(Self::Site).map_err(|_| Error::Invalid)
        }
    }
}
impl From<Scope> for &'static str {
    fn from(s: Scope) -> Self {
        match s {
            Scope::All => Global::All.into(),
            Scope::Site(site) => site.into(),
        }
    }
}
impl Scope {
    pub fn key(self) -> &'static str {
        self.into()
    }
    pub fn iter() -> impl Iterator<Item = Self> {
        std::iter::once(Self::All).chain(Site::iter().map(Self::Site))
    }
}
impl utoipa::PartialSchema for Scope {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .enum_values(Some(Self::iter().map(Self::key)))
            .into()
    }
}
impl utoipa::ToSchema for Scope {}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Totals(pub BTreeMap<Scope, i64>);
impl Totals {
    pub fn zero() -> Self {
        Self(Scope::iter().map(|s| (s, 0)).collect())
    }
    pub fn get(&self, scope: Scope) -> Result<i64> {
        self.0
            .get(&scope)
            .copied()
            .filter(|v| *v >= 0)
            .ok_or(Error::Conflict)
    }
    pub fn check(&self) -> Result<()> {
        let mut sum = 0i64;
        for site in Site::iter() {
            sum = sum
                .checked_add(self.get(Scope::Site(site))?)
                .ok_or(Error::Conflict)?;
        }
        if sum != self.get(Scope::All)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub fn add(&mut self, site: Site, n: i64) -> Result<()> {
        for key in [Scope::All, Scope::Site(site)] {
            let current = self.get(key)?;
            self.0.insert(
                key,
                current
                    .checked_add(n)
                    .filter(|v| *v >= 0)
                    .ok_or(Error::Conflict)?,
            );
        }
        Ok(())
    }
    pub fn merge(&mut self, c: &Counts, sign: i64) -> Result<()> {
        if !c.valid() {
            return Err(Error::Conflict);
        }
        for (&site, &n) in &c.sites {
            self.add(site, i64::try_from(n).map_err(|_| Error::Conflict)? * sign)?;
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub generation: i64,
    pub sealed_before: i64,
    pub manifest_hash: Fingerprint,
    pub totals: Totals,
}
impl State {
    pub fn dominates(&self, old: &Self) -> Result<()> {
        self.totals.check()?;
        old.totals.check()?;
        if self.manifest_hash != old.manifest_hash
            || self.sealed_before < old.sealed_before
            || self.generation < old.generation
            || (self.generation == old.generation && self != old)
        {
            return Err(Error::Conflict);
        }
        for s in Scope::iter() {
            if self.totals.get(s)? < old.totals.get(s)? {
                return Err(Error::Conflict);
            }
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    pub state: State,
    pub backup_hash: Fingerprint,
    pub drained_through: i64,
    pub confirmed_at: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fork {
    pub members: Vec<NodeId>,
    pub inherited: Counts,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub migration_id: NodeId,
    pub cutover: i64,
    pub sources: BTreeMap<NodeId, NodeId>,
    #[serde(default)]
    pub forks: Vec<Fork>,
    pub approved_by: NodeId,
    pub evidence_hash: Fingerprint,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub correction_id: NodeId,
    pub site: Site,
    pub amount: i64,
    pub approved_by: NodeId,
    pub evidence_hash: Fingerprint,
}
pub fn encode<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|_| Error::Invalid)
}
pub fn decode<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(|_| Error::Invalid)
}
