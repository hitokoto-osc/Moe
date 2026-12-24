#![forbid(unsafe_code)]
//! Disposable loopback peer and control plane for the offline process suite.
//! Keys never leave process memory. stdout contains only the public leaf digest.
use moe_next::{Probe, config, run};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::{
    RootCertStore, ServerConfig, pki_types::PrivatePkcs8KeyDer, server::WebPkiClientVerifier,
};
use sha2::{Digest, Sha256};
use std::{error::Error, io::Write, net::Ipv4Addr, sync::Arc};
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
    let mut addresses = vec![Ipv4Addr::LOCALHOST];
    if std::path::Path::new("multiple").exists() {
        addresses.push(Ipv4Addr::new(127, 0, 0, 2));
    }
    for address in addresses {
        let key = KeyPair::generate()?;
        let leaf = CertificateParams::new(vec![address.to_string()])?.signed_by(&key, &issuer)?;
        let server = ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?
            .with_client_cert_verifier(verifier.clone())
            .with_single_cert(
                vec![leaf.der().clone()],
                PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
            )?;
        let accept = TlsAcceptor::from(Arc::new(server));
        let listener = TcpListener::bind((address, 9443)).await?;
        println!("{}", hex::encode(Sha256::digest(leaf.der())));
        std::io::stdout().flush()?;
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let accept = accept.clone();
                tokio::spawn(async move {
                    let _ = serve(accept, stream, address).await;
                });
            }
        });
    }
    run(settings, probe).await?;
    Ok(())
}

async fn serve(
    accept: TlsAcceptor,
    stream: tokio::net::TcpStream,
    address: Ipv4Addr,
) -> std::io::Result<()> {
    let mut tls = accept.accept(stream).await?;
    let mut buf = [0; 4096];
    let read = tls.read(&mut buf).await?;
    if !buf[..read].starts_with(b"GET /snapshot ") {
        return Ok(());
    }
    let file = |ext: &str| std::path::PathBuf::from(format!("{address}.{ext}"));
    let body = tokio::fs::read(file("json")).await?;
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    tls.write_all(headers.as_bytes()).await?;
    if file("stall").exists() {
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    }
    if file("barrier").exists() {
        tokio::fs::write(file("ready"), []).await?;
        let other = if address == Ipv4Addr::LOCALHOST {
            "127.0.0.2.ready"
        } else {
            "127.0.0.1.ready"
        };
        for _ in 0..150 {
            if std::path::Path::new(other).exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    tls.write_all(&body).await?;
    tls.shutdown().await
}
