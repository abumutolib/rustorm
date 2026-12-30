//! Verified TLS through rustls. There is no option to skip verification.

use crate::error::{OrmError, OrmResult};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ClientConfig, RootCertStore};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

/// Trust anchors and optional client identity for verified TLS.
#[derive(Clone)]
pub struct TlsConfig {
    roots: RootCertStore,
    identity: Option<Arc<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)>>,
}

fn certificates(pem: &[u8]) -> OrmResult<Vec<CertificateDer<'static>>> {
    let certs: Vec<_> = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<_, _>>()
        .map_err(|_| OrmError::Tls("certificate is not valid PEM".into()))?;
    if certs.is_empty() {
        return Err(OrmError::Tls("no certificate found in PEM input".into()));
    }
    Ok(certs)
}

impl TlsConfig {
    /// Trust the operating system's root certificates.
    pub fn system_roots() -> OrmResult<Self> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        if roots.is_empty() {
            return Err(OrmError::Tls("no usable system root certificates".into()));
        }
        Ok(TlsConfig {
            roots,
            identity: None,
        })
    }

    /// Trust only the certificate authorities in this PEM bundle.
    pub fn with_ca_pem(pem: &[u8]) -> OrmResult<Self> {
        let mut roots = RootCertStore::empty();
        for cert in certificates(pem)? {
            roots
                .add(cert)
                .map_err(|e| OrmError::Tls(format!("unusable CA certificate: {e}")))?;
        }
        Ok(TlsConfig {
            roots,
            identity: None,
        })
    }

    /// Like [`TlsConfig::with_ca_pem`], reading the bundle from a file.
    pub fn with_ca_file(path: impl AsRef<Path>) -> OrmResult<Self> {
        let pem = std::fs::read(path)
            .map_err(|e| OrmError::Tls(format!("cannot read CA file: {}", e.kind())))?;
        Self::with_ca_pem(&pem)
    }

    /// Authenticate with a client certificate chain and its private key (PEM).
    pub fn client_identity(mut self, cert_pem: &[u8], key_pem: &[u8]) -> OrmResult<Self> {
        let key = PrivateKeyDer::from_pem_slice(key_pem)
            .map_err(|_| OrmError::Tls("client key is not a valid PEM private key".into()))?;
        self.identity = Some(Arc::new((certificates(cert_pem)?, key)));
        Ok(self)
    }

    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn connector(&self) -> OrmResult<tokio_postgres_rustls::MakeRustlsConnect> {
        let error = |e: rustls::Error| OrmError::Tls(e.to_string());
        // An explicit provider: no process-global rustls state is installed or required.
        let builder = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(error)?
        .with_root_certificates(self.roots.clone());
        let config = match &self.identity {
            Some(identity) => builder
                .with_client_auth_cert(identity.0.clone(), identity.1.clone_key())
                .map_err(error)?,
            None => builder.with_no_client_auth(),
        };
        Ok(tokio_postgres_rustls::MakeRustlsConnect::new(config))
    }
}

impl fmt::Debug for TlsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsConfig")
            .field("roots", &self.roots.len())
            .field("client_identity", &self.identity.is_some())
            .finish()
    }
}
