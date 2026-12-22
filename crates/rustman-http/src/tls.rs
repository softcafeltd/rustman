//! TLS for connections reqwest doesn't make, from the same options.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::version::{TLS12, TLS13};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    SupportedProtocolVersion,
};

use crate::client::{ClientOptions, TlsPin, read_pem};

/// The TLS side of `options`: which certificates are trusted, which one is
/// presented, and the versions offered. A proxy is not part of it.
pub(crate) fn client_config(options: &ClientOptions) -> Result<ClientConfig, String> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let versions: &[&SupportedProtocolVersion] = match options.tls.pin {
        TlsPin::Any => &[&TLS13, &TLS12],
        TlsPin::Tls12 => &[&TLS12],
        TlsPin::Tls13 => &[&TLS13],
    };
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(versions)
        .map_err(|e| e.to_string())?;
    let builder = if options.tls.accept_invalid_certs {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
    } else {
        builder.with_root_certificates(trusted(options)?)
    };
    let Some(cert) = &options.client_cert else {
        return Ok(builder.with_no_client_auth());
    };
    let unusable = |e: &dyn std::fmt::Display| {
        format!(
            "The client certificate {} and key {} can't be used: {e}",
            cert.cert_pem.display(),
            cert.key_pem.display()
        )
    };
    let chain =
        certificates(&read_pem(&cert.cert_pem, "client certificate")?).map_err(|e| unusable(&e))?;
    let key = PrivateKeyDer::from_pem_slice(&read_pem(&cert.key_pem, "client key")?)
        .map_err(|e| unusable(&e))?;
    builder
        .with_client_auth_cert(chain, key)
        .map_err(|e| unusable(&e))
}

fn trusted(options: &ClientOptions) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if let Some(path) = &options.ca_pem {
        let invalid = |e: &dyn std::fmt::Display| {
            format!(
                "The certificate authority file {} is not valid PEM: {e}",
                path.display()
            )
        };
        let extra =
            certificates(&read_pem(path, "certificate authority")?).map_err(|e| invalid(&e))?;
        if extra.is_empty() {
            return Err(format!(
                "The certificate authority file {} holds no certificate",
                path.display()
            ));
        }
        for certificate in extra {
            roots.add(certificate).map_err(|e| invalid(&e))?;
        }
    }
    Ok(roots)
}

fn certificates(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, rustls::pki_types::pem::Error> {
    CertificateDer::pem_slice_iter(pem).collect()
}

/// Takes whatever certificate the server shows, but still checks that the
/// server holds its key.
#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
