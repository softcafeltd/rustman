//! The request model: one shape for a request as edited, stored and sent.
//!
//! The settings of every auth scheme and body kind are kept, so switching
//! between them never loses what was typed; [`AuthSettings::effective`] and
//! [`BodySettings::effective`] are the only way to read what is actually
//! sent. On disk a [`Request`] is written as a [`SavedRequest`], byte for
//! byte.

use serde::{Deserialize, Serialize};

use super::collection::SavedRequest;
use super::ids::{CollectionId, GroupId, RequestId};
use super::oauth2::OAuth2Auth;
use super::protocol::Protocol;
use super::protocol_options::ProtocolOptions;
use super::request::{
    ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, HttpMethod, KeyValue,
};
use crate::checks::Checks;
use crate::example::SavedExample;
use crate::retry::Retry;

/// The only JWT algorithm Rustman signs with.
const JWT_ALGO: &str = "HS256";

/// A request in a collection, a tab or a history entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "SavedRequest")]
pub struct Request {
    pub id: RequestId,
    pub collection_id: CollectionId,
    /// The enclosing group, or `None` for a direct child of the collection.
    pub group_id: Option<GroupId>,
    /// Manual order among the siblings that share this request's parent.
    pub sort_order: i64,
    pub name: String,
    pub protocol: Protocol,
    pub protocol_options: ProtocolOptions,
    pub method: HttpMethod,
    pub url: String,
    pub params: Vec<KeyValue>,
    pub path_variables: Vec<KeyValue>,
    /// This request's own timeout in milliseconds; `None` uses the global one.
    pub timeout_ms: Option<u64>,
    /// Whether a redirect response is followed; `None` follows.
    pub follow_redirects: Option<bool>,
    /// How the request is sent again after a failure; `None` sends once.
    pub retry: Option<Retry>,
    pub headers: Vec<KeyValue>,
    pub body: BodySettings,
    pub auth: AuthSettings,
    /// What the scripting `cookie()` built-in reads. Not sent.
    pub script_cookies: Vec<KeyValue>,
    pub scripts: Scripts,
    pub checks: Checks,
    pub examples: Vec<SavedExample>,
}

/// The pre-request and test scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scripts {
    pub pre_request: String,
    pub test: String,
}

/// Which body kind is sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BodyKind {
    #[default]
    None,
    Json,
    Text,
    Xml,
    Html,
    JavaScript,
    UrlEncoded,
    /// Multipart form data.
    Form,
    Binary,
    GraphQl,
}

/// The body as edited: the active kind plus what every kind holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodySettings {
    pub kind: BodyKind,
    /// The JSON or text body, or the GraphQL query.
    pub text: String,
    /// GraphQL variables as typed (JSON text).
    pub graphql_variables: String,
    pub form: Vec<FormField>,
    pub binary: BinaryFile,
}

/// The body that is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body<'a> {
    None,
    Json(&'a str),
    Text(&'a str),
    /// XML, HTML or JavaScript text, with the `Content-Type` it implies.
    Raw {
        text: &'a str,
        content_type: &'static str,
    },
    UrlEncoded(&'a [FormField]),
    /// Multipart form data.
    Form(&'a [FormField]),
    Binary(&'a BinaryFile),
    GraphQl {
        query: &'a str,
        variables: &'a str,
    },
}

impl BodySettings {
    /// The body of the active kind.
    pub fn effective(&self) -> Body<'_> {
        select_body(
            self.kind,
            &self.text,
            &self.graphql_variables,
            &self.form,
            &self.binary,
        )
    }
}

fn select_body<'a>(
    kind: BodyKind,
    text: &'a str,
    variables: &'a str,
    form: &'a [FormField],
    binary: &'a BinaryFile,
) -> Body<'a> {
    let raw = |content_type| Body::Raw { text, content_type };
    match kind {
        BodyKind::None => Body::None,
        BodyKind::Json => Body::Json(text),
        BodyKind::Text => Body::Text(text),
        BodyKind::Xml => raw("application/xml"),
        BodyKind::Html => raw("text/html"),
        BodyKind::JavaScript => raw("application/javascript"),
        BodyKind::UrlEncoded => Body::UrlEncoded(form),
        BodyKind::Form => Body::Form(form),
        BodyKind::Binary => Body::Binary(binary),
        BodyKind::GraphQl => Body::GraphQl {
            query: text,
            variables,
        },
    }
}

/// Which auth scheme is sent. `Inherit` sends what the enclosing folder or
/// collection sends; see [`AuthSettings::resolved_against`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthKind {
    #[default]
    None,
    Basic,
    Bearer,
    ApiKey,
    Cookie,
    Jwt,
    OAuth2,
    Digest,
    AwsSigV4,
    Inherit,
}

/// The auth as edited: the active scheme plus what every scheme holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthSettings {
    pub active: AuthKind,
    pub basic: BasicAuth,
    pub bearer: BearerAuth,
    pub api_key: ApiKeyAuth,
    pub cookie: CookieAuth,
    pub jwt: JwtAuth,
    pub oauth2: OAuth2Auth,
    #[serde(skip_serializing_if = "DigestAuth::is_default")]
    pub digest: DigestAuth,
    #[serde(skip_serializing_if = "AwsSigV4Auth::is_default")]
    pub aws_sigv4: AwsSigV4Auth,
}

/// HTTP Basic credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicAuth {
    pub user: String,
    pub pass: String,
}

/// A bearer token, sent as `Authorization: Bearer …`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BearerAuth {
    pub token: String,
}

/// An API key sent as a header or a query parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiKeyAuth {
    pub name: String,
    pub value: String,
    pub location: ApiKeyLocation,
}

impl Default for ApiKeyAuth {
    fn default() -> Self {
        Self {
            name: String::new(),
            value: String::new(),
            location: ApiKeyLocation::Header,
        }
    }
}

/// A `Cookie` header value, sent as is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieAuth {
    pub cookies: String,
}

/// Credentials for HTTP Digest, which the server challenges for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestAuth {
    pub user: String,
    pub pass: String,
}

impl DigestAuth {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What AWS Signature Version 4 signs with. `session_token` is for
/// temporary credentials and may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwsSigV4Auth {
    pub access_key: String,
    pub secret_key: String,
    pub session_token: String,
    pub region: String,
    pub service: String,
}

impl AwsSigV4Auth {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn text_bytes(&self) -> usize {
        [
            &self.access_key,
            &self.secret_key,
            &self.session_token,
            &self.region,
            &self.service,
        ]
        .iter()
        .map(|field| field.len())
        .sum()
    }
}

/// An HS256 token signed with `secret` for `subject` when sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JwtAuth {
    pub secret: String,
    pub subject: String,
}

/// The auth that is sent, over borrowed (`&str`) or resolved (`String`) text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth<S> {
    None,
    Basic {
        user: S,
        pass: S,
    },
    Bearer {
        token: S,
    },
    ApiKey {
        name: S,
        value: S,
        location: ApiKeyLocation,
    },
    Cookie {
        cookies: S,
    },
    Jwt {
        secret: S,
        subject: S,
    },
    OAuth2 {
        prefix: S,
        token: S,
    },
    /// Answers the server's `WWW-Authenticate: Digest` challenge.
    Digest {
        user: S,
        pass: S,
    },
    /// Signs the request with AWS Signature Version 4 when it is sent.
    AwsSigV4 {
        access_key: S,
        secret_key: S,
        session_token: S,
        region: S,
        service: S,
    },
}

impl<S> Auth<S> {
    /// The same auth with `f` applied to every text field, e.g. to expand
    /// `{{variables}}`.
    pub fn map<T>(self, mut f: impl FnMut(S) -> T) -> Auth<T> {
        match self {
            Self::None => Auth::None,
            Self::Basic { user, pass } => Auth::Basic {
                user: f(user),
                pass: f(pass),
            },
            Self::Bearer { token } => Auth::Bearer { token: f(token) },
            Self::ApiKey {
                name,
                value,
                location,
            } => Auth::ApiKey {
                name: f(name),
                value: f(value),
                location,
            },
            Self::Cookie { cookies } => Auth::Cookie {
                cookies: f(cookies),
            },
            Self::Jwt { secret, subject } => Auth::Jwt {
                secret: f(secret),
                subject: f(subject),
            },
            Self::OAuth2 { prefix, token } => Auth::OAuth2 {
                prefix: f(prefix),
                token: f(token),
            },
            Self::Digest { user, pass } => Auth::Digest {
                user: f(user),
                pass: f(pass),
            },
            Self::AwsSigV4 {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => Auth::AwsSigV4 {
                access_key: f(access_key),
                secret_key: f(secret_key),
                session_token: f(session_token),
                region: f(region),
                service: f(service),
            },
        }
    }
}

/// One text field of [`AuthSettings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthField {
    BearerToken,
    BasicUser,
    BasicPass,
    ApiKeyName,
    ApiKeyValue,
    JwtSubject,
    JwtSecret,
    OAuth2(super::oauth2::OAuth2Field),
    DigestUser,
    DigestPass,
    AwsAccessKey,
    AwsSecretKey,
    AwsSessionToken,
    AwsRegion,
    AwsService,
}

impl AuthSettings {
    pub fn text_mut(&mut self, field: AuthField) -> &mut String {
        match field {
            AuthField::BearerToken => &mut self.bearer.token,
            AuthField::BasicUser => &mut self.basic.user,
            AuthField::BasicPass => &mut self.basic.pass,
            AuthField::ApiKeyName => &mut self.api_key.name,
            AuthField::ApiKeyValue => &mut self.api_key.value,
            AuthField::JwtSubject => &mut self.jwt.subject,
            AuthField::JwtSecret => &mut self.jwt.secret,
            AuthField::OAuth2(field) => self.oauth2.field_mut(field),
            AuthField::DigestUser => &mut self.digest.user,
            AuthField::DigestPass => &mut self.digest.pass,
            AuthField::AwsAccessKey => &mut self.aws_sigv4.access_key,
            AuthField::AwsSecretKey => &mut self.aws_sigv4.secret_key,
            AuthField::AwsSessionToken => &mut self.aws_sigv4.session_token,
            AuthField::AwsRegion => &mut self.aws_sigv4.region,
            AuthField::AwsService => &mut self.aws_sigv4.service,
        }
    }

    /// The settings of a folder that uses its parent's auth.
    pub fn inheriting() -> Self {
        Self {
            active: AuthKind::Inherit,
            ..Self::default()
        }
    }

    pub fn is_inheriting(&self) -> bool {
        *self == Self::inheriting()
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// These settings, or `parent`'s when they inherit.
    pub fn resolved_against(&self, parent: &Self) -> Self {
        if self.active == AuthKind::Inherit {
            parent.clone()
        } else {
            self.clone()
        }
    }

    /// The auth of the active scheme. Settings that still inherit send
    /// nothing: resolve them against their parent first.
    pub fn effective(&self) -> Auth<&str> {
        select_auth(
            self.active,
            AuthFields {
                user: &self.basic.user,
                pass: &self.basic.pass,
                token: &self.bearer.token,
                key_name: &self.api_key.name,
                key_value: &self.api_key.value,
                key_location: self.api_key.location,
                cookies: &self.cookie.cookies,
                jwt_secret: &self.jwt.secret,
                jwt_subject: &self.jwt.subject,
                oauth2_prefix: &self.oauth2.header_prefix,
                oauth2_token: &self.oauth2.access_token,
                digest: &self.digest,
                aws: &self.aws_sigv4,
            },
        )
    }
}

/// Every scheme's settings, borrowed, for picking the active one.
#[derive(Clone, Copy)]
struct AuthFields<'a> {
    user: &'a str,
    pass: &'a str,
    token: &'a str,
    key_name: &'a str,
    key_value: &'a str,
    key_location: ApiKeyLocation,
    cookies: &'a str,
    jwt_secret: &'a str,
    jwt_subject: &'a str,
    oauth2_prefix: &'a str,
    oauth2_token: &'a str,
    digest: &'a DigestAuth,
    aws: &'a AwsSigV4Auth,
}

fn select_auth(kind: AuthKind, f: AuthFields<'_>) -> Auth<&str> {
    match kind {
        AuthKind::None | AuthKind::Inherit => Auth::None,
        AuthKind::OAuth2 => Auth::OAuth2 {
            prefix: f.oauth2_prefix,
            token: f.oauth2_token,
        },
        AuthKind::Basic => Auth::Basic {
            user: f.user,
            pass: f.pass,
        },
        AuthKind::Bearer => Auth::Bearer { token: f.token },
        AuthKind::ApiKey => Auth::ApiKey {
            name: f.key_name,
            value: f.key_value,
            location: f.key_location,
        },
        AuthKind::Digest => Auth::Digest {
            user: &f.digest.user,
            pass: &f.digest.pass,
        },
        AuthKind::AwsSigV4 => Auth::AwsSigV4 {
            access_key: &f.aws.access_key,
            secret_key: &f.aws.secret_key,
            session_token: &f.aws.session_token,
            region: &f.aws.region,
            service: &f.aws.service,
        },
        AuthKind::Cookie => Auth::Cookie { cookies: f.cookies },
        AuthKind::Jwt => Auth::Jwt {
            secret: f.jwt_secret,
            subject: f.jwt_subject,
        },
    }
}

impl SavedRequest {
    /// The auth of the active scheme; see [`AuthSettings::effective`].
    pub fn effective_auth(&self) -> Auth<&str> {
        select_auth(
            AuthKind::from(self.auth_type.clone()),
            AuthFields {
                user: &self.basic_user,
                pass: &self.basic_pass,
                token: &self.bearer_token,
                key_name: &self.api_key_name,
                key_value: &self.api_key_value,
                key_location: self.api_key_location,
                cookies: &self.cookie_string,
                jwt_secret: &self.jwt_secret,
                jwt_subject: &self.jwt_subject,
                oauth2_prefix: &self.oauth2.header_prefix,
                oauth2_token: &self.oauth2.access_token,
                digest: &self.digest,
                aws: &self.aws_sigv4,
            },
        )
    }

    /// The auth fields as one [`AuthSettings`].
    pub fn auth_settings(&self) -> AuthSettings {
        AuthSettings {
            active: self.auth_type.clone().into(),
            basic: BasicAuth {
                user: self.basic_user.clone(),
                pass: self.basic_pass.clone(),
            },
            bearer: BearerAuth {
                token: self.bearer_token.clone(),
            },
            api_key: ApiKeyAuth {
                name: self.api_key_name.clone(),
                value: self.api_key_value.clone(),
                location: self.api_key_location,
            },
            cookie: CookieAuth {
                cookies: self.cookie_string.clone(),
            },
            jwt: JwtAuth {
                secret: self.jwt_secret.clone(),
                subject: self.jwt_subject.clone(),
            },
            oauth2: self.oauth2.clone(),
            digest: self.digest.clone(),
            aws_sigv4: self.aws_sigv4.clone(),
        }
    }

    /// Replaces the auth fields with `auth`.
    pub fn apply_auth(&mut self, auth: AuthSettings) {
        self.auth_type = auth.active.into();
        self.basic_user = auth.basic.user;
        self.basic_pass = auth.basic.pass;
        self.bearer_token = auth.bearer.token;
        self.api_key_name = auth.api_key.name;
        self.api_key_value = auth.api_key.value;
        self.api_key_location = auth.api_key.location;
        self.cookie_string = auth.cookie.cookies;
        self.jwt_secret = auth.jwt.secret;
        self.jwt_subject = auth.jwt.subject;
        self.oauth2 = auth.oauth2;
        self.digest = auth.digest;
        self.aws_sigv4 = auth.aws_sigv4;
    }

    /// The body of the active kind; see [`BodySettings::effective`].
    pub fn effective_body(&self) -> Body<'_> {
        select_body(
            BodyKind::from(
                self.body_type
                    .clone()
                    .resolve_legacy(&self.form_data_fields),
            ),
            &self.body,
            &self.graphql_variables,
            &self.form_data_fields,
            &self.binary_file,
        )
    }
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            active: AuthKind::None,
            basic: BasicAuth::default(),
            bearer: BearerAuth::default(),
            api_key: ApiKeyAuth::default(),
            cookie: CookieAuth::default(),
            jwt: JwtAuth::default(),
            oauth2: OAuth2Auth::default(),
            digest: DigestAuth::default(),
            aws_sigv4: AwsSigV4Auth::default(),
        }
    }
}

impl From<BodyType> for BodyKind {
    fn from(kind: BodyType) -> Self {
        match kind {
            BodyType::None => Self::None,
            BodyType::Json => Self::Json,
            BodyType::Text => Self::Text,
            BodyType::Xml => Self::Xml,
            BodyType::Html => Self::Html,
            BodyType::JavaScript => Self::JavaScript,
            BodyType::UrlEncoded => Self::UrlEncoded,
            BodyType::Multipart | BodyType::FormData => Self::Form,
            BodyType::Binary => Self::Binary,
            BodyType::GraphQL => Self::GraphQl,
        }
    }
}

impl From<BodyKind> for BodyType {
    fn from(kind: BodyKind) -> Self {
        match kind {
            BodyKind::None => Self::None,
            BodyKind::Json => Self::Json,
            BodyKind::Text => Self::Text,
            BodyKind::Xml => Self::Xml,
            BodyKind::Html => Self::Html,
            BodyKind::JavaScript => Self::JavaScript,
            BodyKind::UrlEncoded => Self::UrlEncoded,
            BodyKind::Form => Self::Multipart,
            BodyKind::Binary => Self::Binary,
            BodyKind::GraphQl => Self::GraphQL,
        }
    }
}

impl From<AuthType> for AuthKind {
    fn from(kind: AuthType) -> Self {
        match kind {
            AuthType::None => Self::None,
            AuthType::Basic => Self::Basic,
            AuthType::Bearer => Self::Bearer,
            AuthType::ApiKey => Self::ApiKey,
            AuthType::Cookie => Self::Cookie,
            AuthType::JwtUser => Self::Jwt,
            AuthType::OAuth2 => Self::OAuth2,
            AuthType::Digest => Self::Digest,
            AuthType::AwsSigV4 => Self::AwsSigV4,
            AuthType::Inherit => Self::Inherit,
        }
    }
}

impl From<AuthKind> for AuthType {
    fn from(kind: AuthKind) -> Self {
        match kind {
            AuthKind::None => Self::None,
            AuthKind::Basic => Self::Basic,
            AuthKind::Bearer => Self::Bearer,
            AuthKind::ApiKey => Self::ApiKey,
            AuthKind::Cookie => Self::Cookie,
            AuthKind::Jwt => Self::JwtUser,
            AuthKind::OAuth2 => Self::OAuth2,
            AuthKind::Digest => Self::Digest,
            AuthKind::AwsSigV4 => Self::AwsSigV4,
            AuthKind::Inherit => Self::Inherit,
        }
    }
}

impl From<SavedRequest> for Request {
    fn from(r: SavedRequest) -> Self {
        Self {
            id: r.id.into(),
            collection_id: r.collection_id.into(),
            group_id: r.group_id.map(Into::into),
            sort_order: r.sort_order,
            name: r.name,
            method: r.method,
            url: r.url,
            params: r.params,
            path_variables: r.path_variables,
            timeout_ms: r.timeout_ms,
            follow_redirects: r.follow_redirects,
            protocol: r.protocol,
            protocol_options: r.protocol_options,
            retry: r.retry,
            headers: r.headers,
            body: BodySettings {
                kind: r.body_type.resolve_legacy(&r.form_data_fields).into(),
                text: r.body,
                graphql_variables: r.graphql_variables,
                form: r.form_data_fields,
                binary: r.binary_file,
            },
            auth: AuthSettings {
                active: r.auth_type.into(),
                basic: BasicAuth {
                    user: r.basic_user,
                    pass: r.basic_pass,
                },
                bearer: BearerAuth {
                    token: r.bearer_token,
                },
                api_key: ApiKeyAuth {
                    name: r.api_key_name,
                    value: r.api_key_value,
                    location: r.api_key_location,
                },
                cookie: CookieAuth {
                    cookies: r.cookie_string,
                },
                jwt: JwtAuth {
                    secret: r.jwt_secret,
                    subject: r.jwt_subject,
                },
                oauth2: r.oauth2,
                digest: r.digest,
                aws_sigv4: r.aws_sigv4,
            },
            script_cookies: r.cookies,
            scripts: Scripts {
                pre_request: r.pre_request_script,
                test: r.test_script,
            },
            checks: r.checks,
            examples: r.examples,
        }
    }
}

impl From<Request> for SavedRequest {
    fn from(r: Request) -> Self {
        let AuthSettings {
            active,
            basic,
            bearer,
            api_key,
            cookie,
            jwt,
            oauth2,
            digest,
            aws_sigv4,
        } = r.auth;
        Self {
            id: r.id.into(),
            collection_id: r.collection_id.into(),
            group_id: r.group_id.map(Into::into),
            sort_order: r.sort_order,
            name: r.name,
            method: r.method,
            url: r.url,
            headers: r.headers,
            params: r.params,
            path_variables: r.path_variables,
            timeout_ms: r.timeout_ms,
            follow_redirects: r.follow_redirects,
            protocol: r.protocol,
            protocol_options: r.protocol_options,
            retry: r.retry,
            body: r.body.text,
            body_type: r.body.kind.into(),
            graphql_variables: r.body.graphql_variables,
            auth_type: active.into(),
            bearer_token: bearer.token,
            basic_user: basic.user,
            basic_pass: basic.pass,
            api_key_name: api_key.name,
            api_key_value: api_key.value,
            api_key_location: api_key.location,
            form_data_fields: r.body.form,
            binary_file: r.body.binary,
            cookie_string: cookie.cookies,
            cookies: r.script_cookies,
            jwt_secret: jwt.secret,
            jwt_subject: jwt.subject,
            jwt_algo: JWT_ALGO.to_owned(),
            oauth2,
            digest,
            aws_sigv4,
            pre_request_script: r.scripts.pre_request,
            test_script: r.scripts.test,
            checks: r.checks,
            examples: r.examples,
        }
    }
}

/// [`SavedRequest`]'s serialized shape over borrowed data, so writing a
/// request copies nothing. Field names and order must match it exactly; the
/// golden tests hold them to it.
#[derive(Serialize)]
struct SavedRequestRef<'a> {
    id: &'a RequestId,
    collection_id: &'a CollectionId,
    group_id: &'a Option<GroupId>,
    sort_order: i64,
    name: &'a str,
    #[serde(skip_serializing_if = "Protocol::is_http")]
    protocol: Protocol,
    #[serde(skip_serializing_if = "ProtocolOptions::is_default")]
    protocol_options: &'a ProtocolOptions,
    method: &'a HttpMethod,
    url: &'a str,
    headers: &'a [KeyValue],
    params: &'a [KeyValue],
    #[serde(skip_serializing_if = "<[KeyValue]>::is_empty")]
    path_variables: &'a [KeyValue],
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    follow_redirects: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<Retry>,
    body: &'a str,
    body_type: BodyType,
    graphql_variables: &'a str,
    auth_type: AuthType,
    bearer_token: &'a str,
    basic_user: &'a str,
    basic_pass: &'a str,
    api_key_name: &'a str,
    api_key_value: &'a str,
    api_key_location: &'a ApiKeyLocation,
    form_data_fields: &'a [FormField],
    #[serde(skip_serializing_if = "BinaryFile::is_empty")]
    binary_file: &'a BinaryFile,
    cookie_string: &'a str,
    cookies: &'a [KeyValue],
    jwt_secret: &'a str,
    jwt_subject: &'a str,
    jwt_algo: &'a str,
    #[serde(skip_serializing_if = "OAuth2Auth::is_default")]
    oauth2: &'a OAuth2Auth,
    #[serde(skip_serializing_if = "DigestAuth::is_default")]
    digest: &'a DigestAuth,
    #[serde(skip_serializing_if = "AwsSigV4Auth::is_default")]
    aws_sigv4: &'a AwsSigV4Auth,
    pre_request_script: &'a str,
    test_script: &'a str,
    #[serde(skip_serializing_if = "Checks::is_empty")]
    checks: &'a Checks,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    examples: &'a Vec<SavedExample>,
}

impl Serialize for Request {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (auth, body) = (&self.auth, &self.body);
        SavedRequestRef {
            id: &self.id,
            collection_id: &self.collection_id,
            group_id: &self.group_id,
            sort_order: self.sort_order,
            name: &self.name,
            protocol: self.protocol,
            protocol_options: &self.protocol_options,
            method: &self.method,
            url: &self.url,
            headers: &self.headers,
            params: &self.params,
            path_variables: &self.path_variables,
            timeout_ms: self.timeout_ms,
            follow_redirects: self.follow_redirects,
            retry: self.retry,
            body: &body.text,
            body_type: body.kind.into(),
            graphql_variables: &body.graphql_variables,
            auth_type: auth.active.into(),
            bearer_token: &auth.bearer.token,
            basic_user: &auth.basic.user,
            basic_pass: &auth.basic.pass,
            api_key_name: &auth.api_key.name,
            api_key_value: &auth.api_key.value,
            api_key_location: &auth.api_key.location,
            form_data_fields: &body.form,
            binary_file: &body.binary,
            cookie_string: &auth.cookie.cookies,
            cookies: &self.script_cookies,
            jwt_secret: &auth.jwt.secret,
            jwt_subject: &auth.jwt.subject,
            jwt_algo: JWT_ALGO,
            oauth2: &auth.oauth2,
            digest: &auth.digest,
            aws_sigv4: &auth.aws_sigv4,
            pre_request_script: &self.scripts.pre_request,
            test_script: &self.scripts.test,
            checks: &self.checks,
            examples: &self.examples,
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_scheme_filled() -> AuthSettings {
        AuthSettings {
            active: AuthKind::None,
            basic: BasicAuth {
                user: "u".into(),
                pass: "p".into(),
            },
            bearer: BearerAuth { token: "t".into() },
            api_key: ApiKeyAuth {
                name: "k".into(),
                value: "v".into(),
                location: ApiKeyLocation::Query,
            },
            cookie: CookieAuth {
                cookies: "c=1".into(),
            },
            jwt: JwtAuth {
                secret: "s".into(),
                subject: "sub".into(),
            },
            oauth2: OAuth2Auth {
                header_prefix: "Token".into(),
                access_token: "o".into(),
                ..OAuth2Auth::default()
            },
            digest: DigestAuth {
                user: "du".into(),
                pass: "dp".into(),
            },
            aws_sigv4: AwsSigV4Auth {
                access_key: "ak".into(),
                secret_key: "sk".into(),
                session_token: "st".into(),
                region: "eu-west-1".into(),
                service: "s3".into(),
            },
        }
    }

    #[test]
    fn effective_auth_is_exactly_the_active_scheme() {
        let mut auth = every_scheme_filled();
        let cases = [
            (AuthKind::None, Auth::None),
            (
                AuthKind::Basic,
                Auth::Basic {
                    user: "u",
                    pass: "p",
                },
            ),
            (AuthKind::Bearer, Auth::Bearer { token: "t" }),
            (
                AuthKind::ApiKey,
                Auth::ApiKey {
                    name: "k",
                    value: "v",
                    location: ApiKeyLocation::Query,
                },
            ),
            (AuthKind::Cookie, Auth::Cookie { cookies: "c=1" }),
            (
                AuthKind::Jwt,
                Auth::Jwt {
                    secret: "s",
                    subject: "sub",
                },
            ),
            (
                AuthKind::OAuth2,
                Auth::OAuth2 {
                    prefix: "Token",
                    token: "o",
                },
            ),
            (
                AuthKind::Digest,
                Auth::Digest {
                    user: "du",
                    pass: "dp",
                },
            ),
            (
                AuthKind::AwsSigV4,
                Auth::AwsSigV4 {
                    access_key: "ak",
                    secret_key: "sk",
                    session_token: "st",
                    region: "eu-west-1",
                    service: "s3",
                },
            ),
            (AuthKind::Inherit, Auth::None),
        ];
        for (kind, expected) in cases {
            auth.active = kind;
            assert_eq!(auth.effective(), expected, "{kind:?}");
        }
    }

    #[test]
    fn effective_body_is_exactly_the_active_kind() {
        let mut body = BodySettings {
            kind: BodyKind::None,
            text: "{\"a\":1}".into(),
            graphql_variables: "{}".into(),
            form: Vec::new(),
            binary: BinaryFile::default(),
        };
        assert_eq!(body.effective(), Body::None, "text is present but not sent");
        body.kind = BodyKind::Json;
        assert_eq!(body.effective(), Body::Json("{\"a\":1}"));
        body.kind = BodyKind::GraphQl;
        assert_eq!(
            body.effective(),
            Body::GraphQl {
                query: "{\"a\":1}",
                variables: "{}"
            }
        );
        body.kind = BodyKind::Form;
        assert_eq!(body.effective(), Body::Form(&[]));
        body.kind = BodyKind::UrlEncoded;
        assert_eq!(body.effective(), Body::UrlEncoded(&[]));
        body.kind = BodyKind::Xml;
        assert_eq!(
            body.effective(),
            Body::Raw {
                text: "{\"a\":1}",
                content_type: "application/xml"
            }
        );
        body.kind = BodyKind::Binary;
        assert_eq!(body.effective(), Body::Binary(&BinaryFile::default()));
    }

    #[test]
    fn a_legacy_form_keeps_the_encoding_it_was_sent_with() {
        use super::super::request::FormFieldType;
        let field = |field_type, enabled| FormField {
            id: "f".into(),
            key: "k".into(),
            value: "v".into(),
            field_type,
            enabled,
            file_name: None,
            file_data: None,
            mime_type: None,
            description: String::new(),
        };
        let mut saved = SavedRequest::new_in("c".into(), "r".into());
        saved.body_type = BodyType::FormData;
        saved.form_data_fields = vec![
            field(FormFieldType::Text, true),
            field(FormFieldType::File, false),
        ];
        assert_eq!(Request::from(saved.clone()).body.kind, BodyKind::UrlEncoded);
        assert!(matches!(saved.effective_body(), Body::UrlEncoded(_)));
        saved
            .form_data_fields
            .push(field(FormFieldType::File, true));
        assert_eq!(Request::from(saved.clone()).body.kind, BodyKind::Form);
        let written = serde_json::to_string(&Request::from(saved)).unwrap();
        assert!(written.contains("\"body_type\":\"Multipart\""), "{written}");
    }

    #[test]
    fn kinds_map_to_the_legacy_enums_and_back() {
        for kind in [
            AuthKind::None,
            AuthKind::Basic,
            AuthKind::Bearer,
            AuthKind::ApiKey,
            AuthKind::Cookie,
            AuthKind::Jwt,
            AuthKind::OAuth2,
            AuthKind::Inherit,
        ] {
            assert_eq!(AuthKind::from(AuthType::from(kind)), kind);
        }
        for kind in [
            BodyKind::None,
            BodyKind::Json,
            BodyKind::Text,
            BodyKind::Xml,
            BodyKind::Html,
            BodyKind::JavaScript,
            BodyKind::UrlEncoded,
            BodyKind::Form,
            BodyKind::Binary,
            BodyKind::GraphQl,
        ] {
            assert_eq!(BodyKind::from(BodyType::from(kind)), kind);
        }
    }
}
