//! A plain or encrypted byte stream to a server, for the protocols reqwest
//! doesn't speak.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::select_ok;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::sleep;
use tokio_rustls::TlsConnector;

use crate::client::ClientOptions;
use crate::tls;

pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) is_encrypted: bool,
}

/// The schemes of a protocol and the ports they stand for.
pub(crate) struct Schemes {
    pub(crate) name: &'static str,
    pub(crate) plain: &'static [&'static str],
    pub(crate) encrypted: &'static [&'static str],
    pub(crate) plain_port: u16,
    pub(crate) encrypted_port: u16,
}

impl Schemes {
    /// Reads `typed`; an address without a scheme is a plain one.
    pub(crate) fn read(&self, typed: &str) -> Result<Address, String> {
        let typed = typed.trim();
        let whole = if typed.contains("://") {
            typed.to_owned()
        } else {
            format!("{}://{typed}", self.plain[0])
        };
        let invalid = |e: &dyn std::fmt::Display| format!("Invalid address {typed}: {e}");
        let (scheme, rest) = whole.split_once("://").unwrap_or_default();
        let is_encrypted = self
            .encrypted
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known));
        if !is_encrypted
            && !self
                .plain
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known))
        {
            return Err(format!(
                "{} can't use {scheme}:// addresses. Use {}:// or {}://.",
                self.name, self.plain[0], self.encrypted[0]
            ));
        }
        // A scheme the parser doesn't know, so that no port is dropped for
        // being the usual one.
        let url = reqwest::Url::parse(&format!("server://{rest}")).map_err(|e| invalid(&e))?;
        let host = url
            .host_str()
            .filter(|host| !host.is_empty())
            .ok_or_else(|| invalid(&"it names no host"))?;
        Ok(Address {
            host: host.trim_matches(['[', ']']).to_owned(),
            port: url.port().unwrap_or(if is_encrypted {
                self.encrypted_port
            } else {
                self.plain_port
            }),
            is_encrypted,
        })
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// How long an address of a host is tried before the next one is tried too.
const HEAD_START: Duration = Duration::from_millis(200);

/// Connects to whichever address of the host answers first. `localhost` is
/// often an IPv6 address nobody listens on, which Windows takes two seconds
/// to find out.
async fn reach(address: &Address) -> io::Result<TcpStream> {
    let found = lookup_host((address.host.as_str(), address.port)).await?;
    let attempts: Vec<_> = found
        .zip(0_u32..)
        .map(|(to, nth)| {
            Box::pin(async move {
                sleep(HEAD_START * nth).await;
                TcpStream::connect(to).await
            })
        })
        .collect();
    if attempts.is_empty() {
        return Err(io::Error::other("the host has no address"));
    }
    select_ok(attempts).await.map(|(stream, _)| stream)
}

/// Connects to `address`, offering `protocols` when it is encrypted.
pub(crate) async fn open(
    address: &Address,
    client: &ClientOptions,
    protocols: &[&[u8]],
) -> Result<Box<dyn Stream>, String> {
    let tcp = reach(address)
        .await
        .map_err(|e| format!("Can't reach {address}: {e}"))?;
    let _ = tcp.set_nodelay(true);
    if !address.is_encrypted {
        return Ok(Box::new(tcp));
    }
    let name = ServerName::try_from(address.host.clone())
        .map_err(|e| format!("Invalid host {}: {e}", address.host))?;
    let mut config = tls::client_config(client)?;
    config.alpn_protocols = protocols.iter().map(|name| name.to_vec()).collect();
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| format!("TLS with {} failed: {e}", address.host))?;
    Ok(Box::new(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEMES: Schemes = Schemes {
        name: "Test",
        plain: &["plain", "http"],
        encrypted: &["secret"],
        plain_port: 80,
        encrypted_port: 443,
    };

    #[test]
    fn addresses_name_a_host_a_port_and_whether_it_is_encrypted() {
        let read = |typed: &str| {
            SCHEMES
                .read(typed)
                .map(|address| (address.to_string(), address.is_encrypted))
        };
        assert_eq!(read("localhost"), Ok(("localhost:80".into(), false)));
        assert_eq!(read("localhost:81"), Ok(("localhost:81".into(), false)));
        assert_eq!(read("Secret://h/x"), Ok(("h:443".into(), true)));
        assert_eq!(read("http://[::1]:99"), Ok(("[::1]:99".into(), false)));
        assert_eq!(read(" secret://h:1 "), Ok(("h:1".into(), true)));
        for bad in ["", "ws://h", "plain://", "plain://h:99999"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
