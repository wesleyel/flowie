//! Apple TLS connector backed by Security.framework (macOS and iOS).

use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::Arc;

use security_framework::secure_transport::{ClientBuilder, ClientHandshakeError, SslProtocol, SslStream};

#[derive(Debug)]
struct AppleStream(SslStream<Box<dyn ureq::ReadWrite>>);

impl ureq::ReadWrite for AppleStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.get_ref().socket()
    }
}

impl Read for AppleStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // `SslStream::read` already translates `errSSLClosedGraceful`, `errSSLClosedAbort`, and
        // `errSSLClosedNoNotify` into clean `Ok(0)` EOF.
        self.0.read(buf)
    }
}

impl Write for AppleStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct AppleTls;

impl ureq::TlsConnector for AppleTls {
    fn connect(&self, dns_name: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let host = dns_name.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(dns_name);
        let mut builder = ClientBuilder::new();
        builder.protocol_min(SslProtocol::TLS12);
        if host.parse::<IpAddr>().is_ok() {
            builder.use_sni(false);
        }
        let stream = builder.handshake(host, io).map_err(|err| match err {
            ClientHandshakeError::Failure(e) => io::Error::other(e),
            ClientHandshakeError::Interrupted(mid) => {
                io::Error::new(io::ErrorKind::TimedOut, format!("TLS handshake interrupted: {}", mid.error()))
            }
        })?;
        Ok(Box::new(AppleStream(stream)))
    }
}

pub(super) fn connector() -> Arc<dyn ureq::TlsConnector> {
    Arc::new(AppleTls)
}
