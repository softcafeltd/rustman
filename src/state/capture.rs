//! The capture proxy as the app shows it.

use rustman_core::capture::ProxyCa;

/// The certificate authority without its private key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaInfo {
    pub name: String,
    pub fingerprint: String,
    pub cert_pem: String,
    pub created_at: i64,
}

impl CaInfo {
    pub fn of(ca: &ProxyCa) -> Result<Self, String> {
        Ok(Self {
            name: ca.name.clone(),
            fingerprint: rustman_serve::fingerprint(&ca.cert_pem)?,
            cert_pem: ca.cert_pem.clone(),
            created_at: ca.created_at,
        })
    }
}

#[derive(Debug, Default)]
pub struct CapturePanel {
    pub ca: Option<CaInfo>,
    /// How the last action on the certificate went.
    pub ca_outcome: Option<Result<String, String>>,
}
