#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
use crate::registry::model::Instance;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use strum::{EnumIter, EnumString, IntoEnumIterator, IntoStaticStr};

#[derive(
    Clone,
    Copy,
    Debug,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    EnumIter,
    EnumString,
    IntoStaticStr,
    Serialize,
    Deserialize,
)]
#[serde(into = "&'static str", try_from = "String")]
pub enum Site {
    #[strum(serialize = "api.a632079.me")]
    A632079,
    #[strum(serialize = "api.hitokoto.cn")]
    Api,
    #[strum(serialize = "international.v1.hitokoto.cn")]
    International,
    #[strum(serialize = "legacy.api.a632079.me")]
    Legacy,
    #[strum(serialize = "other")]
    Other,
    #[strum(serialize = "sslapi.hitokoto.cn")]
    SslApi,
    #[strum(serialize = "v1.hitokoto.cn")]
    V1,
}

impl TryFrom<String> for Site {
    type Error = strum::ParseError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}
impl utoipa::PartialSchema for Site {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .enum_values(Some(Self::iter().map(<&'static str>::from)))
            .into()
    }
}
impl utoipa::ToSchema for Site {}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Counts {
    pub all: u64,
    pub sites: BTreeMap<Site, u64>,
}
impl Counts {
    pub fn valid(&self) -> bool {
        self.sites.contains_key(&Site::Other)
            && self
                .sites
                .values()
                .copied()
                .try_fold(0u64, u64::checked_add)
                == Some(self.all)
    }
}

// Pending imports (including a null lifetime) cannot produce confirmed evidence.
#[derive(Deserialize, Serialize)]
pub struct Sample {
    pub instance_id: Instance,
    pub generation: i64,
    pub sample_seq: i64,
    pub sampled_at_s: i64,
    pub lifetime: Counts,
    pub process: Counts,
    pub pending_import: bool,
}
#[derive(Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
pub struct Durable {
    pub generation: i64,
    pub sequence: i64,
    pub through_sample_seq: i64,
    pub last_second: i64,
}
#[derive(Deserialize, Serialize)]
pub struct Anchor {
    #[serde(flatten)]
    pub sample: Sample,
    pub durable: Durable,
}
impl Sample {
    pub fn valid(&self, d: Durable) -> bool {
        !self.pending_import
            && self.generation > 0
            && self.sample_seq > 0
            && self.sampled_at_s > 0
            && self.generation == d.generation
            && d.sequence > 0
            && d.through_sample_seq > 0
            && self.lifetime.valid()
            && self.process.valid()
            && self.lifetime.all >= self.process.all
            && self.lifetime.sites.keys().eq(self.process.sites.keys())
    }
    pub(super) fn confirms(&self, head: Durable, anchors: &[Anchor], now: i64) -> bool {
        self.valid(head)
            && (now - 90..=now + 5).contains(&self.sampled_at_s)
            && (now - 120..=self.sampled_at_s).contains(&head.last_second)
            && head.through_sample_seq <= self.sample_seq
            && anchors.len() <= 12
            && anchors.iter().all(|a| a.valid_for(self, head))
            && anchors.windows(2).all(|pair| pair[1].follows(&pair[0]))
    }
}
impl Anchor {
    fn valid_for(&self, latest: &Sample, head: Durable) -> bool {
        let s = &self.sample;
        let d = self.durable;
        s.valid(d)
            && s.instance_id == latest.instance_id
            && s.sampled_at_s % 3600 == 0
            && s.lifetime.all <= latest.lifetime.all
            && d.through_sample_seq >= s.sample_seq
            && (s.sampled_at_s..=head.last_second).contains(&d.last_second)
            && (d.generation < head.generation
                || d == head
                || (d.sequence < head.sequence
                    && d.generation == head.generation
                    && d.through_sample_seq < head.through_sample_seq))
    }
    fn follows(&self, previous: &Self) -> bool {
        let s = &self.sample;
        let p = &previous.sample;
        s.sampled_at_s > p.sampled_at_s
            && (s.generation > p.generation
                || (s.generation == p.generation
                    && s.sample_seq > p.sample_seq
                    && (self.durable == previous.durable
                        || (self.durable.sequence > previous.durable.sequence
                            && s.sample_seq > previous.durable.through_sample_seq
                            && s.sampled_at_s > previous.durable.last_second))))
    }
}
