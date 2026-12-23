#![forbid(unsafe_code)]
//! Disposable loopback peer and control plane for the offline process suite.
//! Keys never leave process memory. stdout contains only the public leaf digest.
use moe_next::{Probe, config, run};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::{
    RootCertStore, ServerConfig, pki_types::PrivatePkcs8KeyDer, server::WebPkiClientVerifier,
};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    io::Write,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::TlsAcceptor;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let settings = config::load()?;
    let mut ca_params = CertificateParams::new(vec![])?;
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_key = KeyPair::generate()?;
    let ca = ca_params.self_signed(&ca_key)?;
    let issuer = Issuer::new(ca_params, ca_key);
    let key = KeyPair::generate()?;
    let leaf = CertificateParams::new(vec!["127.0.0.1".into()])?.signed_by(&key, &issuer)?;
    let client_key = KeyPair::generate()?;
    let client =
        CertificateParams::new(vec!["control.invalid".into()])?.signed_by(&client_key, &issuer)?;
    let probe = Probe::new(
        ca.pem().as_bytes(),
        format!("{}{}", client.pem(), client_key.serialize_pem()).as_bytes(),
    )?;
    let mut roots = RootCertStore::empty();
    roots.add(ca.der().clone())?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier =
        WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build()?;
    let server = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )?;
    let accept = TlsAcceptor::from(Arc::new(server));
    let listener = TcpListener::bind("127.0.0.1:9443").await?;
    println!("{}", hex::encode(Sha256::digest(leaf.der())));
    std::io::stdout().flush()?;
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let Ok(mut tls) = accept.accept(s).await else {
                continue;
            };
            let mut buf = [0; 4096];
            if tls.read(&mut buf).await.is_err() || !buf.starts_with(b"GET /snapshot ") {
                continue;
            }
            let t = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let pending = std::path::Path::new("pending").exists();
            let body = format!(
                r#"{{"schema_version":1,"server_id":"tw01","pending_import":{pending},
                "sample":{{"instance_id":"0123456789abcdef0123456789abcdef","generation":1,
                "sample_seq":4,"sampled_at_s":{t},"pending_import":false,"lifetime":{{"all":42}}}},
                "durable":{{"generation":1,"through_sample_seq":3,"last_second":{t}}}}}"#
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tls.write_all(response.as_bytes()).await;
            let _ = tls.shutdown().await;
        }
    });
    run(settings, probe).await?;
    Ok(())
}
