//! Node credentials. Only the fingerprint crosses the registry writer boundary.
use crate::{
    config::{PEM_BEGIN, Secret, StartupResult},
    registry::{
        Error, Result,
        model::{Fingerprint, NodeId, Reason, Receipt},
    },
};
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, Issuer, KeyPair,
    KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PublicKeyData, SanType,
};
use rustls::pki_types::CertificateDer;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use zeroize::Zeroizing;

const CERTIFICATE: &str = "CERTIFICATE";
const PRIVATE_KEY: &str = "PRIVATE KEY";
const DEFAULT_DAYS: u16 = 365;
const MAX_DAYS: u16 = 825;

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "u16")]
pub(crate) struct ValidityDays(u16);
impl Default for ValidityDays {
    fn default() -> Self {
        Self(DEFAULT_DAYS)
    }
}
impl TryFrom<u16> for ValidityDays {
    type Error = Error;
    fn try_from(days: u16) -> Result<Self> {
        (1..=MAX_DAYS)
            .contains(&days)
            .then_some(Self(days))
            .ok_or(Error::Invalid)
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct IssueRequest {
    pub reason: Reason,
    #[serde(default)]
    #[schema(value_type = u16, minimum = 1, maximum = 825, default = 365)]
    pub validity_days: ValidityDays,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct IssuedCertificate {
    certificate_pem: String,
    /// Unencrypted PKCS#8. Available only in this response.
    #[schema(value_type = String)]
    private_key_pem: Zeroizing<String>,
    ca_chain_pem: String,
    fingerprint: Fingerprint,
    /// Unix seconds, UTC.
    not_before: i64,
    /// Unix seconds, UTC.
    not_after: i64,
    receipt: Receipt,
}

pub(crate) struct Leaf {
    certificate: rcgen::Certificate,
    key: Zeroizing<KeyPair>,
    not_before: i64,
    not_after: i64,
}

impl Leaf {
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::hash(self.certificate.der())
    }

    // Serialize the private key only after the registry transaction commits.
    pub fn finish(self, authority: &Authority, receipt: Receipt) -> IssuedCertificate {
        IssuedCertificate {
            certificate_pem: self.certificate.pem(),
            private_key_pem: Zeroizing::new(self.key.serialize_pem()),
            ca_chain_pem: authority.chain_pem.clone(),
            fingerprint: self.fingerprint(),
            not_before: self.not_before,
            not_after: self.not_after,
            receipt,
        }
    }
}

pub(crate) struct Authority {
    signer: CertificateDer<'static>,
    key: Zeroizing<KeyPair>,
    chain_pem: String,
    valid_from: i64,
    valid_until: i64,
}

impl Authority {
    pub fn load() -> StartupResult<Option<Self>> {
        Secret::IssuerCaPem
            .read()?
            .map(Self::parse)
            .transpose()
            .map_err(|_| Secret::IssuerCaPem.invalid())
    }

    fn parse(input: Zeroizing<String>) -> Result<Self> {
        let blocks = pem::parse_many(input.as_bytes()).map_err(|_| Error::Invalid)?;
        if blocks.len() != input.matches(PEM_BEGIN).count()
            || blocks.len() != input.matches("-----END ").count()
        {
            return Err(Error::Invalid);
        }
        let mut chain = Vec::new();
        let mut key = None;
        for block in blocks {
            match block.tag() {
                CERTIFICATE => chain.push(CertificateDer::from(block.into_contents())),
                PRIVATE_KEY if key.is_none() => {
                    let der = Zeroizing::new(block.into_contents());
                    key = Some(Zeroizing::new(
                        KeyPair::try_from(der.as_slice()).map_err(|_| Error::Invalid)?,
                    ));
                }
                _ => return Err(Error::Invalid),
            }
        }
        let key = key.ok_or(Error::Invalid)?;
        let signer = chain.first().ok_or(Error::Invalid)?;
        let (valid_from, valid_until) = validate_chain(&chain, &key)?;
        Issuer::from_ca_cert_der(signer, &*key).map_err(|_| Error::Invalid)?;
        // Re-encode only parsed certificates. Never echo the input bundle or its headers.
        let chain_pem = chain
            .iter()
            .map(|der| pem::encode(&pem::Pem::new(CERTIFICATE, der.as_ref())))
            .collect();
        Ok(Self {
            signer: signer.clone(),
            key,
            chain_pem,
            valid_from,
            valid_until,
        })
    }

    pub fn issue(&self, id: &NodeId, ip: Ipv4Addr, days: ValidityDays) -> Result<Leaf> {
        if !ip.is_private() || matches!(id.as_str(), "." | "..") {
            return Err(Error::Invalid);
        }
        let start = OffsetDateTime::from_unix_timestamp(crate::registry::now()?)
            .map_err(|_| Error::Unavailable)?;
        let end = start + Duration::days(days.0.into());
        if start.unix_timestamp() < self.valid_from || end.unix_timestamp() > self.valid_until {
            return Err(Error::Unavailable);
        }
        let mut params = CertificateParams::default();
        params.not_before = start;
        params.not_after = end;
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, id.as_str());
        params.subject_alt_names = vec![
            SanType::URI(
                format!("spiffe://moe/node/{}", id.as_str())
                    .try_into()
                    .map_err(|_| Error::Invalid)?,
            ),
            SanType::IpAddress(ip.into()),
        ];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        params.use_authority_key_identifier_extension = true;
        let key = Zeroizing::new(
            KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|_| Error::Unavailable)?,
        );
        let issuer =
            Issuer::from_ca_cert_der(&self.signer, &*self.key).map_err(|_| Error::Unavailable)?;
        let certificate = params
            .signed_by(&*key, &issuer)
            .map_err(|_| Error::Unavailable)?;
        Ok(Leaf {
            certificate,
            key,
            not_before: start.unix_timestamp(),
            not_after: end.unix_timestamp(),
        })
    }
}

// The configured intermediate is the local trust boundary. Check every supplied
// parent link, even when the operator omits the offline root from the chain.
fn validate_chain(chain: &[CertificateDer<'_>], key: &KeyPair) -> Result<(i64, i64)> {
    let mut previous: Option<x509_parser::certificate::X509Certificate<'_>> = None;
    let mut from = i64::MIN;
    let mut until = i64::MAX;
    for (depth, der) in chain.iter().enumerate() {
        let (rest, cert) = x509_parser::parse_x509_certificate(der).map_err(|_| Error::Invalid)?;
        let constraints = cert
            .basic_constraints()
            .map_err(|_| Error::Invalid)?
            .ok_or(Error::Invalid)?
            .value;
        let usage = cert.key_usage().map_err(|_| Error::Invalid)?;
        let eku = cert.extended_key_usage().map_err(|_| Error::Invalid)?;
        if !rest.is_empty()
            || !constraints.ca
            || !cert.validity().is_valid()
            || constraints
                .path_len_constraint
                .is_some_and(|n| depth > n as usize)
            || usage.is_some_and(|u| !u.value.key_cert_sign())
            || eku.is_some_and(|u| !(u.value.any || (u.value.server_auth && u.value.client_auth)))
        {
            return Err(Error::Invalid);
        }
        if let Some(child) = previous {
            if child.issuer() != cert.subject() {
                return Err(Error::Invalid);
            }
            child
                .verify_signature(Some(cert.public_key()))
                .map_err(|_| Error::Invalid)?;
        } else if cert.subject() == cert.issuer()
            || cert.public_key().raw != key.subject_public_key_info()
        {
            return Err(Error::Invalid);
        }
        if cert.subject() == cert.issuer() {
            if depth + 1 != chain.len() {
                return Err(Error::Invalid);
            }
            cert.verify_signature(None).map_err(|_| Error::Invalid)?;
        }
        from = from.max(cert.validity().not_before.timestamp());
        until = until.min(cert.validity().not_after.timestamp());
        previous = Some(cert);
    }
    Ok((from, until))
}

#[cfg(test)]
mod tests;
