//! The certificate authority HTTPS interception signs with. Rustman never
//! installs it: the user exports the certificate and trusts it by hand.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustman_core::capture::ProxyCa;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

const CA_DAYS: i64 = 3_653;
const LEAF_DAYS: i64 = 365;
/// Certificates start a little early, for clients whose clock is behind.
const EARLY: Duration = Duration::days(1);
const MAX_LEAVES: usize = 500;

/// A new authority with a key of its own.
pub fn generate_ca(name: &str, now_millis: i64) -> Result<ProxyCa, String> {
    let key = KeyPair::generate().map_err(|e| e.to_string())?;
    let certificate = ca_params(name, now_millis)?
        .self_signed(&key)
        .map_err(|e| e.to_string())?;
    Ok(ProxyCa {
        name: name.to_owned(),
        cert_pem: certificate.pem(),
        key_pem: key.serialize_pem(),
        created_at: now_millis,
    })
}

/// The SHA-256 of a PEM certificate, as systems show it.
pub fn fingerprint(cert_pem: &str) -> Result<String, String> {
    let der = CertificateDer::from_pem_slice(cert_pem.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for byte in Sha256::digest(&der) {
        if !out.is_empty() {
            out.push(':');
        }
        let _ = write!(out, "{byte:02X}");
    }
    Ok(out)
}

/// Signs certificates for the hosts being intercepted.
pub struct CertificateAuthority {
    issuer: Issuer<'static, KeyPair>,
    certificate: CertificateDer<'static>,
    leaves: Mutex<Leaves>,
}

impl std::fmt::Debug for CertificateAuthority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CertificateAuthority(..)")
    }
}

impl CertificateAuthority {
    pub fn load(stored: &ProxyCa) -> Result<Self, String> {
        let key = KeyPair::from_pem(&stored.key_pem).map_err(|e| e.to_string())?;
        let certificate = CertificateDer::from_pem_slice(stored.cert_pem.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            issuer: Issuer::new(ca_params(&stored.name, stored.created_at)?, key),
            certificate,
            leaves: Mutex::default(),
        })
    }

    /// What a server for `host` presents, made on first use.
    pub(super) fn server_config(
        &self,
        host: &str,
        now_millis: i64,
    ) -> Result<Arc<ServerConfig>, String> {
        let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
        let mut leaves = self.leaves.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = leaves.get(&host) {
            return Ok(known);
        }
        let config = Arc::new(self.sign(&host, now_millis)?);
        leaves.put(host, Arc::clone(&config));
        Ok(config)
    }

    fn sign(&self, host: &str, now_millis: i64) -> Result<ServerConfig, String> {
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        let mut params = CertificateParams::default();
        params.subject_alt_names = vec![match host.parse::<IpAddr>() {
            Ok(address) => SanType::IpAddress(address),
            Err(_) => SanType::DnsName(host.try_into().map_err(|_| "not a host name".to_owned())?),
        }];
        params.distinguished_name = named(host.get(..64).unwrap_or(host));
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        (params.not_before, params.not_after) = validity(now_millis, LEAF_DAYS)?;
        let leaf = params
            .signed_by(&key, &self.issuer)
            .map_err(|e| e.to_string())?;
        let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let mut config =
            ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_no_client_auth()
                .with_single_cert(vec![leaf.der().clone(), self.certificate.clone()], key)
                .map_err(|e| e.to_string())?;
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(config)
    }
}

/// The same for the certificate and for signing with it later, so what it
/// signs names its issuer exactly.
fn ca_params(name: &str, created_at: i64) -> Result<CertificateParams, String> {
    let mut params = CertificateParams::default();
    params.distinguished_name = named(name);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    (params.not_before, params.not_after) = validity(created_at, CA_DAYS)?;
    Ok(params)
}

fn named(name: &str) -> DistinguishedName {
    let mut distinguished = DistinguishedName::new();
    distinguished.push(DnType::CommonName, name);
    distinguished
}

fn validity(from_millis: i64, days: i64) -> Result<(OffsetDateTime, OffsetDateTime), String> {
    let from = OffsetDateTime::from_unix_timestamp(from_millis.div_euclid(1000))
        .map_err(|e| e.to_string())?;
    let until = from
        .checked_add(Duration::days(days))
        .ok_or("the date is out of range")?;
    Ok((from.checked_sub(EARLY).unwrap_or(from), until))
}

/// The certificates used last, by host.
#[derive(Default)]
struct Leaves {
    by_host: HashMap<String, (Arc<ServerConfig>, u64)>,
    uses: u64,
}

impl Leaves {
    fn get(&mut self, host: &str) -> Option<Arc<ServerConfig>> {
        self.uses += 1;
        let (config, last_use) = self.by_host.get_mut(host)?;
        *last_use = self.uses;
        Some(Arc::clone(config))
    }

    fn put(&mut self, host: String, config: Arc<ServerConfig>) {
        if self.by_host.len() >= MAX_LEAVES
            && let Some(oldest) = self
                .by_host
                .iter()
                .min_by_key(|(_, (_, last_use))| *last_use)
                .map(|(host, _)| host.clone())
        {
            self.by_host.remove(&oldest);
        }
        self.by_host.insert(host, (config, self.uses));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_766_400_000_000;

    #[test]
    fn a_stored_authority_loads_and_signs_names_and_addresses() {
        let stored = generate_ca("Rustman Local Proxy CA test", NOW).unwrap();
        let ca = CertificateAuthority::load(&stored).unwrap();
        for host in ["api.test", "127.0.0.1", "[::1]"] {
            ca.server_config(host, NOW).unwrap();
        }
        assert!(ca.server_config("not a host é", NOW).is_err());
        let first = ca.server_config("api.test", NOW).unwrap();
        let again = ca.server_config("API.test", NOW).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
    }

    #[test]
    fn every_authority_has_its_own_key_and_never_prints_it() {
        let (a, b) = (
            generate_ca("n", NOW).unwrap(),
            generate_ca("n", NOW).unwrap(),
        );
        assert_ne!(a.key_pem, b.key_pem);
        let print = fingerprint(&a.cert_pem).unwrap();
        assert_ne!(print, fingerprint(&b.cert_pem).unwrap());
        assert_eq!(print.split(':').count(), 32);
        assert!(!format!("{a:?}").contains("PRIVATE KEY"));
        assert!(!a.cert_pem.contains("PRIVATE KEY"));
    }

    #[test]
    fn the_host_unused_longest_is_forgotten_first() {
        let stored = generate_ca("n", NOW).unwrap();
        let ca = CertificateAuthority::load(&stored).unwrap();
        let config = ca.server_config("a.test", NOW).unwrap();
        let mut leaves = Leaves::default();
        for n in 0..MAX_LEAVES {
            assert!(leaves.get(&n.to_string()).is_none());
            leaves.put(n.to_string(), Arc::clone(&config));
        }
        assert!(leaves.get("0").is_some());
        leaves.put("new".into(), config);
        assert!(leaves.get("1").is_none());
        assert!(leaves.get("0").is_some() && leaves.get("new").is_some());
    }

    #[test]
    fn a_broken_stored_authority_is_an_error() {
        let mut stored = generate_ca("n", NOW).unwrap();
        stored.key_pem = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----".into();
        assert!(CertificateAuthority::load(&stored).is_err());
        assert!(fingerprint("nothing").is_err());
    }
}
