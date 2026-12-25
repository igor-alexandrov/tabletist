//! TLS for database connections on rustls, with libpq's `sslmode` meanings:
//! `prefer` and `require` encrypt without checking the certificate (unless
//! `require` has a CA file, which makes it `verify-ca`), `verify-ca` checks
//! the chain, `verify-full` checks the chain and the host.
//! `verify-ca` needs a CA file: any publicly trusted certificate chains to
//! the system roots, so without the host check those prove nothing (libpq
//! likewise turns `sslrootcert=system` into `verify-full`).

use std::path::Path;
use std::sync::Arc;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

use crate::{Error, Result, TlsMode};

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn tls_error(error: impl std::fmt::Display) -> Error {
    Error::Tls(error.to_string())
}

/// Why `verify-ca` without a CA file is refused.
const VERIFY_CA_NEEDS_A_CA_FILE: &str =
    "verify-ca needs a CA file; use verify-full to use the system certificates";

/// The rustls configuration for `mode`. `Disable` still gets one (the
/// connector needs it) but it is never used. Like libpq, `require` with a CA
/// file checks the chain against it (`verify-ca`).
pub(crate) fn client_config(mode: TlsMode, ca_file: Option<&Path>) -> Result<rustls::ClientConfig> {
    let mode = match (mode, ca_file) {
        (TlsMode::Require, Some(_)) => TlsMode::VerifyCa,
        _ => mode,
    };
    let provider = provider();
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(tls_error)?;
    let config = match mode {
        TlsMode::Disable | TlsMode::Prefer | TlsMode::Require => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify(provider)))
            .with_no_client_auth(),
        TlsMode::VerifyCa => {
            let ca_file = ca_file.ok_or_else(|| Error::Tls(VERIFY_CA_NEEDS_A_CA_FILE.into()))?;
            let verifier =
                WebPkiServerVerifier::builder_with_provider(roots(Some(ca_file))?, provider)
                    .build()
                    .map_err(tls_error)?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(IgnoreName(verifier)))
                .with_no_client_auth()
        }
        TlsMode::VerifyFull => builder
            .with_root_certificates(roots(ca_file)?)
            .with_no_client_auth(),
    };
    Ok(config)
}

/// Redis's TLS: the server's chain checked against `ca_file`, else the
/// system's roots, and its name unless `verify_host` is off; with a
/// client certificate and its key where both are named.
pub(crate) fn redis_config(
    ca_file: Option<&Path>,
    verify_host: bool,
    client: Option<(&Path, &Path)>,
) -> Result<rustls::ClientConfig> {
    use rustls::pki_types::PrivateKeyDer;
    let provider = provider();
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(tls_error)?;
    let roots = roots(ca_file)?;
    let builder = if verify_host {
        builder.with_root_certificates(roots)
    } else {
        let verifier = WebPkiServerVerifier::builder_with_provider(roots, provider)
            .build()
            .map_err(tls_error)?;
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(IgnoreName(verifier)))
    };
    let Some((cert, key)) = client else {
        return Ok(builder.with_no_client_auth());
    };
    let read = |path: &Path, error: &dyn std::fmt::Display| {
        Error::Tls(format!("could not read {}: {error}", path.display()))
    };
    let certificates = CertificateDer::pem_file_iter(cert)
        .map_err(|error| read(cert, &error))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|error| read(cert, &error))?;
    let key = PrivateKeyDer::from_pem_file(key).map_err(|error| read(key, &error))?;
    builder
        .with_client_auth_cert(certificates, key)
        .map_err(tls_error)
}

/// The CA file's certificates, or the operating system's roots. The file is
/// PEM, or one binary DER certificate (most `.cer` files), which mysql_async
/// also falls back to.
fn roots(ca_file: Option<&Path>) -> Result<Arc<rustls::RootCertStore>> {
    let mut roots = rustls::RootCertStore::empty();
    match ca_file {
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|error| {
                Error::Tls(format!("could not read {}: {error}", path.display()))
            })?;
            let certificates = certificates_of(&bytes, &path.display().to_string())?;
            for certificate in certificates {
                roots.add(certificate).map_err(tls_error)?;
            }
        }
        None => {
            roots.add_parsable_certificates(system_roots()?);
        }
    }
    Ok(Arc::new(roots))
}

/// The certificates `bytes` hold, PEM or one DER certificate, each one a
/// root rustls takes; `named` says where they came from in an error.
fn certificates_of(bytes: &[u8], named: &str) -> Result<Vec<CertificateDer<'static>>> {
    let mut check = rustls::RootCertStore::empty();
    let mut certificates = Vec::new();
    for certificate in CertificateDer::pem_slice_iter(bytes) {
        let certificate = certificate.map_err(tls_error)?;
        check.add(certificate.clone()).map_err(tls_error)?;
        certificates.push(certificate);
    }
    if certificates.is_empty() && !bytes.is_empty() {
        let certificate = CertificateDer::from(bytes.to_vec());
        check
            .add(certificate.clone())
            .map_err(|_| Error::Tls(format!("{named} holds no PEM or DER certificate")))?;
        certificates.push(certificate);
    }
    if certificates.is_empty() {
        return Err(Error::Tls(format!("{named} holds no certificates")));
    }
    Ok(certificates)
}

/// The certificates of a CA the caller has read and checked itself, to be
/// the only roots a `verify-full` connection trusts: no driver reads a
/// path again, and neither the system's certificates nor a driver's own
/// bundled list is trusted beside them ([`crate::Connection::connect_pinned`]).
#[derive(Clone, PartialEq, Eq)]
pub struct CaCertificates(Vec<CertificateDer<'static>>);

impl CaCertificates {
    /// The certificates in `bytes`, PEM or one DER certificate; an error
    /// where they hold none rustls can trust as a root.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        certificates_of(bytes, "the CA file").map(Self)
    }

    /// Each certificate, DER.
    pub(crate) fn der(&self) -> impl Iterator<Item = &[u8]> {
        self.0.iter().map(|certificate| certificate.as_ref())
    }

    /// rustls's configuration for `verify-full` against these roots alone.
    pub(crate) fn verify_full(&self) -> Result<rustls::ClientConfig> {
        let mut roots = rustls::RootCertStore::empty();
        for certificate in &self.0 {
            roots.add(certificate.clone()).map_err(tls_error)?;
        }
        Ok(rustls::ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(tls_error)?
            .with_root_certificates(Arc::new(roots))
            .with_no_client_auth())
    }
}

impl std::fmt::Debug for CaCertificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CaCertificates({} certificates)", self.0.len())
    }
}

/// Why a check against the system's certificates cannot be made.
const NO_SYSTEM_ROOTS: &str = "no trusted certificates found on this system";

/// The operating system's trusted root certificates: the Keychain's trust
/// settings on macOS, the system store on Windows, the CA bundle on Linux.
/// Only those rustls can use as roots are kept, since mysql_async fails the
/// connection on the first one it cannot add. Read afresh on each call, so
/// a certificate trusted while the app runs counts from the next connect.
pub(crate) fn system_roots() -> Result<Vec<CertificateDer<'static>>> {
    let mut check = rustls::RootCertStore::empty();
    let certificates: Vec<_> = rustls_native_certs::load_native_certs()
        .certs
        .into_iter()
        .filter(|certificate| check.add(certificate.clone()).is_ok())
        .collect();
    if certificates.is_empty() {
        return Err(Error::Tls(NO_SYSTEM_ROOTS.into()));
    }
    Ok(certificates)
}

/// libpq's `sslmode` for our mode. Certificate checks happen in rustls, so
/// every verifying mode is simply "require TLS" to tokio-postgres.
pub(crate) fn ssl_mode(mode: TlsMode) -> tokio_postgres::config::SslMode {
    use tokio_postgres::config::SslMode;
    match mode {
        TlsMode::Disable => SslMode::Disable,
        TlsMode::Prefer => SslMode::Prefer,
        TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => SslMode::Require,
    }
}

/// Accepts any certificate but still checks handshake signatures:
/// `prefer` and `require` in libpq do not verify the server.
#[derive(Debug)]
pub(crate) struct NoVerify(Arc<CryptoProvider>);

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Checks the certificate chain but not the host name (`verify-ca`).
#[derive(Debug)]
pub(crate) struct IgnoreName(pub(crate) Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for IgnoreName {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        match self
            .0
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
        {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Ok(ServerCertVerified::assertion()),
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.0
            .verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.0
            .verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

/// Whether a rustls error is anywhere in the chain (wrapped in io::Error by
/// tokio-rustls).
pub(crate) fn is_tls_error(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = current {
        if error.downcast_ref::<rustls::Error>().is_some() {
            return true;
        }
        if let Some(io) = error.downcast_ref::<std::io::Error>()
            && io
                .get_ref()
                .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some())
        {
            return true;
        }
        current = error.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

    #[test]
    fn redis_configs_build_with_and_without_the_host_check() {
        assert!(redis_config(None, true, None).is_ok());
        assert!(redis_config(None, false, None).is_ok());
        let missing = Path::new("/nonexistent/ca.pem");
        assert!(matches!(
            redis_config(Some(missing), true, None),
            Err(Error::Tls(_))
        ));
    }

    #[test]
    fn every_mode_builds_a_config() {
        for mode in [TlsMode::Disable, TlsMode::Prefer, TlsMode::Require] {
            assert!(client_config(mode, None).is_ok(), "{mode:?}");
        }
    }

    #[test]
    fn verify_ca_without_a_ca_file_is_refused() {
        match client_config(TlsMode::VerifyCa, None) {
            Err(Error::Tls(message)) => assert_eq!(message, VERIFY_CA_NEEDS_A_CA_FILE),
            other => panic!("expected a TLS error, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn verify_ca_with_a_ca_file_builds_a_config() {
        let dir = tempfile::tempdir().unwrap();
        let ca = dir.path().join("ca.pem");
        // A self-signed CA certificate; its key was thrown away.
        std::fs::write(&ca, include_str!("../tests/tls/ca.pem")).unwrap();
        assert!(client_config(TlsMode::VerifyCa, Some(&ca)).is_ok());
    }

    #[test]
    fn a_missing_or_empty_ca_file_is_a_tls_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.pem");
        assert!(matches!(
            client_config(TlsMode::VerifyFull, Some(&missing)),
            Err(Error::Tls(_))
        ));
        let garbage = dir.path().join("garbage.pem");
        std::fs::write(&garbage, "no certificates here").unwrap();
        // Neither PEM nor a DER certificate: the DER fallback refuses it too.
        match client_config(TlsMode::VerifyCa, Some(&garbage)) {
            Err(Error::Tls(message)) => {
                assert!(
                    message.ends_with("holds no PEM or DER certificate"),
                    "{message}"
                )
            }
            other => panic!("expected a TLS error, got {:?}", other.map(|_| ())),
        }
        // `require` with a CA file uses it, like libpq, so a bad one fails.
        assert!(matches!(
            client_config(TlsMode::Require, Some(&garbage)),
            Err(Error::Tls(_))
        ));
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, "").unwrap();
        match client_config(TlsMode::VerifyFull, Some(&empty)) {
            Err(Error::Tls(message)) => {
                assert!(message.ends_with("holds no certificates"), "{message}")
            }
            other => panic!("expected a TLS error, got {:?}", other.map(|_| ())),
        }
    }

    /// Most `.cer` files are one certificate in binary DER, not PEM.
    #[test]
    fn a_der_ca_file_builds_a_config() {
        let dir = tempfile::tempdir().unwrap();
        let ca = dir.path().join("ca.cer");
        // The same CA as ca.pem, written with `openssl x509 -outform der`.
        std::fs::write(&ca, include_bytes!("../tests/tls/ca.der")).unwrap();
        assert!(client_config(TlsMode::VerifyCa, Some(&ca)).is_ok());
        assert!(client_config(TlsMode::VerifyFull, Some(&ca)).is_ok());
    }

    #[test]
    fn pinned_certificates_are_read_from_bytes_and_trusted_alone() {
        let pem = include_bytes!("../tests/tls/ca.pem");
        let der = include_bytes!("../tests/tls/ca.der");
        let from_pem = CaCertificates::from_bytes(pem).unwrap();
        let from_der = CaCertificates::from_bytes(der).unwrap();
        assert_eq!(from_pem, from_der, "the same CA, either way");
        assert_eq!(from_pem.der().count(), 1);
        assert!(from_pem.verify_full().is_ok());
        assert_eq!(format!("{from_pem:?}"), "CaCertificates(1 certificates)");
        for bad in [
            &b""[..],
            b"not a certificate",
            b"-----BEGIN CERTIFICATE-----\nAA==\n",
        ] {
            assert!(CaCertificates::from_bytes(bad).is_err(), "{bad:?}");
        }
        // mysql_async is given those certificates and nothing of its own.
        let ssl = crate::mysql::pinned_ssl_opts(&from_pem);
        assert_eq!(ssl.root_certs().len(), 1);
        assert!(ssl.disable_built_in_roots());
        assert!(!ssl.accept_invalid_certs());
        assert!(!ssl.skip_domain_validation());
    }

    #[test]
    fn modes_map_to_sslmode() {
        use tokio_postgres::config::SslMode;
        assert!(matches!(ssl_mode(TlsMode::Disable), SslMode::Disable));
        assert!(matches!(ssl_mode(TlsMode::Prefer), SslMode::Prefer));
        for mode in [TlsMode::Require, TlsMode::VerifyCa, TlsMode::VerifyFull] {
            assert!(matches!(ssl_mode(mode), SslMode::Require), "{mode:?}");
        }
    }

    /// A verifier that fails every certificate with a fixed error.
    #[derive(Debug)]
    struct Failing(rustls::Error);

    impl ServerCertVerifier for Failing {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            Err(self.0.clone())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            Err(self.0.clone())
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            Err(self.0.clone())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            Vec::new()
        }
    }

    fn verify(verifier: &dyn ServerCertVerifier) -> bool {
        let name = ServerName::try_from("db.example.com").unwrap();
        verifier
            .verify_server_cert(
                &CertificateDer::from(vec![1, 2, 3]),
                &[],
                &name,
                &[],
                UnixTime::now(),
            )
            .is_ok()
    }

    #[test]
    fn verify_ca_ignores_only_a_name_mismatch() {
        let name = IgnoreName(Arc::new(Failing(rustls::Error::InvalidCertificate(
            CertificateError::NotValidForName,
        ))));
        assert!(verify(&name));
        let issuer = IgnoreName(Arc::new(Failing(rustls::Error::InvalidCertificate(
            CertificateError::UnknownIssuer,
        ))));
        assert!(!verify(&issuer));
    }

    #[test]
    fn no_verify_accepts_any_certificate() {
        assert!(verify(&NoVerify(provider())));
    }

    /// mysql_async builds its TLS config with rustls's process-default
    /// provider, which rustls only picks by itself when exactly one provider
    /// (ring) is compiled in. Enabling aws-lc anywhere would make MySQL TLS
    /// connections panic.
    #[test]
    fn exactly_one_crypto_provider_is_compiled_in() {
        let config = std::panic::catch_unwind(|| {
            rustls::ClientConfig::builder()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth()
        });
        assert!(
            config.is_ok(),
            "rustls could not choose a provider by itself"
        );
    }
}
