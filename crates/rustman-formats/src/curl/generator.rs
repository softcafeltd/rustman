use rustman_core::domain::model::Auth;
use rustman_core::domain::request::{ApiKeyLocation, HttpMethod, graphql_body};
use rustman_core::domain::resolved::{FieldValue, ResolvedBody, ResolvedField, ResolvedRequest};
use rustman_core::jwt::make_jwt;
use rustman_core::url::percent_encode;

/// The request as a multi-line `curl` command, one option per line. Fails
/// only on GraphQL variables that aren't a JSON object. The command follows
/// redirects when the request does, and writes a HEAD request as `--head`: with
/// `--request HEAD` curl waits for a body that never comes.
pub fn export(req: &ResolvedRequest<'_>) -> Result<String, String> {
    let body = body_args(&req.body)?;
    let mut parts = Vec::new();
    if req.follow_redirects {
        parts.push("--location".to_owned());
    }
    if req.method == HttpMethod::Head {
        parts.push("--head".to_owned());
    } else if req.method != HttpMethod::Get || !body.is_empty() {
        parts.push(format!("--request {}", req.method));
    }
    parts.push(format!("--url {}", shell_escape(&req.full_url())));
    parts.extend(auth_args(&req.auth));
    parts.extend(
        req.headers
            .iter()
            .map(|(name, value)| header_arg(name, value)),
    );
    if let Auth::Cookie { cookies } = &req.auth {
        parts.extend(cookie_arg(cookies));
    }
    parts.extend(body);
    Ok(format!("curl \\\n  {}", parts.join(" \\\n  ")))
}

/// An empty value is written `Name;`: curl reads `Name:` as "don't send it".
fn header_arg(name: &str, value: &str) -> String {
    let header = if value.trim().is_empty() {
        format!("{name};")
    } else {
        format!("{name}: {value}")
    };
    format!("--header {}", shell_escape(&header))
}

/// The options the auth adds, if any; a query API key is in the URL and a
/// cookie goes with the other cookies.
fn auth_args(auth: &Auth<String>) -> Vec<String> {
    match auth {
        Auth::Digest { user, pass } if !user.is_empty() => vec![
            "--digest".to_owned(),
            format!("--user {}", shell_escape(&format!("{user}:{pass}"))),
        ],
        Auth::AwsSigV4 {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } if !access_key.is_empty() => {
            let mut args = vec![
                format!(
                    "--aws-sigv4 {}",
                    shell_escape(&format!("aws:amz:{region}:{service}"))
                ),
                format!(
                    "--user {}",
                    shell_escape(&format!("{access_key}:{secret_key}"))
                ),
            ];
            if !session_token.is_empty() {
                args.push(header_arg("x-amz-security-token", session_token));
            }
            args
        }
        other => auth_header(other).into_iter().collect(),
    }
}

fn auth_header(auth: &Auth<String>) -> Option<String> {
    match auth {
        Auth::Bearer { token } if !token.is_empty() => {
            Some(header_arg("Authorization", &format!("Bearer {token}")))
        }
        Auth::Basic { user, pass } if !user.is_empty() => Some(format!(
            "--user {}",
            shell_escape(&format!("{user}:{pass}"))
        )),
        Auth::ApiKey {
            name,
            value,
            location: ApiKeyLocation::Header,
        } if !name.is_empty() && !value.is_empty() => Some(header_arg(name, value)),
        Auth::Jwt { secret, subject } if !secret.is_empty() => Some(header_arg(
            "Authorization",
            &format!("Bearer {}", make_jwt(subject, secret)),
        )),
        _ => None,
    }
}

/// A `Cookie` header value as one `--cookie`, `;` and `,` inside values
/// escaped so curl doesn't split there.
fn cookie_arg(cookies: &str) -> Option<String> {
    let mut joined = String::new();
    for pair in cookies.split(';') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push_str("; ");
        }
        joined.push_str(name);
        joined.push('=');
        for c in value.chars() {
            match c {
                ';' => joined.push_str("%3B"),
                ',' => joined.push_str("%2C"),
                c => joined.push(c),
            }
        }
    }
    (!joined.is_empty()).then(|| format!("--cookie {}", shell_escape(&joined)))
}

fn body_args(body: &ResolvedBody<'_>) -> Result<Vec<String>, String> {
    let raw = |text: &str| {
        (!text.trim().is_empty())
            .then(|| format!("--data-raw {}", shell_escape(text)))
            .into_iter()
            .collect()
    };
    Ok(match body {
        ResolvedBody::None => Vec::new(),
        ResolvedBody::Json(text) | ResolvedBody::Text(text) => raw(text),
        ResolvedBody::GraphQl { query, variables } => {
            if query.trim().is_empty() && variables.trim().is_empty() {
                Vec::new()
            } else {
                raw(&graphql_body(query, variables)?)
            }
        }
        ResolvedBody::UrlEncoded(pairs) => pairs
            .iter()
            .filter(|(name, _)| !name.is_empty())
            // curl encodes only the content, so the name goes encoded.
            .map(|(name, value)| {
                format!(
                    "--data-urlencode {}",
                    shell_escape(&format!("{}={value}", percent_encode(name)))
                )
            })
            .collect(),
        ResolvedBody::Form(fields) => form_args(fields),
        // File data lives in the model as base64, with no path on disk, so
        // the command names the file for the user to fill in.
        ResolvedBody::Binary { file_name, .. } => vec![format!(
            "--data-binary {}",
            shell_escape(&format!("@{}", file_name.unwrap_or("file")))
        )],
    })
}

fn form_args(fields: &[ResolvedField<'_>]) -> Vec<String> {
    fields
        .iter()
        .filter(|f| !f.name.is_empty())
        .map(|field| {
            let (option, spec) = match &field.value {
                // `--form` would read a leading `@` or `<`, or a `;type=`,
                // as instructions rather than text.
                FieldValue::Text(text) => ("--form-string", format!("{}={text}", field.name)),
                FieldValue::File { file_name, .. } => (
                    "--form",
                    format!("{}=@{}", field.name, file_name.unwrap_or("file")),
                ),
            };
            format!("{option} {}", shell_escape(&spec))
        })
        .collect()
}

pub(crate) fn shell_escape(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }

    let safe = s.bytes().all(|b| {
        matches!(b,
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'
            | b'-' | b'_' | b'.' | b'/' | b':' | b'@'
            | b',' | b'+' | b'%' | b'='
        )
    });

    if safe {
        return s.to_string();
    }

    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(name: &str, value: &str) -> ResolvedField<'static> {
        ResolvedField {
            name: name.to_owned(),
            value: FieldValue::Text(value.to_owned()),
        }
    }

    fn file(name: &str, file_name: &'static str) -> ResolvedField<'static> {
        ResolvedField {
            name: name.to_owned(),
            value: FieldValue::File {
                file_name: Some(file_name),
                data: None,
                mime_type: None,
            },
        }
    }

    fn form(fields: Vec<ResolvedField<'static>>) -> String {
        export(&resolved(Auth::None, ResolvedBody::Form(fields))).unwrap()
    }

    #[test]
    fn form_data_fields_produce_form_flags() {
        let cmd = form(vec![text("name", "rustman"), file("avatar", "avatar.png")]);

        assert!(cmd.contains("--form-string name=rustman"), "cmd was: {cmd}");
        assert!(cmd.contains("--form avatar=@avatar.png"), "cmd was: {cmd}");
        assert!(!cmd.contains("--data-raw"));
    }

    #[test]
    fn text_fields_next_to_files_are_sent_literally() {
        let cmd = form(vec![
            text("note", "@not-a-file;type=x"),
            file("doc", "a.txt"),
        ]);

        assert!(
            cmd.contains("--form-string 'note=@not-a-file;type=x'"),
            "cmd was: {cmd}"
        );
        let parsed = crate::curl::parse(&cmd);
        assert_eq!(parsed.form[0].value, "@not-a-file;type=x");
        assert!(!parsed.form[0].is_file);
    }

    #[test]
    fn a_text_only_multipart_form_stays_multipart() {
        let cmd = form(vec![text("name", "rustman")]);
        assert!(cmd.contains("--form-string name=rustman"), "cmd was: {cmd}");
        assert!(!cmd.contains("--data-urlencode"));
    }

    #[test]
    fn url_encoded_and_binary_bodies_export_their_flags() {
        let encoded = ResolvedBody::UrlEncoded(vec![("a b".into(), "c d".into())]);
        let cmd = export(&resolved(Auth::None, encoded)).unwrap();
        assert!(
            cmd.contains("--data-urlencode 'a%20b=c d'"),
            "cmd was: {cmd}"
        );
        let binary = ResolvedBody::Binary {
            file_name: Some("photo.png"),
            data: None,
            mime_type: None,
        };
        let cmd = export(&resolved(Auth::None, binary)).unwrap();
        assert!(cmd.contains("--data-binary @photo.png"), "cmd was: {cmd}");
    }

    #[test]
    fn form_fields_without_a_name_are_skipped() {
        let cmd = form(vec![text("", "ignored")]);

        assert!(!cmd.contains("ignored"));
    }

    fn resolved(auth: Auth<String>, body: ResolvedBody<'static>) -> ResolvedRequest<'static> {
        ResolvedRequest {
            grpc: None,
            follow_redirects: true,
            method: HttpMethod::Post,
            url: "https://x.io/a".into(),
            query: vec![("q".into(), "a b".into())],
            headers: [("X-Tag", "1")].into_iter().collect(),
            auth,
            body,
        }
    }

    #[test]
    fn location_is_written_only_when_the_request_follows_redirects() {
        let mut req = resolved(Auth::None, ResolvedBody::None);
        assert!(export(&req).unwrap().contains("--location"));
        req.follow_redirects = false;
        assert!(!export(&req).unwrap().contains("--location"));
    }

    #[test]
    fn a_resolved_request_exports_with_its_query_and_headers() {
        let req = resolved(Auth::None, ResolvedBody::Json("{\"a\":1}".into()));
        assert_eq!(
            export(&req).unwrap(),
            "curl \\\n  --location \\\n  --request POST \\\n  --url 'https://x.io/a?q=a%20b' \\\n  \
             --header 'X-Tag: 1' \\\n  --data-raw '{\"a\":1}'"
        );
    }

    #[test]
    fn every_auth_scheme_exports_the_way_it_is_sent() {
        let cases = [
            (
                Auth::ApiKey {
                    name: "X-Key".into(),
                    value: "k".into(),
                    location: ApiKeyLocation::Header,
                },
                "--header 'X-Key: k'",
            ),
            (
                Auth::ApiKey {
                    name: "key".into(),
                    value: "k".into(),
                    location: ApiKeyLocation::Query,
                },
                "--url 'https://x.io/a?q=a%20b&key=k'",
            ),
            (
                Auth::Cookie {
                    cookies: "sid=1; theme=a;b".into(),
                },
                "--cookie 'sid=1; theme=a; b='",
            ),
            (
                Auth::Basic {
                    user: "me".into(),
                    pass: "pw".into(),
                },
                "--user me:pw",
            ),
            (
                Auth::Jwt {
                    secret: "s".into(),
                    subject: "u".into(),
                },
                "--header 'Authorization: Bearer ey",
            ),
        ];
        for (auth, expected) in cases {
            let cmd = export(&resolved(auth, ResolvedBody::None)).unwrap();
            assert!(cmd.contains(expected), "{expected} not in {cmd}");
        }
    }

    #[test]
    fn graphql_exports_the_document_it_sends() {
        let body = ResolvedBody::GraphQl {
            query: "{ me }".into(),
            variables: "{\"id\": 1}".into(),
        };
        let cmd = export(&resolved(Auth::None, body)).unwrap();
        assert!(
            cmd.contains(r#"--data-raw '{"query":"{ me }","variables":{"id":1}}'"#),
            "{cmd}"
        );

        let bad = ResolvedBody::GraphQl {
            query: "{ me }".into(),
            variables: "[1]".into(),
        };
        assert!(export(&resolved(Auth::None, bad)).is_err());
    }

    fn request(
        method: HttpMethod,
        url: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        auth: Auth<String>,
        body: ResolvedBody<'static>,
    ) -> ResolvedRequest<'static> {
        ResolvedRequest {
            grpc: None,
            follow_redirects: true,
            method,
            url: url.into(),
            query: query
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
            headers: headers.iter().copied().collect(),
            auth,
            body,
        }
    }

    fn json(text: &str) -> ResolvedBody<'static> {
        ResolvedBody::Json(text.into())
    }

    #[allow(clippy::too_many_lines)]
    fn matrix() -> Vec<(&'static str, ResolvedRequest<'static>)> {
        let none = || Auth::None;
        let get = |url, query: &[(&str, &str)], headers: &[(&str, &str)]| {
            request(
                HttpMethod::Get,
                url,
                query,
                headers,
                Auth::None,
                ResolvedBody::None,
            )
        };
        vec![
            ("get", get("https://x.io/a", &[], &[])),
            (
                "get with query and headers",
                get(
                    "https://x.io/a",
                    &[("q", "a b"), ("page", "2")],
                    &[("X-Tag", "1"), ("Accept", "application/json")],
                ),
            ),
            (
                "get with a quote in the query",
                get("https://x.io/a", &[("q", "it's")], &[]),
            ),
            (
                "get with a fragment",
                get("https://x.io/a#top", &[("q", "1")], &[]),
            ),
            (
                "get with a port",
                get("http://localhost:3000/a/b", &[], &[]),
            ),
            (
                "post json",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[("Content-Type", "application/json")],
                    none(),
                    json("{\"a\":1,\"b\":\"it's\"}"),
                ),
            ),
            (
                "post text",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[("Content-Type", "text/plain")],
                    none(),
                    ResolvedBody::Text("hello world".into()),
                ),
            ),
            (
                "put json",
                request(
                    HttpMethod::Put,
                    "https://x.io/a/1",
                    &[],
                    &[("Content-Type", "application/json")],
                    none(),
                    json("{\"a\":2}"),
                ),
            ),
            (
                "patch json",
                request(
                    HttpMethod::Patch,
                    "https://x.io/a/1",
                    &[],
                    &[("Content-Type", "application/json")],
                    none(),
                    json("{\"a\":3}"),
                ),
            ),
            (
                "delete with a body",
                request(
                    HttpMethod::Delete,
                    "https://x.io/a/1",
                    &[],
                    &[("Content-Type", "application/json")],
                    none(),
                    json("{\"id\":1}"),
                ),
            ),
            (
                "delete",
                request(
                    HttpMethod::Delete,
                    "https://x.io/a/1",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::None,
                ),
            ),
            (
                "head",
                request(
                    HttpMethod::Head,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::None,
                ),
            ),
            (
                "options",
                request(
                    HttpMethod::Options,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::None,
                ),
            ),
            (
                "post without a body",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::None,
                ),
            ),
            (
                "urlencoded form",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::UrlEncoded(vec![
                        ("name".into(), "a b&c".into()),
                        ("x".into(), "1".into()),
                    ]),
                ),
            ),
            (
                "text-only multipart form",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::Form(vec![text("name", "rustman")]),
                ),
            ),
            (
                "binary file",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[("Content-Type", "image/png")],
                    none(),
                    ResolvedBody::Binary {
                        file_name: Some("avatar.png"),
                        data: None,
                        mime_type: None,
                    },
                ),
            ),
            (
                "multipart form",
                request(
                    HttpMethod::Post,
                    "https://x.io/a",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::Form(vec![
                        text("name", "rustman"),
                        text("note", "@not-a-file"),
                        file("avatar", "avatar.png"),
                    ]),
                ),
            ),
            (
                "graphql",
                request(
                    HttpMethod::Post,
                    "https://x.io/g",
                    &[],
                    &[],
                    none(),
                    ResolvedBody::GraphQl {
                        query: "{ me { id } }".into(),
                        variables: "{\"id\": 1}".into(),
                    },
                ),
            ),
            (
                "bearer",
                request(
                    HttpMethod::Get,
                    "https://x.io/a",
                    &[],
                    &[],
                    Auth::Bearer {
                        token: "tok".into(),
                    },
                    ResolvedBody::None,
                ),
            ),
            (
                "api key in a header",
                request(
                    HttpMethod::Get,
                    "https://x.io/a",
                    &[],
                    &[],
                    Auth::ApiKey {
                        name: "X-Key".into(),
                        value: "k".into(),
                        location: ApiKeyLocation::Header,
                    },
                    ResolvedBody::None,
                ),
            ),
            (
                "api key in the query",
                request(
                    HttpMethod::Get,
                    "https://x.io/a",
                    &[("q", "1")],
                    &[],
                    Auth::ApiKey {
                        name: "key".into(),
                        value: "k".into(),
                        location: ApiKeyLocation::Query,
                    },
                    ResolvedBody::None,
                ),
            ),
            (
                "an empty header",
                get("https://x.io/a", &[], &[("X-Empty", "")]),
            ),
        ]
    }

    #[test]
    fn every_row_of_the_matrix_exports_and_reads_back_as_the_same_request() {
        for (name, req) in matrix() {
            let cmd = export(&req).unwrap_or_else(|e| panic!("{name}: {e}"));
            let parsed = crate::curl::parse(&cmd);
            assert!(parsed.notes.is_empty(), "{name}: {:?}\n{cmd}", parsed.notes);

            let has_body = !matches!(req.body, ResolvedBody::None | ResolvedBody::Form(_)) || {
                matches!(&req.body, ResolvedBody::Form(fields) if !fields.is_empty())
            };
            let default_method = if has_body { "POST" } else { "GET" };
            let method = parsed.method.as_deref().unwrap_or(default_method);
            assert_eq!(method, req.method.as_str(), "{name}\n{cmd}");

            assert_eq!(
                parsed.url.as_deref(),
                Some(req.full_url().as_str()),
                "{name}\n{cmd}"
            );

            let sent: Vec<(&str, &str)> = req.headers.iter().collect();
            let mut read: Vec<(&str, &str)> = parsed.header.iter().collect();
            if let Auth::Bearer { token } = &req.auth {
                assert_eq!(
                    read.remove(0),
                    ("Authorization", format!("Bearer {token}").as_str()),
                    "{name}"
                );
            }
            if let Auth::ApiKey {
                name: key,
                value,
                location: ApiKeyLocation::Header,
            } = &req.auth
            {
                assert_eq!(read.remove(0), (key.as_str(), value.as_str()), "{name}");
            }
            if let ResolvedBody::UrlEncoded(pairs) = &req.body
                && !pairs.is_empty()
            {
                let implied = read
                    .iter()
                    .position(|h| h.0.eq_ignore_ascii_case("content-type"));
                assert_eq!(
                    implied.map(|i| read.remove(i).1),
                    Some("application/x-www-form-urlencoded"),
                    "{name}"
                );
            }
            let read: Vec<(&str, &str)> = read
                .into_iter()
                .map(|(k, v)| {
                    if v.is_empty() {
                        (k.trim_end_matches(';'), v)
                    } else {
                        (k, v)
                    }
                })
                .collect();
            assert_eq!(read, sent, "{name}\n{cmd}");

            match &req.body {
                ResolvedBody::Json(text) | ResolvedBody::Text(text) => {
                    assert_eq!(parsed.body.as_deref(), Some(text.as_str()), "{name}");
                }
                ResolvedBody::GraphQl { .. } => {
                    assert_eq!(
                        parsed.body.as_deref(),
                        Some(req.body.sent_text().as_str()),
                        "{name}"
                    );
                }
                ResolvedBody::Form(fields) => {
                    assert_eq!(parsed.form.len(), fields.len(), "{name}\n{cmd}");
                    if fields
                        .iter()
                        .any(|f| matches!(f.value, FieldValue::File { .. }))
                    {
                        assert!(
                            parsed
                                .form
                                .iter()
                                .any(|f| f.is_file && f.value == "avatar.png"),
                            "{name}"
                        );
                    }
                }
                ResolvedBody::UrlEncoded(pairs) => {
                    let body = parsed.body.as_deref().unwrap_or_default();
                    assert_eq!(body.split('&').count(), pairs.len(), "{name}\n{cmd}");
                }
                ResolvedBody::Binary { file_name, .. } => {
                    assert_eq!(parsed.binary_file.as_deref(), *file_name, "{name}\n{cmd}");
                }
                ResolvedBody::None => {
                    assert!(parsed.body.is_none() && parsed.form.is_empty(), "{name}");
                }
            }
        }
    }

    const MATRIX_SNAPSHOT: &str = "tests/fixtures/curl_matrix.txt";

    fn matrix_output() -> String {
        matrix()
            .into_iter()
            .map(|(name, req)| {
                format!(
                    "### {name}
{}
",
                    export(&req).unwrap()
                )
            })
            .collect()
    }

    #[test]
    fn every_row_of_the_matrix_matches_its_snapshot() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(MATRIX_SNAPSHOT);
        let actual = matrix_output();
        if std::env::var_os("RUSTMAN_BLESS").is_some() && std::env::var_os("CI").is_none() {
            std::fs::write(&path, &actual).unwrap();
        }
        let expected = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(
            actual, expected,
            "the exported commands changed; rerun with RUSTMAN_BLESS=1 only for an intended change"
        );
    }

    #[test]
    fn a_head_request_uses_head_not_request_head() {
        let req = request(
            HttpMethod::Head,
            "https://x.io/a",
            &[],
            &[],
            Auth::None,
            ResolvedBody::None,
        );
        let cmd = export(&req).unwrap();
        assert!(
            cmd.contains("--head") && !cmd.contains("--request"),
            "{cmd}"
        );
    }

    #[test]
    fn an_empty_form_exports_no_body() {
        let cmd = export(&resolved(Auth::None, ResolvedBody::Form(Vec::new()))).unwrap();
        assert!(!cmd.contains("--data") && !cmd.contains("--form"), "{cmd}");
    }
}
