//! Stub TLS connector for wasm targets (the browser uses `fetch`, never blocking `ureq`).

use std::io;
use std::sync::Arc;

struct WasmTls;

impl ureq::TlsConnector for WasmTls {
    fn connect(&self, _dns_name: &str, _io: Box<dyn ureq::ReadWrite>) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "blocking TLS is not supported on wasm").into())
    }
}

pub(super) fn connector() -> Arc<dyn ureq::TlsConnector> {
    Arc::new(WasmTls)
}
