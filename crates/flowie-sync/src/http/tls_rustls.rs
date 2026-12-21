//! Linux / Unix TLS connector backed by `rustls` with the OS root certificate store.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock};

use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use rustls_pki_types::ServerName;

struct RustlsStream(StreamOwned<ClientConnection, Box<dyn ureq::ReadWrite>>);

impl fmt::Debug for RustlsStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RustlsStream").finish()
    }
}

impl ureq::ReadWrite for RustlsStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.get_ref().socket()
    }
}

impl Read for RustlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // `rustls` 0.23 translates a received TLS `close_notify` alert directly into `Ok(0)` EOF.
        self.0.read(buf)
    }
}

impl Write for RustlsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct RustlsTls(Arc<ClientConfig>);

impl ureq::TlsConnector for RustlsTls {
    fn connect(&self, dns_name: &str, mut io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let host = dns_name.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(dns_name);
        let server_name = ServerName::try_from(host)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid server name '{host}': {e}")))?
            .to_owned();
        let mut conn = ClientConnection::new(Arc::clone(&self.0), server_name)
            .map_err(|e| io::Error::other(format!("TLS connection creation failed: {e}")))?;
        conn.complete_io(&mut io)?;
        Ok(Box::new(RustlsStream(StreamOwned::new(conn, io))))
    }
}

fn root_certs() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    if let Ok(certs) = rustls_native_certs::load_native_certs() {
        roots.add_parsable_certificates(certs);
    }
    roots
}

pub(super) fn connector() -> Arc<dyn ureq::TlsConnector> {
    static CONNECTOR: OnceLock<Arc<dyn ureq::TlsConnector>> = OnceLock::new();
    Arc::clone(CONNECTOR.get_or_init(|| with_roots(root_certs())))
}

#[cfg(target_os = "android")]
pub(super) fn android_connector(issuers: Vec<Vec<u8>>) -> Option<Arc<dyn ureq::TlsConnector>> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(issuers.into_iter().map(rustls_pki_types::CertificateDer::from));
    (!roots.is_empty()).then(|| with_roots(roots))
}

fn with_roots(roots: RootCertStore) -> Arc<dyn ureq::TlsConnector> {
    // `rustls` 0.23.48 deprecated `ring::default_provider()` for lacking post-quantum key
    // exchange; keep `ring` so Linux builds avoid `aws-lc-sys` CMake/NASM build requirements.
    #[allow(deprecated)]
    let config = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS12, &rustls::version::TLS13])
        .expect("ring provider supports TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(RustlsTls(Arc::new(config)))
}
