use super::*;
use rcgen::{BasicConstraints, IsCa};
use rustls::{
    RootCertStore,
    client::{WebPkiServerVerifier, danger::ServerCertVerifier},
    pki_types::{ServerName, UnixTime},
    server::WebPkiClientVerifier,
};
use std::sync::Arc;

fn params(name: &str) -> CertificateParams {
    let mut ca = CertificateParams::default();
    ca.distinguished_name = DistinguishedName::new();
    ca.distinguished_name.push(DnType::CommonName, name);
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    ca
}

fn bundle(chain: &[&rcgen::Certificate], key: &KeyPair) -> Zeroizing<String> {
    let mut pem = Zeroizing::new(String::new());
    for cert in chain {
        pem.push_str(&cert.pem());
    }
    pem.push_str(&Zeroizing::new(key.serialize_pem()));
    pem
}

#[test]
fn issued_leaf_is_valid_for_both_rustls_roles() {
    let root_key = Zeroizing::new(KeyPair::generate().unwrap());
    let root = params("Root").self_signed(&*root_key).unwrap();
    let signer = Issuer::new(params("Root"), &*root_key);
    let key = Zeroizing::new(KeyPair::generate().unwrap());
    let intermediate = params("Intermediate").signed_by(&*key, &signer).unwrap();
    let authority = Authority::parse(bundle(&[&intermediate, &root], &key)).unwrap();
    let id = NodeId::try_from("tw01".to_owned()).unwrap();
    let ip = Ipv4Addr::new(10, 24, 0, 1);
    let leaf = authority
        .issue(&id, ip, ValidityDays::try_from(MAX_DAYS).unwrap())
        .unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = RootCertStore::empty();
    roots.add(root.der().clone()).unwrap();
    let roots = Arc::new(roots);
    let parents = std::slice::from_ref(intermediate.der());
    let now = UnixTime::now();
    let server = WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone())
        .build()
        .unwrap();
    server
        .verify_server_cert(
            leaf.certificate.der(),
            parents,
            &ServerName::from(ip),
            &[],
            now,
        )
        .unwrap();
    let client = WebPkiClientVerifier::builder_with_provider(roots, provider)
        .build()
        .unwrap();
    client
        .verify_client_cert(leaf.certificate.der(), parents, now)
        .unwrap();
    assert!(
        authority
            .issue(&id, Ipv4Addr::LOCALHOST, ValidityDays::default())
            .is_err()
    );
    assert!(
        authority
            .issue(
                &NodeId::try_from("..".to_owned()).unwrap(),
                ip,
                ValidityDays::default()
            )
            .is_err()
    );
}

#[test]
fn invalid_or_inappropriate_signers_fail_closed() {
    let root_key = Zeroizing::new(KeyPair::generate().unwrap());
    let root = params("Root").self_signed(&*root_key).unwrap();
    let signer = Issuer::new(params("Root"), &*root_key);
    let key = Zeroizing::new(KeyPair::generate().unwrap());
    let intermediate = params("Intermediate").signed_by(&*key, &signer).unwrap();
    assert!(Authority::parse(bundle(&[&intermediate], &key)).is_ok());
    assert!(Authority::parse(bundle(&[&root], &root_key)).is_err());
    assert!(Authority::parse(bundle(&[&intermediate], &root_key)).is_err());
    let other = params("Root").self_signed(&*key).unwrap();
    assert!(Authority::parse(bundle(&[&intermediate, &other], &key)).is_err());
    let mut expired = params("Expired");
    expired.not_after = OffsetDateTime::UNIX_EPOCH;
    let mut no_sign = params("No signing");
    no_sign.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    for bad in [CertificateParams::default(), expired, no_sign] {
        let cert = bad.signed_by(&*key, &signer).unwrap();
        assert!(Authority::parse(bundle(&[&cert], &key)).is_err());
    }
    let mut short = params("Short");
    short.not_after = OffsetDateTime::now_utc() + Duration::days(5);
    let cert = short.signed_by(&*key, &signer).unwrap();
    let authority = Authority::parse(bundle(&[&cert], &key)).unwrap();
    let id = NodeId::try_from("tw01".to_owned()).unwrap();
    assert!(
        authority
            .issue(&id, Ipv4Addr::new(10, 24, 0, 1), ValidityDays::default())
            .is_err()
    );
}
