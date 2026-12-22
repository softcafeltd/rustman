use std::error::Error;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::environment::AppEnvironment;
use super::headers::Headers;
use super::model::Auth;
use super::request::HttpMethod;
use super::resolved::{ResolvedBody, ResolvedRequest};
use crate::template::substitute;
use crate::url::percent_encode;

pub const DEFAULT_HEADER_PREFIX: &str = "Bearer";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OAuth2Grant {
    #[default]
    Manual,
    ClientCredentials,
    Password,
}

impl OAuth2Grant {
    pub const ALL: [Self; 3] = [Self::Manual, Self::ClientCredentials, Self::Password];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::ClientCredentials => "client_credentials",
            Self::Password => "password",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Access token",
            Self::ClientCredentials => "Client credentials",
            Self::Password => "Password credentials",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|grant| grant.as_str() == id)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OAuth2Auth {
    pub grant: OAuth2Grant,
    pub access_token: String,
    pub header_prefix: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub scope: String,
    pub username: String,
    pub password: String,
}

impl Default for OAuth2Auth {
    fn default() -> Self {
        Self {
            grant: OAuth2Grant::Manual,
            access_token: String::new(),
            header_prefix: DEFAULT_HEADER_PREFIX.to_owned(),
            token_url: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            scope: String::new(),
            username: String::new(),
            password: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuth2Field {
    AccessToken,
    HeaderPrefix,
    TokenUrl,
    ClientId,
    ClientSecret,
    Scope,
    Username,
    Password,
}

impl OAuth2Auth {
    pub fn field_mut(&mut self, field: OAuth2Field) -> &mut String {
        match field {
            OAuth2Field::AccessToken => &mut self.access_token,
            OAuth2Field::HeaderPrefix => &mut self.header_prefix,
            OAuth2Field::TokenUrl => &mut self.token_url,
            OAuth2Field::ClientId => &mut self.client_id,
            OAuth2Field::ClientSecret => &mut self.client_secret,
            OAuth2Field::Scope => &mut self.scope,
            OAuth2Field::Username => &mut self.username,
            OAuth2Field::Password => &mut self.password,
        }
    }

    pub fn text_bytes(&self) -> usize {
        [
            &self.access_token,
            &self.header_prefix,
            &self.token_url,
            &self.client_id,
            &self.client_secret,
            &self.scope,
            &self.username,
            &self.password,
        ]
        .iter()
        .map(|field| field.len())
        .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuth2Error {
    MissingTokenUrl,
    MissingField(&'static str),
    NotManual,
    Rejected { status: u16, detail: String },
    Unreadable,
}

impl fmt::Display for OAuth2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTokenUrl => f.write_str("Enter the token URL first"),
            Self::MissingField(field) => write!(f, "Enter the {field} first"),
            Self::NotManual => f.write_str("Pick a grant type to get a token"),
            Self::Rejected { status, detail } if detail.is_empty() => {
                write!(f, "The token endpoint answered {status}")
            }
            Self::Rejected { status, detail } => {
                write!(f, "The token endpoint answered {status}: {detail}")
            }
            Self::Unreadable => f.write_str("The token endpoint's answer has no access_token"),
        }
    }
}

impl Error for OAuth2Error {}

impl OAuth2Auth {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn sent(&self) -> Auth<&str> {
        Auth::OAuth2 {
            prefix: &self.header_prefix,
            token: &self.access_token,
        }
    }

    pub fn token_request(
        &self,
        env: Option<&AppEnvironment>,
    ) -> Result<ResolvedRequest<'static>, OAuth2Error> {
        let sub = |text: &str| substitute(text, env);
        let token_url = sub(self.token_url.trim());
        if token_url.is_empty() {
            return Err(OAuth2Error::MissingTokenUrl);
        }
        let client_id = sub(&self.client_id);
        let client_secret = sub(&self.client_secret);
        let mut form: Vec<(&str, String)> = Vec::new();
        match self.grant {
            OAuth2Grant::Manual => return Err(OAuth2Error::NotManual),
            OAuth2Grant::ClientCredentials => {
                if client_id.is_empty() {
                    return Err(OAuth2Error::MissingField("client ID"));
                }
                form.push(("grant_type", "client_credentials".to_owned()));
            }
            OAuth2Grant::Password => {
                let username = sub(&self.username);
                if username.is_empty() {
                    return Err(OAuth2Error::MissingField("username"));
                }
                form.push(("grant_type", "password".to_owned()));
                form.push(("username", username));
                form.push(("password", sub(&self.password)));
            }
        }
        let scope = sub(self.scope.trim());
        if !scope.is_empty() {
            form.push(("scope", scope));
        }
        let body = form
            .iter()
            .map(|(key, value)| format!("{key}={}", percent_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/x-www-form-urlencoded");
        headers.push("Accept", "application/json");
        let auth = if client_id.is_empty() {
            Auth::None
        } else {
            Auth::Basic {
                user: percent_encode(&client_id),
                pass: percent_encode(&client_secret),
            }
        };
        Ok(ResolvedRequest {
            method: HttpMethod::Post,
            url: token_url,
            query: Vec::new(),
            headers,
            auth,
            body: ResolvedBody::Text(body),
            follow_redirects: true,
            grpc: None,
        })
    }
}

pub fn parse_token_response(status: u16, body: &[u8]) -> Result<String, OAuth2Error> {
    let json: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::Value::Null);
    if !(200..300).contains(&status) {
        let field = |name: &str| json.get(name).and_then(|v| v.as_str()).unwrap_or_default();
        let detail = match (field("error"), field("error_description")) {
            ("", description) => description.to_owned(),
            (error, "") => error.to_owned(),
            (error, description) => format!("{error} ({description})"),
        };
        return Err(OAuth2Error::Rejected { status, detail });
    }
    json.get("access_token")
        .and_then(|token| token.as_str())
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .ok_or(OAuth2Error::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_credentials() -> OAuth2Auth {
        OAuth2Auth {
            grant: OAuth2Grant::ClientCredentials,
            token_url: "https://auth.test/token".into(),
            client_id: "id".into(),
            client_secret: "s e:cret".into(),
            scope: "read write".into(),
            ..OAuth2Auth::default()
        }
    }

    #[test]
    fn a_client_credentials_request_sends_the_secret_as_basic_auth() {
        let request = client_credentials().token_request(None).unwrap();
        assert_eq!(request.method, HttpMethod::Post);
        assert_eq!(request.url, "https://auth.test/token");
        assert_eq!(
            request.body,
            ResolvedBody::Text("grant_type=client_credentials&scope=read%20write".into())
        );
        assert_eq!(
            request.auth,
            Auth::Basic {
                user: "id".into(),
                pass: "s%20e%3Acret".into()
            }
        );
        assert_eq!(
            request.headers.get("content-type"),
            Some("application/x-www-form-urlencoded")
        );
    }

    #[test]
    fn a_password_request_carries_the_user_and_expands_variables() {
        let mut env = AppEnvironment {
            id: "e".into(),
            name: "e".into(),
            variables: Default::default(),
            is_active: true,
            ..Default::default()
        };
        env.variables.insert("host".into(), "auth.test".into());
        env.variables.insert("pw".into(), "p&w".into());
        let auth = OAuth2Auth {
            grant: OAuth2Grant::Password,
            token_url: "https://{{host}}/token".into(),
            username: "ada".into(),
            password: "{{pw}}".into(),
            ..OAuth2Auth::default()
        };
        let request = auth.token_request(Some(&env)).unwrap();
        assert_eq!(request.url, "https://auth.test/token");
        assert_eq!(
            request.body,
            ResolvedBody::Text("grant_type=password&username=ada&password=p%26w".into())
        );
        assert_eq!(request.auth, Auth::None);
    }

    #[test]
    fn missing_input_is_named_before_anything_is_sent() {
        let mut auth = client_credentials();
        auth.token_url.clear();
        assert_eq!(auth.token_request(None), Err(OAuth2Error::MissingTokenUrl));
        let mut auth = client_credentials();
        auth.client_id.clear();
        assert_eq!(
            auth.token_request(None),
            Err(OAuth2Error::MissingField("client ID"))
        );
        let manual = OAuth2Auth {
            token_url: "https://a.test".into(),
            ..OAuth2Auth::default()
        };
        assert_eq!(manual.token_request(None), Err(OAuth2Error::NotManual));
    }

    #[test]
    fn the_access_token_is_read_from_a_successful_answer() {
        assert_eq!(
            parse_token_response(200, br#"{"access_token":"abc","token_type":"Bearer"}"#),
            Ok("abc".to_owned())
        );
        assert_eq!(
            parse_token_response(200, br#"{"token_type":"Bearer"}"#),
            Err(OAuth2Error::Unreadable)
        );
        assert_eq!(
            parse_token_response(200, b"nope"),
            Err(OAuth2Error::Unreadable)
        );
    }

    #[test]
    fn a_rejection_carries_the_servers_reason() {
        let err = parse_token_response(
            400,
            br#"{"error":"invalid_client","error_description":"bad secret"}"#,
        )
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "The token endpoint answered 400: invalid_client (bad secret)"
        );
        assert_eq!(
            parse_token_response(502, b"<html>")
                .unwrap_err()
                .to_string(),
            "The token endpoint answered 502"
        );
    }

    #[test]
    fn a_default_value_is_recognised_and_keeps_the_bearer_prefix() {
        assert!(OAuth2Auth::default().is_default());
        assert_eq!(OAuth2Auth::default().header_prefix, "Bearer");
        assert!(!client_credentials().is_default());
    }
}
