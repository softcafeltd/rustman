use serde::{Deserialize, Serialize};

use super::model::AuthSettings;
use super::model::{AwsSigV4Auth, DigestAuth};
use super::oauth2::OAuth2Auth;
use super::passthrough::Passthrough;
use super::protocol::Protocol;
use super::protocol_options::ProtocolOptions;
use super::request::{
    ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, HttpMethod, KeyValue,
};
use super::variable::Variable;
use crate::baseline::BaselineRules;
use crate::checks::Checks;
use crate::example::SavedExample;
use crate::retry::Retry;

fn default_jwt_algo() -> String {
    "HS256".to_owned()
}

/// A named top-level container of requests and groups.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    /// Milliseconds since the Unix epoch; collections list oldest first.
    pub created_at: i64,
    /// Values every request in the collection can use as `{{name}}`. An
    /// active environment's value for the same name wins over these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Variable>,
    /// The auth requests and folders that inherit it send.
    #[serde(default, skip_serializing_if = "AuthSettings::is_default")]
    pub auth: AuthSettings,
    /// What the file this collection was imported from held beyond what
    /// Rustman models, written back on export.
    #[serde(default, skip_serializing_if = "Passthrough::is_empty")]
    pub passthrough: Passthrough,
    #[serde(default, skip_serializing_if = "BaselineRules::is_default")]
    pub baseline_rules: BaselineRules,
}

/// Whether `id` may identify a collection. Ids name files in git
/// repositories, so only 1 to 64 ASCII letters, digits, `-` and `_` pass, and
/// never a name Windows reserves for a device.
pub fn is_valid_collection_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !crate::text::is_windows_device_name(id)
}

impl Collection {
    /// An empty collection with a fresh id, created now.
    pub fn new(name: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            created_at: crate::time::now_millis(),
            variables: Vec::new(),
            auth: AuthSettings::default(),
            passthrough: Passthrough::default(),
            baseline_rules: BaselineRules::default(),
        }
    }
}

/// A request as saved in a collection, a history entry or a git file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedRequest {
    pub id: String,
    pub collection_id: String,
    /// The enclosing group, or `None` for a direct child of `collection_id`.
    #[serde(default)]
    pub group_id: Option<String>,
    /// Manual order among the siblings that share this request's parent.
    #[serde(default)]
    pub sort_order: i64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Protocol::is_http")]
    pub protocol: Protocol,
    #[serde(default, skip_serializing_if = "ProtocolOptions::is_default")]
    pub protocol_options: ProtocolOptions,
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub params: Vec<KeyValue>,
    /// Values for the `:name` segments of the URL path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_variables: Vec<KeyValue>,
    /// This request's own timeout in milliseconds; `None` uses the global one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Whether a redirect response is followed; `None` follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    /// How the request is sent again after a failure; `None` sends once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
    pub body: String,
    pub body_type: BodyType,
    /// GraphQL variables as typed (JSON text); the query itself is `body`.
    #[serde(default)]
    pub graphql_variables: String,
    pub auth_type: AuthType,
    pub bearer_token: String,
    pub basic_user: String,
    pub basic_pass: String,
    pub api_key_name: String,
    pub api_key_value: String,
    pub api_key_location: ApiKeyLocation,
    pub form_data_fields: Vec<FormField>,
    #[serde(default, skip_serializing_if = "BinaryFile::is_empty")]
    pub binary_file: BinaryFile,
    pub cookie_string: String,
    pub cookies: Vec<KeyValue>,
    #[serde(default)]
    pub jwt_secret: String,
    #[serde(default)]
    pub jwt_subject: String,
    #[serde(default = "default_jwt_algo")]
    pub jwt_algo: String,
    #[serde(default, skip_serializing_if = "OAuth2Auth::is_default")]
    pub oauth2: OAuth2Auth,
    #[serde(default, skip_serializing_if = "DigestAuth::is_default")]
    pub digest: DigestAuth,
    #[serde(default, skip_serializing_if = "AwsSigV4Auth::is_default")]
    pub aws_sigv4: AwsSigV4Auth,
    pub pre_request_script: String,
    pub test_script: String,
    #[serde(default, skip_serializing_if = "Checks::is_empty")]
    pub checks: Checks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<SavedExample>,
}

impl SavedRequest {
    /// Makes this new request one for `protocol`. A gRPC call is always a
    /// POST with a message, typed as JSON.
    pub fn set_protocol(&mut self, protocol: Protocol) {
        self.protocol = protocol;
        if protocol == Protocol::Grpc {
            self.method = HttpMethod::Post;
            self.body_type = BodyType::Json;
        }
    }

    pub fn effective_protocol(&self) -> Protocol {
        self.protocol.or_from_url(&self.url)
    }

    /// The method, or the protocol's badge when it has no methods.
    pub fn method_label(&self) -> &'static str {
        self.effective_protocol()
            .badge()
            .unwrap_or_else(|| self.method.as_str())
    }

    /// A copy of this request under a fresh id, in `collection_id`, named `name`.
    pub fn duplicate_in(&self, collection_id: String, name: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id,
            name,
            ..self.clone()
        }
    }

    /// An empty GET request directly under `collection_id`.
    pub fn new_in(collection_id: String, name: String) -> Self {
        Self::new_in_group(collection_id, None, name, 0)
    }

    /// An empty GET request under `group_id` (or the collection itself), at
    /// position `sort_order` among its siblings.
    pub fn new_in_group(
        collection_id: String,
        group_id: Option<String>,
        name: String,
        sort_order: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id,
            group_id,
            sort_order,
            name,
            method: HttpMethod::Get,
            url: String::new(),
            headers: Vec::new(),
            params: Vec::new(),
            path_variables: Vec::new(),
            timeout_ms: None,
            follow_redirects: None,
            protocol: Protocol::Http,
            protocol_options: ProtocolOptions::default(),
            retry: None,
            body: String::new(),
            body_type: BodyType::None,
            graphql_variables: String::new(),
            auth_type: AuthType::None,
            bearer_token: String::new(),
            basic_user: String::new(),
            basic_pass: String::new(),
            api_key_name: String::new(),
            api_key_value: String::new(),
            api_key_location: ApiKeyLocation::Header,
            form_data_fields: Vec::new(),
            binary_file: BinaryFile::default(),
            cookie_string: String::new(),
            cookies: Vec::new(),
            jwt_secret: String::new(),
            jwt_subject: String::new(),
            jwt_algo: default_jwt_algo(),
            oauth2: OAuth2Auth::default(),
            digest: DigestAuth::default(),
            aws_sigv4: AwsSigV4Auth::default(),
            pre_request_script: String::new(),
            test_script: String::new(),
            checks: Checks::default(),
            examples: Vec::new(),
        }
    }
}

#[cfg(test)]
mod checks_serde_tests {
    use super::SavedRequest;
    use crate::checks::{Check, Op, Subject};
    use crate::domain::model::Request;

    #[test]
    fn a_request_without_checks_writes_no_checks_key() {
        let saved = SavedRequest::new_in("c".into(), "r".into());
        assert!(!serde_json::to_string(&saved).unwrap().contains("checks"));
        let request = Request::from(saved);
        assert!(!serde_json::to_string(&request).unwrap().contains("checks"));
    }

    #[test]
    fn checks_survive_both_shapes_and_old_files_load() {
        let mut saved = SavedRequest::new_in("c".into(), "r".into());
        saved.checks.rules = vec![Check::new(Subject::Status, Op::Equals, "200")];
        let text = serde_json::to_string(&saved).unwrap();
        assert!(text.contains("\"checks\""));
        let back: SavedRequest = serde_json::from_str(&text).unwrap();
        assert_eq!(back.checks, saved.checks);
        let request = Request::from(back);
        assert_eq!(request.checks, saved.checks);
        let via_request: SavedRequest =
            serde_json::from_str(&serde_json::to_string(&request).unwrap()).unwrap();
        assert_eq!(via_request.checks, saved.checks);

        let mut old: serde_json::Value =
            serde_json::to_value(SavedRequest::new_in("c".into(), "r".into())).unwrap();
        old.as_object_mut().unwrap().remove("checks");
        let loaded: SavedRequest = serde_json::from_value(old).unwrap();
        assert!(loaded.checks.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::is_valid_collection_id;

    #[test]
    fn collection_ids_are_safe_file_names() {
        assert!(is_valid_collection_id(
            "9e8d7c6b-5a4f-4e3d-8c2b-1a0f9e8d7c6b"
        ));
        assert!(is_valid_collection_id("col_storefront-2"));
        assert!(is_valid_collection_id(&"a".repeat(64)));
        for bad in [
            "",
            "../../x",
            "/etc/passwd",
            "a/b",
            "a\\b",
            "a.b",
            "con",
            "Nul",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!is_valid_collection_id(bad), "{bad:?}");
        }
    }
}
