use std::path::{Path, PathBuf};
use std::sync::Arc;

use reqwest::redirect::Policy;
use reqwest::tls::Version;
use reqwest::{Certificate, Client, ClientBuilder, Identity, NoProxy, Proxy};

const USER_AGENT: &str = concat!("rustman/", env!("CARGO_PKG_VERSION"));

/// Hosts never sent through a proxy, whatever the environment says: a
/// proxy can't reach the user's own machine, and browsers bypass it too.
const LOOPBACK: &str = "localhost,127.0.0.0/8,::1";

/// Connection-level TLS behaviour, for endpoints a browser or curl reaches but
/// a default rustls client does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TlsOptions {
    /// Accept self-signed, untrusted or mismatched certificates, like `curl -k`.
    pub accept_invalid_certs: bool,
    /// Offer only HTTP/1.1 in ALPN. Some servers and middleboxes reset the
    /// connection when offered `h2`, and unlike a browser a plain client
    /// doesn't retry without it.
    pub http1_only: bool,
    pub pin: TlsPin,
}

/// Everything that shapes the HTTP client: TLS behaviour, extra trusted
/// certificate authorities, a client certificate, and a proxy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientOptions {
    pub tls: TlsOptions,
    /// A PEM file of certificate authorities trusted on top of the system's.
    pub ca_pem: Option<PathBuf>,
    /// A certificate the client presents when a server asks for one.
    pub client_cert: Option<ClientCert>,
    /// A proxy for every request, instead of the ones the environment names.
    pub proxy: Option<ProxyOptions>,
    /// The jar cookies are kept in and sent from; `None` gives the client a
    /// private one.
    pub cookies: Option<crate::CookieJar>,
    pub pool_max_idle_per_host: Option<usize>,
}

/// A client certificate and its private key, each a PEM file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCert {
    pub cert_pem: PathBuf,
    pub key_pem: PathBuf,
}

/// A proxy URL, with `user:pass@` before the host when it needs a login,
/// and the hosts that skip it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyOptions {
    pub url: String,
    /// Comma-separated hosts, domains or CIDR ranges sent directly, as in
    /// `NO_PROXY`. Loopback hosts always are.
    pub bypass: String,
}

/// The TLS version the handshake is restricted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsPin {
    #[default]
    Any,
    /// For servers that break on 1.3.
    Tls12,
    /// For servers that require it.
    Tls13,
}

/// A client with cookie storage and the given TLS behaviour, or why reqwest
/// rejected the combination.
///
/// TLS settings live on the client because it owns the connection pool, so
/// changing them means building a new one.
pub fn try_build_client(options: TlsOptions) -> Result<Client, String> {
    try_build_client_with(&ClientOptions {
        tls: options,
        ..ClientOptions::default()
    })
}

/// A client for `options`, or why it can't be built: an unreadable or
/// malformed certificate file, a bad proxy URL, or TLS settings reqwest
/// rejects. Errors name the file at fault.
pub fn try_build_client_with(options: &ClientOptions) -> Result<Client, String> {
    let builder = match &options.cookies {
        Some(jar) => Client::builder().cookie_provider(Arc::new(jar.clone())),
        None => Client::builder().cookie_store(true),
    };
    build(builder.user_agent(USER_AGENT), options, env_proxies())
}

/// A client that passes other programs' requests on: it adds no cookies and
/// no `User-Agent`, and ignores the proxies the environment names, which may
/// be the very proxy using it.
pub fn try_build_forwarding_client(options: &ClientOptions) -> Result<Client, String> {
    build(Client::builder().no_proxy(), options, Vec::new())
}

fn build(
    builder: ClientBuilder,
    options: &ClientOptions,
    other_proxies: Vec<Proxy>,
) -> Result<Client, String> {
    let tls = options.tls;
    // Bodies are decoded in `response::read`, behind the size cap.
    // Redirects are followed in `transport`, which strips what they mustn't
    // carry to another host.
    let mut builder = builder
        .redirect(Policy::none())
        .dns_resolver(Arc::new(crate::timing::TimedResolver))
        .connector_layer(crate::timing::TimedConnect)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd();
    if let Some(idle) = options.pool_max_idle_per_host {
        builder = builder.pool_max_idle_per_host(idle);
    }
    if tls.accept_invalid_certs {
        builder = builder
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true);
    }
    if tls.http1_only {
        builder = builder.http1_only();
    }
    let pinned = match tls.pin {
        TlsPin::Any => None,
        TlsPin::Tls12 => Some(Version::TLS_1_2),
        TlsPin::Tls13 => Some(Version::TLS_1_3),
    };
    if let Some(version) = pinned {
        builder = builder.min_tls_version(version).max_tls_version(version);
    }
    if let Some(path) = &options.ca_pem {
        let certificates = Certificate::from_pem_bundle(&read_pem(path, "certificate authority")?)
            .map_err(|e| {
                format!(
                    "The certificate authority file {} is not valid PEM: {e}",
                    path.display()
                )
            })?;
        if certificates.is_empty() {
            return Err(format!(
                "The certificate authority file {} holds no certificate",
                path.display()
            ));
        }
        builder = builder.tls_certs_merge(certificates);
    }
    if let Some(cert) = &options.client_cert {
        let mut pem = read_pem(&cert.cert_pem, "client certificate")?;
        pem.push(b'\n');
        pem.extend(read_pem(&cert.key_pem, "client key")?);
        let identity = Identity::from_pem(&pem).map_err(|e| {
            format!(
                "The client certificate {} and key {} can't be used: {e}",
                cert.cert_pem.display(),
                cert.key_pem.display()
            )
        })?;
        builder = builder.identity(identity);
    }
    match &options.proxy {
        Some(proxy) => builder = builder.proxy(explicit_proxy(proxy)?),
        None => {
            for proxy in other_proxies {
                builder = builder.proxy(proxy);
            }
        }
    }
    builder.build().map_err(|e| e.to_string())
}

/// The bytes of the PEM file at `path`, or an error naming it as `what`.
pub(crate) fn read_pem(path: &Path, what: &str) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 1024 * 1024;
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Can't read the {what} file {}: {e}", path.display()))?
        .len();
    if size > LIMIT {
        return Err(format!(
            "The {what} file {} is larger than 1 MB",
            path.display()
        ));
    }
    std::fs::read(path).map_err(|e| format!("Can't read the {what} file {}: {e}", path.display()))
}

/// The proxy `options` describe, never used for loopback hosts or the
/// listed bypass hosts.
fn explicit_proxy(options: &ProxyOptions) -> Result<Proxy, String> {
    let url = options.url.trim();
    let proxy = Proxy::all(url).map_err(|e| format!("The proxy URL {url:?} is not valid: {e}"))?;
    let listed = options.bypass.trim();
    let bypass = if listed.is_empty() {
        LOOPBACK.to_owned()
    } else {
        format!("{LOOPBACK},{listed}")
    };
    Ok(proxy.no_proxy(NoProxy::from_string(&bypass)))
}

/// The proxies `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` (or their
/// lower-case forms) name, read as reqwest reads them, but never used for
/// [`LOOPBACK`] hosts or those `NO_PROXY` lists. The first that applies to
/// a URL wins, so a scheme's own proxy goes before `ALL_PROXY`.
fn env_proxies() -> Vec<Proxy> {
    let bypass = match first_env(&["NO_PROXY", "no_proxy"]) {
        Some(listed) => format!("{LOOPBACK},{listed}"),
        None => LOOPBACK.to_owned(),
    };
    let proxies = [
        first_env(&["HTTP_PROXY", "http_proxy"]).and_then(|url| Proxy::http(url).ok()),
        first_env(&["HTTPS_PROXY", "https_proxy"]).and_then(|url| Proxy::https(url).ok()),
        first_env(&["ALL_PROXY", "all_proxy"]).and_then(|url| Proxy::all(url).ok()),
    ];
    proxies
        .into_iter()
        .flatten()
        .map(|proxy| proxy.no_proxy(NoProxy::from_string(&bypass)))
        .collect()
}

fn first_env(names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| std::env::var(name).ok())
}

/// [`try_build_client`], falling back to default TLS settings (and logging
/// why) when `options` are rejected. Fails only when even those can't be
/// set up, as with a broken system certificate store.
pub fn build_client_with(options: TlsOptions) -> Result<Client, String> {
    try_build_client(options).or_else(|err| {
        eprintln!("HTTP client: {err}; falling back to default TLS settings");
        try_build_client(TlsOptions::default())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_combination_builds_without_falling_back() {
        for accept_invalid_certs in [false, true] {
            for http1_only in [false, true] {
                for pin in [TlsPin::Any, TlsPin::Tls12, TlsPin::Tls13] {
                    let options = TlsOptions {
                        accept_invalid_certs,
                        http1_only,
                        pin,
                    };
                    assert!(try_build_client(options).is_ok(), "{options:?}");
                }
            }
        }
    }

    #[test]
    fn a_pool_size_builds_including_none_idle() {
        for idle in [0, 1, 2_000] {
            let options = ClientOptions {
                pool_max_idle_per_host: Some(idle),
                ..ClientOptions::default()
            };
            assert!(try_build_client_with(&options).is_ok(), "{idle}");
        }
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/tls")
            .join(name)
    }

    #[test]
    fn a_ca_file_a_client_certificate_and_a_proxy_build() {
        let options = ClientOptions {
            ca_pem: Some(fixture("ca.pem")),
            client_cert: Some(ClientCert {
                cert_pem: fixture("client.pem"),
                key_pem: fixture("client.key"),
            }),
            proxy: Some(ProxyOptions {
                url: "http://user:pw@127.0.0.1:3128".into(),
                bypass: "internal.test, 10.0.0.0/8".into(),
            }),
            ..ClientOptions::default()
        };
        assert!(try_build_client_with(&options).is_ok());
    }

    #[test]
    fn bad_files_and_urls_say_what_is_wrong() {
        let missing = ClientOptions {
            ca_pem: Some(fixture("missing.pem")),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&missing).unwrap_err();
        assert!(
            error.starts_with("Can't read the certificate authority file")
                && error.contains("missing.pem"),
            "{error}"
        );

        let key_as_ca = ClientOptions {
            ca_pem: Some(fixture("client.key")),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&key_as_ca).unwrap_err();
        assert!(
            error.contains("holds no certificate") || error.contains("not valid PEM"),
            "{error}"
        );

        let swapped = ClientOptions {
            client_cert: Some(ClientCert {
                cert_pem: fixture("client.key"),
                key_pem: fixture("client.key"),
            }),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&swapped).unwrap_err();
        assert!(error.starts_with("The client certificate"), "{error}");

        let proxy = ClientOptions {
            proxy: Some(ProxyOptions {
                url: "not a url".into(),
                bypass: String::new(),
            }),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&proxy).unwrap_err();
        assert!(error.starts_with("The proxy URL"), "{error}");
    }

    #[test]
    fn default_options_are_all_off() {
        assert_eq!(
            TlsOptions::default(),
            TlsOptions {
                accept_invalid_certs: false,
                http1_only: false,
                pin: TlsPin::Any,
            }
        );
    }
}
