mod csharp;
mod go;
mod java;
mod javascript;
mod php;
mod python;
mod rust;

use base64::{Engine as _, engine::general_purpose};
use rustman_core::domain::model::Auth;
use rustman_core::domain::request::{ApiKeyLocation, graphql_body};
use rustman_core::domain::resolved::{FieldValue, ResolvedBody, ResolvedRequest};
use rustman_core::jwt::make_jwt;
use rustman_core::url::percent_encode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Curl,
    JavaScriptFetch,
    JavaScriptAxios,
    PythonRequests,
    GoNetHttp,
    RustReqwest,
    JavaHttpClient,
    CSharpHttpClient,
    PhpCurl,
    Grpcurl,
}

impl Lang {
    /// What an HTTP request can be written as.
    pub const ALL: [Lang; 9] = [
        Lang::Curl,
        Lang::JavaScriptFetch,
        Lang::JavaScriptAxios,
        Lang::PythonRequests,
        Lang::GoNetHttp,
        Lang::RustReqwest,
        Lang::JavaHttpClient,
        Lang::CSharpHttpClient,
        Lang::PhpCurl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Curl => "cURL",
            Self::JavaScriptFetch => "JavaScript (fetch)",
            Self::JavaScriptAxios => "JavaScript (axios)",
            Self::PythonRequests => "Python (requests)",
            Self::GoNetHttp => "Go (net/http)",
            Self::RustReqwest => "Rust (reqwest)",
            Self::JavaHttpClient => "Java (HttpClient)",
            Self::CSharpHttpClient => "C# (HttpClient)",
            Self::PhpCurl => "PHP (cURL)",
            Self::Grpcurl => "grpcurl",
        }
    }

    pub fn from_label(label: &str) -> Option<Lang> {
        Self::ALL.into_iter().find(|lang| lang.label() == label)
    }

    pub fn syntax(self) -> &'static str {
        match self {
            Self::Curl | Self::Grpcurl => "sh",
            Self::JavaScriptFetch | Self::JavaScriptAxios => "js",
            Self::PythonRequests => "py",
            Self::GoNetHttp => "go",
            Self::RustReqwest => "rs",
            Self::JavaHttpClient => "java",
            Self::CSharpHttpClient => "cs",
            Self::PhpCurl => "php",
        }
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub keep_variables: bool,
}

pub fn generate(
    lang: Lang,
    request: &ResolvedRequest<'_>,
    options: Options,
) -> Result<String, String> {
    match lang {
        Lang::Curl => return crate::curl::export(request),
        Lang::Grpcurl => return crate::grpcurl::export(request, options),
        _ => {}
    }
    let plan = Plan::build(request, options)?;
    Ok(match lang {
        Lang::Curl | Lang::Grpcurl => unreachable!("handled above"),
        Lang::JavaScriptFetch => javascript::fetch(&plan),
        Lang::JavaScriptAxios => javascript::axios(&plan),
        Lang::PythonRequests => python::requests(&plan),
        Lang::GoNetHttp => go::net_http(&plan),
        Lang::RustReqwest => rust::reqwest(&plan),
        Lang::JavaHttpClient => java::http_client(&plan),
        Lang::CSharpHttpClient => csharp::http_client(&plan),
        Lang::PhpCurl => php::curl(&plan),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    Text { name: String, value: String },
    File { name: String, file_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Payload {
    None,
    Raw(String),
    UrlEncoded(Vec<(String, String)>),
    Multipart(Vec<Part>),
    File(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Payload,
}

impl Plan {
    pub(crate) fn build(request: &ResolvedRequest<'_>, options: Options) -> Result<Self, String> {
        if let Auth::Digest { .. } | Auth::AwsSigV4 { .. } = request.auth {
            return Err(
                "Digest and AWS Signature auth depend on the server's challenge or the time of sending, so only cURL can express them"
                    .to_owned(),
            );
        }
        let mut headers: Vec<(String, String)> = request
            .headers
            .iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        if let Some((name, value)) = auth_header(&request.auth, options) {
            headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name));
            headers.push((name, value));
        }
        let body = payload(&request.body)?;
        match &body {
            Payload::UrlEncoded(_) => {
                if !has(&headers, "content-type") {
                    headers.push((
                        "Content-Type".to_owned(),
                        "application/x-www-form-urlencoded".to_owned(),
                    ));
                }
            }
            Payload::Multipart(_) => {
                headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
            }
            Payload::None | Payload::Raw(_) | Payload::File(_) => {}
        }
        Ok(Self {
            method: request.method.to_string(),
            url: request.full_url(),
            headers,
            body,
        })
    }

    pub(crate) fn merged_headers(&self) -> Vec<(String, String)> {
        let mut merged: Vec<(String, String)> = Vec::new();
        for (name, value) in &self.headers {
            match merged
                .iter_mut()
                .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            {
                Some((_, existing)) => {
                    existing.push_str(", ");
                    existing.push_str(value);
                }
                None => merged.push((name.clone(), value.clone())),
            }
        }
        merged
    }

    pub(crate) fn has_files(&self) -> bool {
        match &self.body {
            Payload::Multipart(parts) => parts.iter().any(|p| matches!(p, Part::File { .. })),
            Payload::File(_) => true,
            Payload::None | Payload::Raw(_) | Payload::UrlEncoded(_) => false,
        }
    }

    pub(crate) fn urlencoded_string(pairs: &[(String, String)]) -> String {
        pairs
            .iter()
            .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
            .collect::<Vec<_>>()
            .join("&")
    }
}

fn has(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
}

pub(crate) fn auth_header(auth: &Auth<String>, options: Options) -> Option<(String, String)> {
    let authorization = |value: String| Some(("Authorization".to_owned(), value));
    match auth {
        Auth::Bearer { token } if !token.is_empty() => authorization(format!("Bearer {token}")),
        Auth::Basic { user, pass } if !user.is_empty() => authorization(format!(
            "Basic {}",
            general_purpose::STANDARD.encode(format!("{user}:{pass}"))
        )),
        Auth::ApiKey {
            name,
            value,
            location: ApiKeyLocation::Header,
        } if !name.is_empty() && !value.is_empty() => Some((name.clone(), value.clone())),
        Auth::Cookie { cookies } if !cookies.is_empty() => {
            Some(("Cookie".to_owned(), cookies.clone()))
        }
        Auth::Jwt { secret, subject } if !secret.is_empty() => {
            if options.keep_variables {
                authorization("Bearer <JWT signed with your secret>".to_owned())
            } else {
                authorization(format!("Bearer {}", make_jwt(subject, secret)))
            }
        }
        Auth::OAuth2 { prefix, token } if !token.is_empty() => {
            let prefix = prefix.trim();
            authorization(if prefix.is_empty() {
                token.clone()
            } else {
                format!("{prefix} {token}")
            })
        }
        _ => None,
    }
}

fn payload(body: &ResolvedBody<'_>) -> Result<Payload, String> {
    let raw = |text: &str| {
        if text.trim().is_empty() {
            Payload::None
        } else {
            Payload::Raw(text.to_owned())
        }
    };
    Ok(match body {
        ResolvedBody::None => Payload::None,
        ResolvedBody::Json(text) | ResolvedBody::Text(text) => raw(text),
        ResolvedBody::GraphQl { query, variables } => {
            if query.trim().is_empty() && variables.trim().is_empty() {
                Payload::None
            } else {
                raw(&graphql_body(query, variables)?)
            }
        }
        ResolvedBody::UrlEncoded(pairs) => {
            let pairs: Vec<(String, String)> = pairs
                .iter()
                .filter(|(name, _)| !name.is_empty())
                .cloned()
                .collect();
            if pairs.is_empty() {
                Payload::None
            } else {
                Payload::UrlEncoded(pairs)
            }
        }
        ResolvedBody::Binary { file_name, .. } => {
            Payload::File((*file_name).unwrap_or("file").to_owned())
        }
        ResolvedBody::Form(fields) => {
            let fields: Vec<_> = fields.iter().filter(|f| !f.name.is_empty()).collect();
            if fields.is_empty() {
                Payload::None
            } else {
                Payload::Multipart(
                    fields
                        .iter()
                        .map(|f| match &f.value {
                            FieldValue::Text(value) => Part::Text {
                                name: f.name.clone(),
                                value: value.clone(),
                            },
                            FieldValue::File { file_name, .. } => Part::File {
                                name: f.name.clone(),
                                file_name: (*file_name).unwrap_or("file").to_owned(),
                            },
                        })
                        .collect(),
                )
            }
        }
    })
}

pub(crate) fn escape_c_like(text: &str, quote: char, control: fn(char) -> String) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&control(c)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests;
