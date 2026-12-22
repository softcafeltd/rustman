//! Which saved values are credentials, so a shared file can leave them out.

use serde_json::Value;

use crate::domain::collection::SavedRequest;
use crate::domain::group::{ImportedCollection, ImportedGroup};
use crate::domain::model::AuthSettings;
use crate::domain::request::KeyValue;
use crate::domain::variable::{Variable, VariableKind};
use crate::template::is_only_placeholders;

/// Whether `value` is a credential to leave out of a shared file. A value
/// that is only `{{variable}}` placeholders names where the secret is kept
/// rather than holding it, so it isn't one, and neither is JSON whose values
/// all are.
pub fn is_secret_value(value: &str) -> bool {
    if value.trim().is_empty() || is_only_placeholders(value) {
        return false;
    }
    match serde_json::from_str(value) {
        Ok(json @ (Value::Object(_) | Value::Array(_))) => holds_secret(&json),
        _ => true,
    }
}

fn holds_secret(json: &Value) -> bool {
    match json {
        Value::Object(fields) => fields.values().any(holds_secret),
        Value::Array(items) => items.iter().any(holds_secret),
        Value::String(text) => !text.trim().is_empty() && !is_only_placeholders(text),
        Value::Number(_) => true,
        Value::Null | Value::Bool(_) => false,
    }
}

/// Header rows whose value is a credential, matched case-insensitively.
pub const CREDENTIAL_HEADERS: [&str; 6] = [
    "Authorization",
    "Proxy-Authorization",
    "Cookie",
    "X-Api-Key",
    "Api-Key",
    "X-Auth-Token",
];

pub fn credential_values<'a>(
    auth: [&'a mut String; 11],
    cookies: &'a mut [KeyValue],
    headers: &'a mut [KeyValue],
) -> impl Iterator<Item = &'a mut String> {
    let cookies = cookies.iter_mut().map(|row| &mut row.value);
    let headers = headers
        .iter_mut()
        .filter(|row| is_credential_header(&row.key))
        .map(|row| &mut row.value);
    auth.into_iter().chain(cookies).chain(headers)
}

pub fn is_credential_header(name: &str) -> bool {
    CREDENTIAL_HEADERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name.trim()))
}

pub fn request_credentials(request: &mut SavedRequest) -> impl Iterator<Item = &mut String> {
    credential_values(
        [
            &mut request.bearer_token,
            &mut request.basic_pass,
            &mut request.api_key_value,
            &mut request.jwt_secret,
            &mut request.cookie_string,
            &mut request.oauth2.access_token,
            &mut request.oauth2.client_secret,
            &mut request.oauth2.password,
            &mut request.digest.pass,
            &mut request.aws_sigv4.secret_key,
            &mut request.aws_sigv4.session_token,
        ],
        &mut request.cookies,
        &mut request.headers,
    )
    .chain(request.protocol_options.credentials())
}

pub fn auth_credentials(auth: &mut AuthSettings) -> impl Iterator<Item = &mut String> {
    [
        &mut auth.bearer.token,
        &mut auth.basic.pass,
        &mut auth.api_key.value,
        &mut auth.jwt.secret,
        &mut auth.cookie.cookies,
        &mut auth.oauth2.access_token,
        &mut auth.oauth2.client_secret,
        &mut auth.oauth2.password,
        &mut auth.digest.pass,
        &mut auth.aws_sigv4.secret_key,
        &mut auth.aws_sigv4.session_token,
    ]
    .into_iter()
}

pub fn variable_credentials(variables: &mut [Variable]) -> impl Iterator<Item = &mut String> {
    variables
        .iter_mut()
        .filter(|variable| variable.kind == VariableKind::Secret)
        .flat_map(|variable| std::iter::once(&mut variable.value).chain(variable.current.as_mut()))
}

/// Blanks every credential [`is_secret_value`] flags in `request`: the
/// bearer token, Basic password, API key value, JWT secret and Cookie auth
/// string whichever auth is active, every cookie row's value, and the value
/// of each [`CREDENTIAL_HEADERS`] row. Names, enabled flags and row order
/// stay. Params are left alone: a credential can't be told from their names.
pub fn strip_secrets(request: &mut SavedRequest) {
    blank_secrets(request_credentials(request));
}

/// Blanks the credentials of every scheme `auth` holds, as [`strip_secrets`]
/// does for a request.
pub fn strip_auth_secrets(auth: &mut AuthSettings) {
    blank_secrets(auth_credentials(auth));
}

fn blank_secrets<'a>(values: impl Iterator<Item = &'a mut String>) {
    for value in values {
        if is_secret_value(value) {
            value.clear();
        }
    }
}

/// Leaves out of `variables` what a shared file must not carry: every
/// current value, which belongs to this machine, and the initial value of a
/// secret variable.
pub fn strip_variable_secrets(variables: &mut [Variable]) {
    for variable in variables {
        variable.current = None;
        if variable.kind == VariableKind::Secret && is_secret_value(&variable.value) {
            variable.value.clear();
        }
    }
}

/// [`strip_secrets`] for every request in `collection`, folders included, and
/// [`strip_variable_secrets`] for its variables.
pub fn strip_collection_secrets(collection: &mut ImportedCollection) {
    strip_variable_secrets(&mut collection.collection.variables);
    strip_auth_secrets(&mut collection.collection.auth);
    collection.requests.iter_mut().for_each(strip_secrets);
    collection.groups.iter_mut().for_each(strip_group_secrets);
}

fn strip_group_secrets(group: &mut ImportedGroup) {
    strip_auth_secrets(&mut group.auth);
    group.requests.iter_mut().for_each(strip_secrets);
    group.groups.iter_mut().for_each(strip_group_secrets);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, value: &str, enabled: bool) -> KeyValue {
        KeyValue {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            enabled,
            description: String::new(),
        }
    }

    fn rows(rows: &[KeyValue]) -> Vec<(&str, &str, bool)> {
        rows.iter()
            .map(|r| (r.key.as_str(), r.value.as_str(), r.enabled))
            .collect()
    }

    fn variable(key: &str, value: &str, kind: VariableKind, current: Option<&str>) -> Variable {
        Variable {
            key: key.into(),
            value: value.into(),
            kind,
            current: current.map(str::to_owned),
            ..Variable::new_empty()
        }
    }

    #[test]
    fn json_is_a_secret_when_one_of_its_values_is() {
        assert!(!is_secret_value(
            r#"{"token": "{{token}}", "v": [true, null, ""]}"#
        ));
        assert!(is_secret_value(r#"{"token": "{{token}}", "user": "bob"}"#));
        assert!(is_secret_value(r#"{"pin": 1234}"#));
        assert!(is_secret_value(r#"{"token": abc"#));
    }

    #[test]
    fn a_socket_io_auth_payload_is_stripped_like_any_credential() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.protocol_options.socket_io.namespace = "/chat".into();
        request.protocol_options.socket_io.auth = r#"{"token":"abc"}"#.into();
        strip_secrets(&mut request);
        assert_eq!(request.protocol_options.socket_io.auth, "");
        assert_eq!(request.protocol_options.socket_io.namespace, "/chat");
    }

    #[test]
    fn a_shared_file_loses_current_values_and_secret_initial_values() {
        let mut variables = vec![
            variable(
                "plain",
                "https://a.test",
                VariableKind::Default,
                Some("http://localhost"),
            ),
            variable("token", "s3cret", VariableKind::Secret, Some("mine")),
            variable("ref", "{{vault_token}}", VariableKind::Secret, None),
        ];
        strip_variable_secrets(&mut variables);
        let seen: Vec<(&str, &str, Option<&str>)> = variables
            .iter()
            .map(|v| (v.key.as_str(), v.value.as_str(), v.current.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                ("plain", "https://a.test", None),
                ("token", "", None),
                ("ref", "{{vault_token}}", None),
            ]
        );
    }

    #[test]
    fn placeholders_are_references_not_secrets() {
        assert!(is_secret_value("hunter2"));
        assert!(is_secret_value("Bearer {{token}}"));
        assert!(is_secret_value("{{user}}:{{pass}}"));
        assert!(!is_secret_value("{{token}}"));
        assert!(!is_secret_value(" {{a}}{{b}} "));
        assert!(!is_secret_value(""));
    }

    #[test]
    fn every_credential_is_blanked_and_references_are_kept() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.bearer_token = "t0k".into();
        request.basic_user = "admin".into();
        request.basic_pass = "{{password}}".into();
        request.api_key_name = "X-Key".into();
        request.api_key_value = "k3y".into();
        request.jwt_secret = "signing".into();
        request.jwt_subject = "user-1".into();
        request.cookie_string = "sid=abc".into();

        strip_secrets(&mut request);

        assert_eq!(request.bearer_token, "");
        assert_eq!(request.basic_pass, "{{password}}");
        assert_eq!(request.api_key_value, "");
        assert_eq!(request.jwt_secret, "");
        assert_eq!(request.cookie_string, "");
        assert_eq!(
            (
                request.basic_user.as_str(),
                request.api_key_name.as_str(),
                request.jwt_subject.as_str()
            ),
            ("admin", "X-Key", "user-1")
        );
    }

    #[test]
    fn oauth2_credentials_are_blanked_but_the_endpoint_and_client_id_stay() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.oauth2.access_token = "tok".into();
        request.oauth2.client_secret = "shh".into();
        request.oauth2.password = "{{pw}}".into();
        request.oauth2.client_id = "id".into();
        request.oauth2.token_url = "https://auth.test/token".into();

        strip_secrets(&mut request);

        assert_eq!(request.oauth2.access_token, "");
        assert_eq!(request.oauth2.client_secret, "");
        assert_eq!(request.oauth2.password, "{{pw}}");
        assert_eq!(request.oauth2.client_id, "id");
        assert_eq!(request.oauth2.token_url, "https://auth.test/token");
    }

    #[test]
    fn digest_and_aws_secrets_are_blanked_but_names_and_scope_stay() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.digest.user = "bob".into();
        request.digest.pass = "pw".into();
        request.aws_sigv4.access_key = "AKID".into();
        request.aws_sigv4.secret_key = "sk".into();
        request.aws_sigv4.session_token = "{{token}}".into();
        request.aws_sigv4.region = "us-east-1".into();
        request.aws_sigv4.service = "s3".into();

        strip_secrets(&mut request);

        assert_eq!(request.digest.pass, "");
        assert_eq!(request.digest.user, "bob");
        assert_eq!(request.aws_sigv4.secret_key, "");
        assert_eq!(request.aws_sigv4.session_token, "{{token}}");
        assert_eq!(request.aws_sigv4.access_key, "AKID");
        assert_eq!(request.aws_sigv4.region, "us-east-1");
        assert_eq!(request.aws_sigv4.service, "s3");

        let mut auth = AuthSettings::default();
        auth.digest.pass = "pw".into();
        auth.aws_sigv4.secret_key = "sk".into();
        strip_auth_secrets(&mut auth);
        assert_eq!(
            (
                auth.digest.pass.as_str(),
                auth.aws_sigv4.secret_key.as_str()
            ),
            ("", "")
        );
    }

    #[test]
    fn collection_and_folder_auth_is_stripped_in_a_shared_file() {
        let mut tree = crate::domain::group::ImportedCollection {
            collection: crate::domain::collection::Collection::new("c".into()),
            requests: Vec::new(),
            groups: vec![ImportedGroup {
                id: "g".into(),
                parent_id: "c".into(),
                parent_is_collection: true,
                name: "g".into(),
                sort_order: 0,
                auth: AuthSettings::default(),
                requests: Vec::new(),
                groups: Vec::new(),
            }],
            flows: Vec::new(),
        };
        tree.collection.auth.bearer.token = "root".into();
        tree.groups[0].auth.basic.pass = "folder".into();
        tree.groups[0].auth.basic.user = "ada".into();

        strip_collection_secrets(&mut tree);

        assert_eq!(tree.collection.auth.bearer.token, "");
        assert_eq!(tree.groups[0].auth.basic.pass, "");
        assert_eq!(tree.groups[0].auth.basic.user, "ada");
    }

    #[test]
    fn credential_headers_and_cookie_rows_lose_their_values_in_place() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.headers = vec![
            row("authorization", "Bearer t0k", true),
            row("X-Tag", "keep-me", true),
            row("Proxy-Authorization", "Basic eHk=", false),
            row("COOKIE", "sid=1", true),
            row("x-api-key", "k3y", true),
            row("Api-Key", "{{api_key}}", true),
            row("X-Auth-Token", "tok", true),
            row("X-Api-Key-Id", "not-a-secret-name", true),
        ];
        request.cookies = vec![row("session", "abc", true), row("csrf", "{{csrf}}", false)];
        request.params = vec![row("token", "in-a-param", true)];

        strip_secrets(&mut request);

        assert_eq!(
            rows(&request.headers),
            [
                ("authorization", "", true),
                ("X-Tag", "keep-me", true),
                ("Proxy-Authorization", "", false),
                ("COOKIE", "", true),
                ("x-api-key", "", true),
                ("Api-Key", "{{api_key}}", true),
                ("X-Auth-Token", "", true),
                ("X-Api-Key-Id", "not-a-secret-name", true),
            ]
        );
        assert_eq!(
            rows(&request.cookies),
            [("session", "", true), ("csrf", "{{csrf}}", false)]
        );
        assert_eq!(rows(&request.params), [("token", "in-a-param", true)]);
    }
}
