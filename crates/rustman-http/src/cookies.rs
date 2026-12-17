//! The cookie jar a client stores `Set-Cookie` responses in and sends
//! cookies from, readable and editable from outside the client. Cookies live
//! in memory only.

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use cookie_store::{CookieDomain, CookieExpiration, CookieStore, RawCookie};
use reqwest::Url;
use reqwest::header::HeaderValue;

/// A shared, in-memory cookie store. Clones share the same cookies, so a
/// client built with one sees edits made through another.
#[derive(Clone, Default)]
pub struct CookieJar(Arc<RwLock<CookieStore>>);

/// One stored cookie as a user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredCookie {
    pub domain: String,
    /// Sent to `domain` only, not to its subdomains: the server set no
    /// `Domain` attribute.
    pub host_only: bool,
    pub path: String,
    pub name: String,
    pub value: String,
    /// Seconds since the Unix epoch; `None` for a session cookie.
    pub expires: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
}

impl fmt::Debug for CookieJar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CookieJar")
    }
}

/// Two jars are equal when they are the same store.
impl PartialEq for CookieJar {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for CookieJar {}

impl CookieJar {
    fn read(&self) -> RwLockReadGuard<'_, CookieStore> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, CookieStore> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every unexpired cookie, by domain, path and name.
    pub fn list(&self) -> Vec<StoredCookie> {
        let mut cookies: Vec<StoredCookie> = self
            .read()
            .iter_unexpired()
            .map(|cookie| StoredCookie {
                domain: String::from(&cookie.domain),
                host_only: matches!(cookie.domain, CookieDomain::HostOnly(_)),
                path: String::from(&cookie.path),
                name: cookie.name().to_owned(),
                value: cookie.value().to_owned(),
                expires: match cookie.expires {
                    CookieExpiration::AtUtc(at) => Some(at.unix_timestamp()),
                    CookieExpiration::SessionEnd => None,
                },
                secure: cookie.secure().unwrap_or(false),
                http_only: cookie.http_only().unwrap_or(false),
            })
            .collect();
        cookies.sort_by(|a, b| (&a.domain, &a.path, &a.name).cmp(&(&b.domain, &b.path, &b.name)));
        cookies
    }

    /// Adds `cookie`, or replaces the one with its domain, path and name,
    /// as if `cookie.domain` had set it over HTTPS at `now` (seconds since the
    /// Unix epoch). Says why when it can't be stored.
    pub fn put(&self, cookie: &StoredCookie, now: i64) -> Result<(), String> {
        let name = cookie.name.trim();
        let domain = cookie.domain.trim().trim_start_matches('.');
        let path = cookie.path.trim();
        if name.is_empty()
            || name.contains([';', '=', ','])
            || name.chars().any(char::is_whitespace)
        {
            return Err("A cookie name can't be empty or hold spaces, ';', ',' or '='".to_owned());
        }
        if cookie.value.contains([';', '\r', '\n']) {
            return Err("A cookie value can't hold ';' or a line break".to_owned());
        }
        if !path.starts_with('/') {
            return Err("A cookie path starts with '/'".to_owned());
        }
        let url = Url::parse(&format!("https://{domain}{path}"))
            .ok()
            .filter(|url| {
                url.host_str()
                    .is_some_and(|host| host.eq_ignore_ascii_case(domain))
            })
            .ok_or_else(|| format!("\"{domain}\" is not a domain a cookie can belong to"))?;
        let mut header = format!("{name}={}; Path={path}", cookie.value);
        if !cookie.host_only {
            header.push_str(&format!("; Domain={domain}"));
        }
        if let Some(expires) = cookie.expires {
            if expires <= now {
                return Err(
                    "The expiry is in the past, so the cookie would be dropped at once".to_owned(),
                );
            }
            header.push_str(&format!("; Max-Age={}", expires - now));
        }
        if cookie.secure {
            header.push_str("; Secure");
        }
        if cookie.http_only {
            header.push_str("; HttpOnly");
        }
        self.write()
            .parse(&header, &url)
            .map(drop)
            .map_err(|e| format!("The cookie can't be stored: {e}"))
    }

    pub fn remove(&self, domain: &str, path: &str, name: &str) {
        self.write().remove(domain, path, name);
    }

    /// Drops every cookie stored for `domain`.
    pub fn remove_domain(&self, domain: &str) {
        let mut store = self.write();
        let doomed: Vec<(String, String)> = store
            .iter_any()
            .filter(|cookie| String::from(&cookie.domain) == domain)
            .map(|cookie| (String::from(&cookie.path), cookie.name().to_owned()))
            .collect();
        for (path, name) in doomed {
            store.remove(domain, &path, &name);
        }
    }

    pub fn clear(&self) {
        self.write().clear();
    }
}

impl reqwest::cookie::CookieStore for CookieJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let cookies = cookie_headers
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| RawCookie::parse(value.to_owned()).ok());
        self.write().store_response_cookies(cookies, url);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let header = self
            .read()
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if header.is_empty() {
            return None;
        }
        HeaderValue::from_str(&header).ok()
    }
}

#[cfg(test)]
mod tests {
    use reqwest::cookie::CookieStore as _;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn cookie(domain: &str, name: &str, value: &str) -> StoredCookie {
        StoredCookie {
            domain: domain.into(),
            host_only: true,
            path: "/".into(),
            name: name.into(),
            value: value.into(),
            ..StoredCookie::default()
        }
    }

    /// The Cookie header for `url`, its pairs sorted: the store's order is a
    /// hash map's.
    fn sent(jar: &CookieJar, url: &str) -> Option<String> {
        jar.cookies(&Url::parse(url).unwrap()).map(|v| {
            let mut pairs: Vec<&str> = v.to_str().unwrap().split("; ").collect();
            pairs.sort_unstable();
            pairs.join("; ")
        })
    }

    #[test]
    fn a_set_cookie_header_is_listed_and_sent_back() {
        let jar = CookieJar::default();
        let header = HeaderValue::from_static("session=abc; Path=/; HttpOnly");
        jar.set_cookies(
            &mut std::iter::once(&header),
            &Url::parse("http://api.test/login").unwrap(),
        );
        let listed = jar.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (
                listed[0].domain.as_str(),
                listed[0].name.as_str(),
                listed[0].http_only,
                listed[0].host_only
            ),
            ("api.test", "session", true, true)
        );
        assert_eq!(
            sent(&jar, "http://api.test/users").as_deref(),
            Some("session=abc")
        );
    }

    #[test]
    fn edits_and_removals_change_what_is_sent() {
        let jar = CookieJar::default();
        jar.put(&cookie("api.test", "a", "1"), NOW).unwrap();
        jar.put(&cookie("api.test", "a", "2"), NOW).unwrap();
        jar.put(
            &StoredCookie {
                host_only: false,
                ..cookie("api.test", "b", "3")
            },
            NOW,
        )
        .unwrap();
        jar.put(&cookie("other.test", "c", "4"), NOW).unwrap();
        assert_eq!(
            jar.list().len(),
            3,
            "the same domain, path and name replaces"
        );
        assert_eq!(sent(&jar, "https://api.test/").as_deref(), Some("a=2; b=3"));
        assert_eq!(
            sent(&jar, "https://www.api.test/").as_deref(),
            Some("b=3"),
            "only a Domain cookie reaches subdomains"
        );

        jar.remove("api.test", "/", "a");
        assert_eq!(sent(&jar, "https://api.test/").as_deref(), Some("b=3"));
        jar.remove_domain("api.test");
        assert_eq!(sent(&jar, "https://api.test/"), None);
        assert_eq!(jar.list().len(), 1);
        jar.clear();
        assert!(jar.list().is_empty());
    }

    #[test]
    fn expiry_and_flags_round_trip_and_bad_input_is_refused() {
        let jar = CookieJar::default();
        let mut secure = cookie("api.test", "token", "t");
        secure.expires = Some(NOW + 3_600);
        secure.secure = true;
        jar.put(&secure, NOW).unwrap();
        let listed = &jar.list()[0];
        assert!(listed.secure);
        assert!(listed.expires.is_some());
        assert_eq!(
            sent(&jar, "http://api.test/"),
            None,
            "a Secure cookie never goes over plain HTTP"
        );

        for bad in [
            cookie("api.test", "", "v"),
            cookie("api.test", "a b", "v"),
            cookie("api.test", "a", "x;y"),
            StoredCookie {
                path: "nope".into(),
                ..cookie("api.test", "a", "v")
            },
            cookie("not a host", "a", "v"),
            StoredCookie {
                expires: Some(NOW - 1),
                ..cookie("api.test", "a", "v")
            },
        ] {
            assert!(jar.put(&bad, NOW).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn clones_share_one_store() {
        let jar = CookieJar::default();
        let other = jar.clone();
        other.put(&cookie("api.test", "a", "1"), NOW).unwrap();
        assert_eq!(jar.list().len(), 1);
        assert_eq!(jar, other);
        assert_ne!(jar, CookieJar::default());
    }
}
