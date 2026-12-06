//! Windows TLS connector backed by Schannel.

use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::Arc;

use schannel::schannel_cred::{Direction, SchannelCred};
use schannel::tls_stream::{Builder, HandshakeError, TlsStream};

#[derive(Debug)]
struct WindowsStream(TlsStream<Box<dyn ureq::ReadWrite>>);

impl ureq::ReadWrite for WindowsStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.0.get_ref().socket()
    }
}

impl Read for WindowsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // `TlsStream` turns `SEC_I_CONTEXT_EXPIRED` (TLS `close_notify`) into clean `Ok(0)` EOF.
        self.0.read(buf)
    }
}

impl Write for WindowsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct WindowsTls;

impl ureq::TlsConnector for WindowsTls {
    fn connect(&self, dns_name: &str, io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        let host = dns_name.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(dns_name);
        let cred = SchannelCred::builder().acquire(Direction::Outbound)?;
        let mut builder = Builder::new();
        builder.domain(host);
        if host.parse::<IpAddr>().is_ok() {
            builder.use_sni(false);
        }
        let stream = builder.connect(cred, io).map_err(|err| match err {
            HandshakeError::Failure(e) => e,
            HandshakeError::Interrupted(_) => io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out"),
        })?;
        Ok(Box::new(WindowsStream(stream)))
    }
}

pub(super) fn connector() -> Arc<dyn ureq::TlsConnector> {
    Arc::new(WindowsTls)
}
