use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::services::http::{ClientCert, ClientOptions, ProxyOptions, TlsOptions};

/// Settings, Network & TLS: the certificate authority, client certificate
/// and proxy, as typed. Empty means not used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSettings {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ca_pem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_cert_pem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_key_pem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proxy_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proxy_bypass: String,
}

/// One field of [`NetworkSettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkField {
    CaPem,
    ClientCertPem,
    ClientKeyPem,
    ProxyUrl,
    ProxyBypass,
}

impl NetworkField {
    /// Whether the field names a file, so it gets a Browse button.
    pub fn is_file(self) -> bool {
        matches!(self, Self::CaPem | Self::ClientCertPem | Self::ClientKeyPem)
    }
}

fn path(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

impl NetworkSettings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn field_mut(&mut self, field: NetworkField) -> &mut String {
        match field {
            NetworkField::CaPem => &mut self.ca_pem,
            NetworkField::ClientCertPem => &mut self.client_cert_pem,
            NetworkField::ClientKeyPem => &mut self.client_key_pem,
            NetworkField::ProxyUrl => &mut self.proxy_url,
            NetworkField::ProxyBypass => &mut self.proxy_bypass,
        }
    }

    pub fn field(&self, field: NetworkField) -> &str {
        match field {
            NetworkField::CaPem => &self.ca_pem,
            NetworkField::ClientCertPem => &self.client_cert_pem,
            NetworkField::ClientKeyPem => &self.client_key_pem,
            NetworkField::ProxyUrl => &self.proxy_url,
            NetworkField::ProxyBypass => &self.proxy_bypass,
        }
    }

    /// Whether a proxy is set.
    pub fn uses_proxy(&self) -> bool {
        !self.proxy_url.trim().is_empty()
    }

    /// The client options these settings describe with `tls`, or why they
    /// are incomplete: a certificate without its key, or the other way round.
    pub fn client_options(&self, tls: TlsOptions) -> Result<ClientOptions, String> {
        let client_cert = match (path(&self.client_cert_pem), path(&self.client_key_pem)) {
            (Some(cert_pem), Some(key_pem)) => Some(ClientCert { cert_pem, key_pem }),
            (None, None) => None,
            (Some(_), None) => {
                return Err("The client certificate needs its private key file too".to_owned());
            }
            (None, Some(_)) => {
                return Err("The private key needs its client certificate file too".to_owned());
            }
        };
        Ok(ClientOptions {
            tls,
            ca_pem: path(&self.ca_pem),
            client_cert,
            proxy: self.uses_proxy().then(|| ProxyOptions {
                url: self.proxy_url.trim().to_owned(),
                bypass: self.proxy_bypass.trim().to_owned(),
            }),
            cookies: None,
            pool_max_idle_per_host: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_settings_change_nothing_and_write_nothing() {
        let settings = NetworkSettings::default();
        assert!(settings.is_empty());
        assert_eq!(serde_json::to_string(&settings).unwrap(), "{}");
        let options = settings.client_options(TlsOptions::default()).unwrap();
        assert_eq!(options, ClientOptions::default());
    }

    #[test]
    fn a_certificate_needs_its_key_and_blank_fields_are_unset() {
        let mut settings = NetworkSettings {
            client_cert_pem: "/c.pem".into(),
            ..NetworkSettings::default()
        };
        assert!(
            settings
                .client_options(TlsOptions::default())
                .unwrap_err()
                .contains("private key")
        );
        settings.client_key_pem = "/k.pem".into();
        settings.proxy_url = "  ".into();
        let options = settings.client_options(TlsOptions::default()).unwrap();
        assert!(options.client_cert.is_some());
        assert!(options.proxy.is_none(), "a blank proxy is no proxy");
    }
}
