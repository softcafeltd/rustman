//! The Cookies dialog: what the shared jar holds, and the cookie being added
//! or edited.

use crate::services::http::StoredCookie;

const EXPIRY_FORMAT: &str = "%Y-%m-%d %H:%M";

#[derive(Debug, Clone, Default)]
pub struct CookiesDialog {
    /// The jar's cookies as last read, by domain, path and name.
    pub cookies: Vec<StoredCookie>,
    pub draft: Option<CookieDraft>,
    /// Why the last save was refused.
    pub error: Option<String>,
}

/// The editor's fields, as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CookieDraft {
    /// The cookie being edited; `None` for a new one.
    pub original: Option<StoredCookie>,
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    /// `YYYY-MM-DD HH:MM` in UTC, or blank for a session cookie.
    pub expires: String,
    pub subdomains: bool,
    pub secure: bool,
    pub http_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieField {
    Domain,
    Path,
    Name,
    Value,
    Expires,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookieFlag {
    Subdomains,
    Secure,
    HttpOnly,
}

impl CookieDraft {
    pub fn new(domain: String) -> Self {
        Self {
            domain,
            path: "/".to_owned(),
            ..Self::default()
        }
    }

    pub fn editing(cookie: &StoredCookie) -> Self {
        Self {
            original: Some(cookie.clone()),
            domain: cookie.domain.clone(),
            path: cookie.path.clone(),
            name: cookie.name.clone(),
            value: cookie.value.clone(),
            expires: cookie.expires.map(format_expiry).unwrap_or_default(),
            subdomains: !cookie.host_only,
            secure: cookie.secure,
            http_only: cookie.http_only,
        }
    }

    pub fn field_mut(&mut self, field: CookieField) -> &mut String {
        match field {
            CookieField::Domain => &mut self.domain,
            CookieField::Path => &mut self.path,
            CookieField::Name => &mut self.name,
            CookieField::Value => &mut self.value,
            CookieField::Expires => &mut self.expires,
        }
    }

    pub fn flag_mut(&mut self, flag: CookieFlag) -> &mut bool {
        match flag {
            CookieFlag::Subdomains => &mut self.subdomains,
            CookieFlag::Secure => &mut self.secure,
            CookieFlag::HttpOnly => &mut self.http_only,
        }
    }

    /// The cookie the fields describe, or what is wrong with the expiry.
    pub fn cookie(&self) -> Result<StoredCookie, String> {
        Ok(StoredCookie {
            domain: self.domain.trim().to_owned(),
            host_only: !self.subdomains,
            path: self.path.trim().to_owned(),
            name: self.name.trim().to_owned(),
            value: self.value.clone(),
            expires: parse_expiry(&self.expires)?,
            secure: self.secure,
            http_only: self.http_only,
        })
    }
}

/// `seconds` since the Unix epoch as `YYYY-MM-DD HH:MM` UTC.
pub fn format_expiry(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map_or_else(String::new, |at| at.format(EXPIRY_FORMAT).to_string())
}

/// Blank for a session cookie, else `YYYY-MM-DD HH:MM` or `YYYY-MM-DD` in
/// UTC.
pub fn parse_expiry(text: &str) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    chrono::NaiveDateTime::parse_from_str(text, EXPIRY_FORMAT)
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .map(|day| day.and_time(chrono::NaiveTime::MIN))
        })
        .map(|at| Some(at.and_utc().timestamp()))
        .map_err(|_| {
            format!("\"{text}\" is not a date: use YYYY-MM-DD HH:MM in UTC, or leave it blank")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_reads_back_what_it_shows() {
        assert_eq!(parse_expiry(" "), Ok(None));
        let at = parse_expiry("2027-01-31 12:30").unwrap().unwrap();
        assert_eq!(format_expiry(at), "2027-01-31 12:30");
        assert_eq!(
            format_expiry(parse_expiry("2027-01-31").unwrap().unwrap()),
            "2027-01-31 00:00"
        );
        assert!(parse_expiry("next week").is_err());
    }
}
