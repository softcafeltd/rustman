//! Postman collections: import of the v2.0 and v2.1 formats, export as v2.1.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use rustman_core::domain::{
    collection::{Collection, SavedRequest},
    group::{ImportedCollection, ImportedGroup},
    model::{AuthKind, AuthSettings as RequestAuth},
    oauth2::{DEFAULT_HEADER_PREFIX, OAuth2Auth, OAuth2Grant},
    passthrough::Passthrough,
    request::{
        ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, FormFieldType, HttpMethod,
        KeyValue, reconcile_url_params,
    },
    variable::{Variable, VariableKind},
};
use rustman_core::example::{MAX_EXAMPLES_PER_REQUEST, SavedExample, push_example};
use rustman_core::script_chain::{Listen, event_script, events_json};
use rustman_core::text::is_json_document;

use super::{ExportOptions, ImportOutcome};

// ── The Postman format ────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct PostmanCollection {
    info: PostmanInfo,
    item: Vec<PostmanItem>,
    /// Inherited by every folder and request that doesn't set its own.
    auth: Option<PostmanAuth>,
    #[serde(default)]
    variable: Vec<PostmanVariable>,
    /// Everything else (`event`, `description`, ...), kept for export.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Deserialize)]
struct PostmanInfo {
    name: String,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// A collection variable.
#[derive(Deserialize)]
struct PostmanVariable {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    disabled: bool,
    #[serde(rename = "type", default)]
    kind: String,
    description: Option<Value>,
}

impl PostmanVariable {
    fn into_row(self) -> Variable {
        let value = match self.value {
            Value::Null => String::new(),
            Value::String(text) => text,
            other => other.to_string(),
        };
        Variable {
            key: self.key,
            value,
            enabled: !self.disabled,
            description: description_text(self.description.as_ref()),
            kind: VariableKind::from_postman(&self.kind),
            ..Variable::new_empty()
        }
    }
}

/// One entry of an `item` list. Postman tells a folder from a request only
/// by which field is present, so an entry is read loosely first and sorted
/// out in `TryFrom<RawItem>`. That way a broken entry is reported by name,
/// with the real reason, instead of as "did not match any variant".
///
/// Both payloads are boxed: each is hundreds of bytes, mostly unused `Option`s.
#[derive(Deserialize)]
#[serde(try_from = "RawItem")]
enum PostmanItem {
    Folder(Box<PostmanFolder>),
    Request(Box<PostmanRequestItem>),
}

#[derive(Deserialize)]
#[serde(expecting = "a Postman item (a request or a folder)")]
struct RawItem {
    #[serde(default)]
    name: String,
    item: Option<Vec<PostmanItem>>,
    /// Raw JSON, parsed in `try_from`, so its errors can name the item.
    request: Option<Value>,
    /// A folder's auth. A request's auth lives inside `request`.
    auth: Option<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

struct PostmanFolder {
    name: String,
    item: Vec<PostmanItem>,
    auth: Option<PostmanAuth>,
    extra: Map<String, Value>,
}

struct PostmanRequestItem {
    name: String,
    request: PostmanRequest,
    extra: Map<String, Value>,
}

/// Why an entry of an `item` list can't be imported. `serde_json` appends the
/// line and column of the entry.
#[derive(Debug)]
enum ItemError {
    /// No `request` and no `item`: neither a request nor a folder.
    Unrecognised { name: String },
    Request {
        name: String,
        reason: serde_json::Error,
    },
    FolderAuth {
        name: String,
        reason: serde_json::Error,
    },
}

impl std::fmt::Display for ItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unrecognised { name } => write!(
                f,
                "item \"{name}\" is neither a request nor a folder: it has no \"request\" or \"item\""
            ),
            Self::Request { name, reason } => write!(f, "request \"{name}\" is invalid: {reason}"),
            Self::FolderAuth { name, reason } => {
                write!(f, "folder \"{name}\" has invalid auth: {reason}")
            }
        }
    }
}

impl TryFrom<RawItem> for PostmanItem {
    type Error = ItemError;

    fn try_from(raw: RawItem) -> Result<Self, ItemError> {
        let RawItem {
            name,
            item,
            request,
            auth,
            extra,
        } = raw;
        if let Some(item) = item {
            let auth = auth
                .map(serde_json::from_value)
                .transpose()
                .map_err(|reason| ItemError::FolderAuth {
                    name: name.clone(),
                    reason,
                })?;
            return Ok(Self::Folder(Box::new(PostmanFolder {
                name,
                item,
                auth,
                extra,
            })));
        }
        let request = match request {
            // Both schema versions allow the short form `"request": "<url>"`.
            Some(Value::String(url)) => PostmanRequest::from_url(url),
            Some(value) => serde_json::from_value(value).map_err(|reason| ItemError::Request {
                name: name.clone(),
                reason,
            })?,
            None => return Err(ItemError::Unrecognised { name }),
        };
        Ok(Self::Request(Box::new(PostmanRequestItem {
            name,
            request,
            extra,
        })))
    }
}

#[derive(Deserialize, Default)]
struct PostmanRequest {
    method: Option<String>,
    url: Option<PostmanUrl>,
    header: Option<Vec<PostmanHeader>>,
    body: Option<PostmanBody>,
    auth: Option<PostmanAuth>,
    /// Everything else (`description`, `proxy`, ...), kept for export.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl PostmanRequest {
    /// The short form `"request": "<url>"`, which means a plain GET.
    fn from_url(url: String) -> Self {
        Self {
            url: Some(PostmanUrl::Raw(url)),
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PostmanUrl {
    Raw(String),
    Object(Box<PostmanUrlObject>),
}

#[derive(Deserialize)]
struct PostmanUrlObject {
    raw: Option<String>,
    protocol: Option<String>,
    /// Labels (`["api", "example", "com"]`) or the whole host as one string.
    host: Option<Value>,
    port: Option<String>,
    /// Segments, each a string or a `{"value": …}` object, or one string.
    path: Option<Value>,
    query: Option<Vec<PostmanParam>>,
    /// Values for the `:name` segments of the path.
    variable: Option<Vec<PostmanPathVariable>>,
}

#[derive(Deserialize)]
struct PostmanPathVariable {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    disabled: bool,
    description: Option<Value>,
}

impl PostmanPathVariable {
    fn to_row(&self) -> KeyValue {
        let value = match &self.value {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        key_value(&self.key, &value, self.disabled, self.description.as_ref())
    }
}

impl PostmanUrlObject {
    /// `raw`, or the URL rebuilt from its parts when a file leaves `raw` out.
    fn url(&self) -> String {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        let mut url = String::new();
        if let Some(protocol) = &self.protocol {
            url.push_str(protocol);
            url.push_str("://");
        }
        url.push_str(&joined(self.host.as_ref(), "."));
        if let Some(port) = &self.port {
            url.push(':');
            url.push_str(port);
        }
        let path = joined(self.path.as_ref(), "/");
        if !path.is_empty() {
            url.push('/');
            url.push_str(path.trim_start_matches('/'));
        }
        url
    }
}

/// A host or path given either as one string or as a list of parts.
fn joined(parts: Option<&Value>, separator: &str) -> String {
    let part = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    match parts {
        Some(Value::Array(parts)) => parts.iter().map(part).collect::<Vec<_>>().join(separator),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

#[derive(Deserialize)]
struct PostmanHeader {
    key: String,
    value: String,
    #[serde(default)]
    disabled: bool,
    description: Option<Value>,
}

/// A query param or an `urlencoded` body field.
#[derive(Deserialize)]
struct PostmanParam {
    key: String,
    value: Option<String>,
    #[serde(default)]
    disabled: bool,
    description: Option<Value>,
}

#[derive(Deserialize)]
struct PostmanBody {
    mode: Option<String>,
    raw: Option<String>,
    options: Option<PostmanBodyOptions>,
    formdata: Option<Vec<PostmanFormField>>,
    urlencoded: Option<Vec<PostmanParam>>,
    graphql: Option<PostmanGraphQl>,
    file: Option<PostmanBodyFile>,
}

/// A `file` body: the path of the file Postman sends as the whole body.
#[derive(Deserialize)]
struct PostmanBodyFile {
    src: Option<String>,
}

#[derive(Deserialize)]
struct PostmanBodyOptions {
    raw: Option<PostmanRawOptions>,
}

/// What a raw body's text is: `json`, `text`, `xml`, `html` or `javascript`.
#[derive(Deserialize)]
struct PostmanRawOptions {
    language: Option<String>,
}

/// Postman's GraphQL body: the query and its variables live side by side. Older
/// exports carry the variables as a JSON *string*, newer ones as an object, so
/// both shapes are accepted and normalised to text.
#[derive(Deserialize)]
struct PostmanGraphQl {
    query: Option<String>,
    variables: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostmanFormField {
    key: String,
    value: Option<String>,
    #[serde(rename = "type", default)]
    field_type: String,
    #[serde(default)]
    disabled: bool,
    /// A file field's path: one string, or a list when it holds several files.
    src: Option<Value>,
    content_type: Option<String>,
    description: Option<Value>,
}

impl PostmanFormField {
    /// The first file a file field names.
    fn file_name(&self) -> Option<String> {
        match self.src.as_ref()? {
            Value::String(path) => Some(path.clone()),
            Value::Array(paths) => paths.iter().find_map(Value::as_str).map(str::to_owned),
            _ => None,
        }
        .filter(|path| !path.is_empty())
    }
}

/// An `auth` block. Only the settings of schemes Rustman can send are read;
/// any other scheme is known by its `type` alone.
#[derive(Deserialize)]
struct PostmanAuth {
    #[serde(rename = "type")]
    kind: String,
    bearer: Option<AuthSettings>,
    basic: Option<AuthSettings>,
    apikey: Option<AuthSettings>,
    jwt: Option<AuthSettings>,
    oauth2: Option<AuthSettings>,
    digest: Option<AuthSettings>,
    awsv4: Option<AuthSettings>,
}

/// One scheme's settings: v2.1 writes a `[{"key", "value"}]` list, v2.0 a
/// plain object.
#[derive(Deserialize)]
#[serde(untagged)]
enum AuthSettings {
    List(Vec<AuthSetting>),
    Map(serde_json::Map<String, Value>),
}

#[derive(Deserialize)]
struct AuthSetting {
    key: String,
    #[serde(default)]
    value: Value,
}

impl AuthSettings {
    /// The setting `key` as text. Booleans and numbers (`isSecretBase64Encoded:
    /// false`) come back in their JSON spelling.
    fn get(&self, key: &str) -> Option<String> {
        let value = match self {
            Self::List(list) => list.iter().find(|s| s.key == key).map(|s| &s.value),
            Self::Map(map) => map.get(key),
        };
        match value? {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }
}

// ── Import ────────────────────────────────────────────────────────────────────

/// A v2.0 or v2.1 collection file, with warnings for what it held that
/// Rustman can't represent.
pub fn import(json: &str) -> Result<ImportOutcome, String> {
    let file: PostmanCollection =
        serde_json::from_str(json).map_err(|e| format!("Invalid Postman JSON: {e}"))?;
    let (collection, warnings) = convert(file);
    Ok(ImportOutcome {
        collections: vec![collection],
        warnings,
        spec: None,
    })
}

/// The collection a parsed file describes, plus warnings about what it
/// held that Rustman can't represent.
fn convert(file: PostmanCollection) -> (ImportedCollection, Vec<String>) {
    let mut collection = Collection::new(file.info.name);
    collection.variables = file
        .variable
        .into_iter()
        .map(PostmanVariable::into_row)
        .collect();
    let mut importer = Importer {
        collection_id: collection.id.clone(),
        warnings: Vec::new(),
        passthrough: Passthrough::default(),
    };
    collection.auth = importer
        .auth(file.auth.as_ref(), &collection.name)
        .unwrap_or_default();
    // Folders become groups, so the imported tree matches what the user sees
    // in Postman.
    let root = Parent { group_id: None };
    let (requests, groups) = importer.items(root, &file.item);
    let mut passthrough = importer.passthrough;
    passthrough.info = file.info.extra;
    passthrough.info.remove("_postman_id");
    passthrough.info.remove("schema");
    passthrough.root = file.extra;
    let mut warnings = importer.warnings;
    warnings.extend(kept_but_unused(&passthrough));
    collection.passthrough = passthrough;
    let converted = ImportedCollection {
        collection,
        requests,
        groups,
        flows: Vec::new(),
    };
    (converted, warnings)
}

/// Moves a request's pre-request and test scripts out of its kept fields
/// into the request's own script fields, where they are edited and run.
/// Events of other kinds, and disabled ones, stay kept.
fn take_request_scripts(kept: &mut Map<String, Value>, req: &mut SavedRequest) {
    let Some(events) = kept.get("event").cloned() else {
        return;
    };
    if let Some(source) = event_script(&events, Listen::PreRequest) {
        req.pre_request_script = source;
    }
    if let Some(source) = event_script(&events, Listen::Test) {
        req.test_script = source;
    }
    let left: Vec<Value> = events
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| !is_enabled_script_event(event))
        .cloned()
        .collect();
    if left.is_empty() {
        kept.remove("event");
    } else {
        kept.insert("event".to_owned(), Value::Array(left));
    }
}

fn example_from_postman(entry: &Value) -> Option<SavedExample> {
    let entry = entry.as_object()?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
    let status = entry
        .get("code")
        .and_then(Value::as_u64)
        .and_then(|code| u16::try_from(code).ok())?;
    let headers: Vec<(String, String)> = entry
        .get("header")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|header| {
            let key = header.get("key")?.as_str()?;
            let value = header
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some((key.to_owned(), value.to_owned()))
        })
        .collect();
    let name = match text("name") {
        "" => "Example",
        name => name,
    };
    SavedExample::from_parts(name, status, text("status"), &headers, text("body"), 0).ok()
}

fn examples_json(examples: &[SavedExample]) -> Value {
    Value::Array(
        examples
            .iter()
            .map(|example| {
                json!({
                    "name": example.name,
                    "status": example.status_text,
                    "code": example.status,
                    "header": example
                        .headers
                        .iter()
                        .map(|(key, value)| json!({ "key": key, "value": value }))
                        .collect::<Vec<_>>(),
                    "body": example.body,
                })
            })
            .collect(),
    )
}

fn is_enabled_script_event(event: &Value) -> bool {
    matches!(
        event.get("listen").and_then(Value::as_str),
        Some("prerequest" | "test")
    ) && event.get("disabled").and_then(Value::as_bool) != Some(true)
}

/// A warning for what the file holds that is kept for export but that
/// Rustman does not act on: variables set on a folder or request.
fn kept_but_unused(passthrough: &Passthrough) -> Option<String> {
    let scoped_variables = passthrough
        .items
        .values()
        .filter(|entry| entry.contains_key("variable"))
        .count();
    let mut parts = Vec::new();
    if scoped_variables > 0 {
        parts.push(format!(
            "variables on {scoped_variables} folder(s) or request(s), which are not applied"
        ));
    }
    (!parts.is_empty()).then(|| format!("Kept for export: {}", parts.join("; ")))
}

/// One import run: the collection every request belongs to, at any depth,
/// and the warnings collected on the way.
struct Importer {
    collection_id: String,
    warnings: Vec<String>,
    passthrough: Passthrough,
}

/// Where converted items attach.
#[derive(Clone, Copy)]
struct Parent<'a> {
    /// The enclosing folder's group id; `None` at the collection root.
    group_id: Option<&'a str>,
}

impl Importer {
    /// One `item` list as (requests, folders). Both share one ordering
    /// sequence, as they do in Postman.
    fn items(
        &mut self,
        parent: Parent<'_>,
        items: &[PostmanItem],
    ) -> (Vec<SavedRequest>, Vec<ImportedGroup>) {
        let mut requests = Vec::new();
        let mut groups = Vec::new();
        for (order, item) in (0_i64..).zip(items) {
            match item {
                PostmanItem::Request(item) => requests.push(self.request(parent, item, order)),
                PostmanItem::Folder(folder) => groups.push(self.folder(parent, folder, order)),
            }
        }
        (requests, groups)
    }

    fn folder(
        &mut self,
        parent: Parent<'_>,
        folder: &PostmanFolder,
        sort_order: i64,
    ) -> ImportedGroup {
        let id = uuid::Uuid::new_v4().to_string();
        if !folder.extra.is_empty() {
            self.passthrough
                .items
                .insert(id.clone(), folder.extra.clone());
        }
        let auth = self
            .auth(folder.auth.as_ref(), &folder.name)
            .unwrap_or_else(RequestAuth::inheriting);
        let inside = Parent {
            group_id: Some(&id),
        };
        let (requests, groups) = self.items(inside, &folder.item);
        ImportedGroup {
            parent_id: parent.group_id.unwrap_or(&self.collection_id).to_owned(),
            parent_is_collection: parent.group_id.is_none(),
            name: folder.name.clone(),
            sort_order,
            auth,
            requests,
            groups,
            id,
        }
    }

    fn request(
        &mut self,
        parent: Parent<'_>,
        item: &PostmanRequestItem,
        sort_order: i64,
    ) -> SavedRequest {
        let r = &item.request;
        // The group id is what places the request inside its folder: the
        // tree is rebuilt from it after the import is saved.
        let mut req = SavedRequest::new_in_group(
            self.collection_id.clone(),
            parent.group_id.map(str::to_owned),
            item.name.clone(),
            sort_order,
        );
        req.method = match r.method.as_deref().map(str::parse) {
            None => HttpMethod::Get,
            Some(Ok(method)) => method,
            Some(Err(_)) => {
                self.warnings.push(format!(
                    "\"{}\" uses {}, which Rustman can't send, so it was imported as GET",
                    item.name,
                    r.method.as_deref().unwrap_or_default()
                ));
                HttpMethod::Get
            }
        };
        (req.url, req.params, req.path_variables) = url_and_params(r.url.as_ref());
        req.headers = r
            .header
            .iter()
            .flatten()
            .map(|h| key_value(&h.key, &h.value, h.disabled, h.description.as_ref()))
            .collect();
        ImportedBody::from_postman(r.body.as_ref()).apply_to(&mut req);
        if req.body_type == BodyType::Binary {
            self.warnings.push(format!(
                "\"{}\" sends a file as its body; pick the file again before sending",
                item.name
            ));
        }
        match self.auth(r.auth.as_ref(), &item.name) {
            Some(auth) => req.apply_auth(auth),
            None => req.auth_type = AuthType::Inherit,
        }
        let mut kept = item.extra.clone();
        take_follow_redirects(&mut kept, &mut req);
        take_request_scripts(&mut kept, &mut req);
        self.take_examples(&mut kept, &mut req);
        if !r.extra.is_empty() {
            kept.insert("request".to_owned(), Value::Object(r.extra.clone()));
        }
        if !kept.is_empty() {
            self.passthrough.items.insert(req.id.clone(), kept);
        }
        req
    }

    fn take_examples(&mut self, kept: &mut Map<String, Value>, req: &mut SavedRequest) {
        let Some(Value::Array(entries)) = kept.remove("response") else {
            return;
        };
        let mut skipped = 0;
        for entry in &entries {
            let kept_example = example_from_postman(entry)
                .is_some_and(|example| push_example(&mut req.examples, example).is_ok());
            if !kept_example {
                skipped += 1;
            }
        }
        if skipped > 0 {
            self.warnings.push(format!(
                "\"{}\": {skipped} saved response(s) were skipped (too large, malformed or over the limit of {MAX_EXAMPLES_PER_REQUEST})",
                req.name
            ));
        }
    }

    /// The auth `item` sets itself, or `None` when it inherits its parent's:
    /// both a missing block and `inherit` mean that in Postman.
    fn auth(&mut self, own: Option<&PostmanAuth>, item: &str) -> Option<RequestAuth> {
        let own = own.filter(|a| a.kind != "inherit")?;
        let Some(parsed) = ParsedAuth::from_postman(own) else {
            self.warnings.push(format!(
                "\"{item}\" uses {} auth, which Rustman can't send, so it was imported without auth",
                own.kind
            ));
            return Some(RequestAuth::default());
        };
        if let Some(note) = parsed.note {
            self.warnings.push(format!("\"{item}\" {note}"));
        }
        Some(parsed.auth)
    }
}

/// The URL, its params table and its path variables. A query given as
/// `url.query` moves into the table and out of the URL, so it isn't sent twice.
fn url_and_params(url: Option<&PostmanUrl>) -> (String, Vec<KeyValue>, Vec<KeyValue>) {
    let object = match url {
        None => return (String::new(), Vec::new(), Vec::new()),
        Some(PostmanUrl::Raw(raw)) => return (raw.clone(), Vec::new(), Vec::new()),
        Some(PostmanUrl::Object(object)) => object,
    };
    let raw = object.url();
    let params: Vec<KeyValue> = object
        .query
        .iter()
        .flatten()
        .map(|p| {
            key_value(
                &p.key,
                p.value.as_deref().unwrap_or_default(),
                p.disabled,
                p.description.as_ref(),
            )
        })
        .collect();
    let url = match raw.find('?') {
        Some(i) if !params.is_empty() => raw[..i].to_owned(),
        _ => raw,
    };
    let path_variables = object
        .variable
        .iter()
        .flatten()
        .filter(|v| !v.key.is_empty())
        .map(PostmanPathVariable::to_row)
        .collect();
    (url, params, path_variables)
}

/// A row's description: Postman writes it as text or as `{"content": …, "type": …}`.
fn description_text(description: Option<&Value>) -> String {
    match description {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(object)) => object
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    }
}

fn key_value(key: &str, value: &str, disabled: bool, description: Option<&Value>) -> KeyValue {
    KeyValue {
        id: uuid::Uuid::new_v4().to_string(),
        key: key.to_owned(),
        value: value.to_owned(),
        enabled: !disabled,
        description: description_text(description),
    }
}

fn form_field(
    key: &str,
    value: Option<&str>,
    disabled: bool,
    description: Option<&Value>,
) -> FormField {
    FormField {
        id: uuid::Uuid::new_v4().to_string(),
        key: key.to_owned(),
        value: value.unwrap_or_default().to_owned(),
        field_type: FormFieldType::Text,
        enabled: !disabled,
        file_name: None,
        file_data: None,
        mime_type: None,
        description: description_text(description),
    }
}

/// A `formdata` row. A file field keeps the path it named as its file name;
/// its content isn't read, so it has to be picked again before sending.
fn formdata_field(f: &PostmanFormField) -> FormField {
    let file = f.field_type == "file";
    FormField {
        field_type: if file {
            FormFieldType::File
        } else {
            FormFieldType::Text
        },
        file_name: if file { f.file_name() } else { None },
        mime_type: f.content_type.clone(),
        ..form_field(
            &f.key,
            f.value.as_deref(),
            f.disabled,
            f.description.as_ref(),
        )
    }
}

/// The body fields of a `SavedRequest`, as one Postman body fills them.
struct ImportedBody {
    body_type: BodyType,
    text: String,
    graphql_variables: String,
    form_fields: Vec<FormField>,
    binary_file: BinaryFile,
}

impl ImportedBody {
    fn new(body_type: BodyType, text: String) -> Self {
        Self {
            body_type,
            text,
            graphql_variables: String::new(),
            form_fields: Vec::new(),
            binary_file: BinaryFile::default(),
        }
    }

    fn form(body_type: BodyType, form_fields: Vec<FormField>) -> Self {
        Self {
            form_fields,
            ..Self::new(body_type, String::new())
        }
    }

    fn from_postman(body: Option<&PostmanBody>) -> Self {
        let Some(body) = body else {
            return Self::new(BodyType::None, String::new());
        };
        match body.mode.as_deref() {
            Some("raw") => {
                let text = body.raw.clone().unwrap_or_default();
                let language = body
                    .options
                    .as_ref()
                    .and_then(|o| o.raw.as_ref())
                    .and_then(|r| r.language.as_deref());
                Self::new(raw_body_type(language, &text), text)
            }
            Some("graphql") => Self::graphql(body.graphql.as_ref()),
            Some("formdata") => Self::form(
                BodyType::Multipart,
                body.formdata.iter().flatten().map(formdata_field).collect(),
            ),
            Some("file") => Self {
                binary_file: BinaryFile {
                    file_name: body
                        .file
                        .as_ref()
                        .and_then(|f| f.src.clone())
                        .filter(|src| !src.is_empty()),
                    ..BinaryFile::default()
                },
                ..Self::new(BodyType::Binary, String::new())
            },
            Some("urlencoded") => Self::form(
                BodyType::UrlEncoded,
                body.urlencoded
                    .iter()
                    .flatten()
                    .map(|p| {
                        form_field(
                            &p.key,
                            p.value.as_deref(),
                            p.disabled,
                            p.description.as_ref(),
                        )
                    })
                    .collect(),
            ),
            _ => Self::new(BodyType::None, String::new()),
        }
    }

    fn graphql(graphql: Option<&PostmanGraphQl>) -> Self {
        let query = graphql.and_then(|g| g.query.clone()).unwrap_or_default();
        let graphql_variables = match graphql.and_then(|g| g.variables.as_ref()) {
            // Postman stores variables as a string in its own exports
            // and as an object in newer ones; both become editor text.
            Some(Value::String(text)) => text.clone(),
            Some(object @ Value::Object(_)) => {
                serde_json::to_string_pretty(object).expect("a JSON value always serializes")
            }
            _ => String::new(),
        };
        Self {
            graphql_variables,
            ..Self::new(BodyType::GraphQL, query)
        }
    }

    fn apply_to(self, req: &mut SavedRequest) {
        req.body_type = self.body_type;
        req.body = self.text;
        req.graphql_variables = self.graphql_variables;
        req.form_data_fields = self.form_fields;
        req.binary_file = self.binary_file;
    }
}

/// A raw body's type from Postman's `language`. Older exports have no
/// language, so then the text itself decides between JSON and text.
fn raw_body_type(language: Option<&str>, text: &str) -> BodyType {
    match language {
        Some("json") => BodyType::Json,
        Some("xml") => BodyType::Xml,
        Some("html") => BodyType::Html,
        Some("javascript") => BodyType::JavaScript,
        Some(_) => BodyType::Text,
        None if is_json_document(text) => BodyType::Json,
        None => BodyType::Text,
    }
}

/// An auth block read as Rustman's settings, with a note for what Rustman
/// could not keep of it.
struct ParsedAuth {
    auth: RequestAuth,
    note: Option<String>,
}

impl ParsedAuth {
    fn new(auth: RequestAuth) -> Self {
        Self { auth, note: None }
    }

    /// `auth` as Rustman sends it, or `None` for a scheme it can't send
    /// (hawk, ntlm, …).
    fn from_postman(auth: &PostmanAuth) -> Option<Self> {
        let setting = |settings: &Option<AuthSettings>, key: &str| {
            settings
                .as_ref()
                .and_then(|s| s.get(key))
                .unwrap_or_default()
        };
        let mut settings = RequestAuth::default();
        match auth.kind.as_str() {
            "noauth" => {}
            "bearer" => {
                settings.active = AuthKind::Bearer;
                settings.bearer.token = setting(&auth.bearer, "token");
            }
            "basic" => {
                settings.active = AuthKind::Basic;
                settings.basic.user = setting(&auth.basic, "username");
                settings.basic.pass = setting(&auth.basic, "password");
            }
            "apikey" => {
                settings.active = AuthKind::ApiKey;
                settings.api_key.name = setting(&auth.apikey, "key");
                settings.api_key.value = setting(&auth.apikey, "value");
                settings.api_key.location = if setting(&auth.apikey, "in") == "query" {
                    ApiKeyLocation::Query
                } else {
                    ApiKeyLocation::Header
                };
            }
            "digest" => {
                settings.active = AuthKind::Digest;
                settings.digest.user = setting(&auth.digest, "username");
                settings.digest.pass = setting(&auth.digest, "password");
            }
            "awsv4" => {
                settings.active = AuthKind::AwsSigV4;
                settings.aws_sigv4.access_key = setting(&auth.awsv4, "accessKey");
                settings.aws_sigv4.secret_key = setting(&auth.awsv4, "secretKey");
                settings.aws_sigv4.session_token = setting(&auth.awsv4, "sessionToken");
                settings.aws_sigv4.region = setting(&auth.awsv4, "region");
                settings.aws_sigv4.service = setting(&auth.awsv4, "service");
            }
            "jwt" => return jwt_from_postman(auth.jwt.as_ref()).map(Self::new),
            "oauth2" => return oauth2_from_postman(auth.oauth2.as_ref()),
            _ => return None,
        }
        Some(Self::new(settings))
    }
}

/// Postman's OAuth 2.0 scheme. Rustman sends the access token in a header
/// and can fetch one with the client credentials or password grant; a token
/// sent in the query, or a grant needing a browser, is not representable.
fn oauth2_from_postman(settings: Option<&AuthSettings>) -> Option<ParsedAuth> {
    let setting = |key: &str| settings.and_then(|s| s.get(key)).unwrap_or_default();
    if setting("addTokenTo") == "queryParams" {
        return None;
    }
    let grant_type = setting("grant_type");
    let (grant, note) = match grant_type.as_str() {
        "client_credentials" => (OAuth2Grant::ClientCredentials, None),
        "password_credentials" | "password" => (OAuth2Grant::Password, None),
        "" => (OAuth2Grant::Manual, None),
        other => (
            OAuth2Grant::Manual,
            Some(format!(
                "uses the {other} OAuth 2.0 grant, which Rustman can't run, so only its access token was kept"
            )),
        ),
    };
    let header_prefix = match settings.and_then(|s| s.get("headerPrefix")) {
        Some(prefix) => prefix,
        None => DEFAULT_HEADER_PREFIX.to_owned(),
    };
    let mut auth = RequestAuth {
        active: AuthKind::OAuth2,
        ..RequestAuth::default()
    };
    auth.oauth2 = OAuth2Auth {
        grant,
        access_token: setting("accessToken"),
        header_prefix,
        token_url: setting("accessTokenUrl"),
        client_id: setting("clientId"),
        client_secret: setting("clientSecret"),
        scope: setting("scope"),
        username: setting("username"),
        password: setting("password"),
    };
    Some(ParsedAuth { auth, note })
}

/// Postman's "JWT Bearer" scheme, when it is in the one shape Rustman signs:
/// HS256 with a plain-text secret, sent as `Authorization: Bearer`, with no
/// extra JWT headers and no claim besides `sub`. (`iat` and `exp` may be
/// there too: Rustman sets those itself when it sends.)
fn jwt_from_postman(settings: Option<&AuthSettings>) -> Option<RequestAuth> {
    let setting = |key: &str, default: &str| {
        settings
            .and_then(|s| s.get(key))
            .unwrap_or_else(|| default.to_owned())
    };
    let signs_like_rustman = setting("algorithm", "HS256") == "HS256"
        && setting("isSecretBase64Encoded", "false") == "false"
        && setting("addTokenTo", "header") == "header"
        && setting("headerPrefix", "Bearer") == "Bearer"
        && json_object(&setting("header", ""))?.is_empty();
    if !signs_like_rustman {
        return None;
    }
    let claims = json_object(&setting("payload", ""))?;
    if claims
        .keys()
        .any(|claim| !matches!(claim.as_str(), "sub" | "iat" | "exp"))
    {
        return None;
    }
    let subject = match claims.get("sub") {
        None => String::new(),
        Some(Value::String(subject)) => subject.clone(),
        Some(_) => return None,
    };
    let mut auth = RequestAuth {
        active: AuthKind::Jwt,
        ..RequestAuth::default()
    };
    auth.jwt.secret = setting("secret", "");
    auth.jwt.subject = subject;
    Some(auth)
}

/// `text` as a JSON object; blank text is an empty one.
fn json_object(text: &str) -> Option<serde_json::Map<String, Value>> {
    if text.trim().is_empty() {
        return Some(serde_json::Map::new());
    }
    serde_json::from_str(text).ok()
}

// ── Export ────────────────────────────────────────────────────────────────────

/// The collection as a Postman v2.1 file.
pub fn export(imported: &ImportedCollection, options: ExportOptions) -> String {
    let imported = options.apply(imported);
    let collection = &imported.collection;
    let passthrough = &collection.passthrough;

    let mut info = Map::new();
    info.insert("_postman_id".to_owned(), json!(collection.id));
    info.insert("name".to_owned(), json!(collection.name));
    info.insert(
        "schema".to_owned(),
        json!("https://schema.getpostman.com/json/collection/v2.1.0/collection.json"),
    );
    add_missing(&mut info, &passthrough.info);

    let mut root = Map::new();
    root.insert("info".to_owned(), Value::Object(info));
    root.insert(
        "item".to_owned(),
        Value::Array(export_items(
            &imported.groups,
            &imported.requests,
            passthrough,
        )),
    );
    if !matches!(collection.auth.active, AuthKind::None | AuthKind::Inherit) {
        root.insert("auth".to_owned(), export_auth(&collection.auth));
    }
    if !collection.variables.is_empty() {
        root.insert(
            "variable".to_owned(),
            Value::Array(export_variables(&collection.variables)),
        );
    }
    add_missing(&mut root, &passthrough.root);

    serde_json::to_string_pretty(&Value::Object(root)).expect("a JSON value always serializes")
}

/// Copies the entries of `extra` that `target` doesn't have, so what
/// Rustman writes itself is never overridden by what was kept.
fn add_missing(target: &mut Map<String, Value>, extra: &Map<String, Value>) {
    for (key, value) in extra {
        if !target.contains_key(key) {
            target.insert(key.clone(), value.clone());
        }
    }
}

fn add_description(row: &mut Map<String, Value>, description: &str) {
    if !description.is_empty() {
        row.insert("description".to_owned(), json!(description));
    }
}

fn key_value_json(row: &KeyValue) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("key".to_owned(), json!(row.key));
    object.insert("value".to_owned(), json!(row.value));
    object.insert("disabled".to_owned(), json!(!row.enabled));
    add_description(&mut object, &row.description);
    object
}

fn form_field_json(field: &FormField) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("key".to_owned(), json!(field.key));
    object.insert("value".to_owned(), json!(field.value));
    object.insert("disabled".to_owned(), json!(!field.enabled));
    add_description(&mut object, &field.description);
    object
}

fn export_variables(variables: &[Variable]) -> Vec<Value> {
    variables
        .iter()
        .map(|row| {
            let mut variable = Map::new();
            variable.insert("key".to_owned(), json!(row.key));
            variable.insert("value".to_owned(), json!(row.value));
            if row.kind != VariableKind::Default {
                variable.insert("type".to_owned(), json!(row.kind.postman_type()));
            }
            if !row.enabled {
                variable.insert("disabled".to_owned(), json!(true));
            }
            add_description(&mut variable, &row.description);
            Value::Object(variable)
        })
        .collect()
}

/// One parent's children as a Postman `item` list: folders first, then
/// requests, in the order the sidebar shows them.
fn export_items(
    groups: &[ImportedGroup],
    requests: &[SavedRequest],
    passthrough: &Passthrough,
) -> Vec<Value> {
    groups
        .iter()
        .map(|group| export_group(group, passthrough))
        .chain(requests.iter().map(|req| export_request(req, passthrough)))
        .collect()
}

fn export_group(group: &ImportedGroup, passthrough: &Passthrough) -> Value {
    let mut item = Map::new();
    item.insert("name".to_owned(), json!(group.name));
    item.insert(
        "item".to_owned(),
        Value::Array(export_items(&group.groups, &group.requests, passthrough)),
    );
    if group.auth.active != AuthKind::Inherit {
        item.insert("auth".to_owned(), export_auth(&group.auth));
    }
    if let Some(kept) = passthrough.item(&group.id) {
        add_missing(&mut item, kept);
    }
    Value::Object(item)
}

/// Moves `protocolProfileBehavior.followRedirects` into the request; the
/// rest of the behaviour object stays kept for export.
fn take_follow_redirects(kept: &mut Map<String, Value>, req: &mut SavedRequest) {
    let Some(Value::Object(behavior)) = kept.get_mut("protocolProfileBehavior") else {
        return;
    };
    let Some(follow) = behavior.get("followRedirects").and_then(Value::as_bool) else {
        return;
    };
    behavior.remove("followRedirects");
    req.follow_redirects = Some(follow);
    if behavior.is_empty() {
        kept.remove("protocolProfileBehavior");
    }
}

fn export_request(req: &SavedRequest, passthrough: &Passthrough) -> Value {
    let kept = passthrough.item(&req.id);
    let mut item = Map::new();
    item.insert("name".to_owned(), json!(req.name));
    let mut request = match request_object(req) {
        Value::Object(request) => request,
        _ => Map::new(),
    };
    if let Some(Value::Object(kept_request)) = kept.and_then(|k| k.get("request")) {
        add_missing(&mut request, kept_request);
    }
    item.insert("request".to_owned(), Value::Object(request));
    let test_script = if req.checks.is_empty() {
        req.test_script.clone()
    } else {
        let generated = rustman_core::checks::script_export(&req.checks);
        if req.test_script.trim().is_empty() {
            generated
        } else {
            format!(
                "{}
{generated}",
                req.test_script
            )
        }
    };
    let mut events = events_json(&req.pre_request_script, &test_script);
    if let Some(Value::Array(left)) = kept.and_then(|k| k.get("event")) {
        events.extend(left.iter().cloned());
    }
    if !events.is_empty() {
        item.insert("event".to_owned(), Value::Array(events));
    }
    if !req.examples.is_empty() {
        item.insert("response".to_owned(), examples_json(&req.examples));
    }
    if let Some(follow) = req.follow_redirects {
        let mut behavior = match kept.and_then(|k| k.get("protocolProfileBehavior")) {
            Some(Value::Object(kept_behavior)) => kept_behavior.clone(),
            _ => Map::new(),
        };
        behavior.insert("followRedirects".to_owned(), json!(follow));
        item.insert(
            "protocolProfileBehavior".to_owned(),
            Value::Object(behavior),
        );
    }
    if let Some(kept) = kept {
        for (key, value) in kept.iter().filter(|(key, _)| key.as_str() != "request") {
            if !item.contains_key(key) {
                item.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(item)
}

fn request_object(req: &SavedRequest) -> Value {
    let mut headers: Vec<Value> = req
        .headers
        .iter()
        .map(|h| Value::Object(key_value_json(h)))
        .collect();
    if req.auth_type == AuthType::Cookie && !req.cookie_string.is_empty() {
        // Postman has no cookie auth. The header is what Rustman sends for
        // it, so the exported request still carries the session.
        headers.push(json!({ "key": "Cookie", "value": req.cookie_string, "disabled": false }));
    }

    let mut request = Map::new();
    if req.auth_type != AuthType::Inherit {
        request.insert("auth".to_owned(), export_auth(&req.auth_settings()));
    }
    request.insert("method".to_owned(), json!(req.method.as_str()));
    request.insert("header".to_owned(), Value::Array(headers));
    request.insert("url".to_owned(), export_url(req));
    request.insert("body".to_owned(), export_body(req));
    Value::Object(request)
}

/// `url.raw` holds only the enabled params, so the `query` list is where a
/// disabled one survives the trip.
fn export_url(req: &SavedRequest) -> Value {
    let (raw, params) = reconcile_url_params(&req.url, &req.params);
    let query: Vec<Value> = params
        .iter()
        .map(|p| Value::Object(key_value_json(p)))
        .collect();
    let mut url = Map::new();
    url.insert("raw".to_owned(), json!(raw));
    if !query.is_empty() {
        url.insert("query".to_owned(), Value::Array(query));
    }
    if !req.path_variables.is_empty() {
        let variables = req
            .path_variables
            .iter()
            .map(|v| {
                let mut row = Map::new();
                row.insert("key".to_owned(), json!(v.key));
                row.insert("value".to_owned(), json!(v.value));
                if !v.enabled {
                    row.insert("disabled".to_owned(), json!(true));
                }
                add_description(&mut row, &v.description);
                Value::Object(row)
            })
            .collect();
        url.insert("variable".to_owned(), Value::Array(variables));
    }
    Value::Object(url)
}

fn export_body(req: &SavedRequest) -> Value {
    match req.body_type {
        BodyType::Json => raw_body(&req.body, "json"),
        BodyType::Text => raw_body(&req.body, "text"),
        BodyType::Xml => raw_body(&req.body, "xml"),
        BodyType::Html => raw_body(&req.body, "html"),
        BodyType::JavaScript => raw_body(&req.body, "javascript"),
        BodyType::UrlEncoded => export_urlencoded(&req.form_data_fields),
        BodyType::Multipart => export_form(&req.form_data_fields),
        BodyType::FormData => match req.body_type.clone().resolve_legacy(&req.form_data_fields) {
            BodyType::UrlEncoded => export_urlencoded(&req.form_data_fields),
            _ => export_form(&req.form_data_fields),
        },
        BodyType::Binary => {
            let mut file = Map::new();
            if let Some(name) = &req.binary_file.file_name {
                file.insert("src".to_owned(), json!(name));
            }
            json!({ "mode": "file", "file": file })
        }
        BodyType::GraphQL => json!({
            "mode": "graphql",
            "graphql": {
                "query": req.body,
                "variables": req.graphql_variables,
            },
        }),
        BodyType::None => json!({ "mode": "none" }),
    }
}

fn raw_body(text: &str, language: &str) -> Value {
    json!({
        "mode": "raw",
        "raw": text,
        "options": { "raw": { "language": language } },
    })
}

/// URL-encoded rows. File fields have no place in `urlencoded` and are
/// never sent with it, so they are left out.
fn export_urlencoded(fields: &[FormField]) -> Value {
    let rows: Vec<Value> = fields
        .iter()
        .filter(|f| f.field_type == FormFieldType::Text)
        .map(|f| Value::Object(form_field_json(f)))
        .collect();
    json!({ "mode": "urlencoded", "urlencoded": rows })
}

fn export_form(fields: &[FormField]) -> Value {
    let rows: Vec<Value> = fields
        .iter()
        .map(|f| {
            let field_type = match f.field_type {
                FormFieldType::File => "file",
                FormFieldType::Text => "text",
            };
            let mut row = form_field_json(f);
            row.insert("type".to_owned(), json!(field_type));
            if f.field_type == FormFieldType::File
                && let Some(name) = &f.file_name
            {
                row.insert("src".to_owned(), json!(name));
            }
            if let Some(mime) = &f.mime_type {
                row.insert("contentType".to_owned(), json!(mime));
            }
            Value::Object(row)
        })
        .collect();
    json!({ "mode": "formdata", "formdata": rows })
}

/// `auth` as a Postman `auth` block. An item that inherits has no block at
/// all, so callers write one only for settings that don't inherit.
fn export_auth(auth: &RequestAuth) -> Value {
    let setting = |key: &str, value: &str| json!({ "key": key, "value": value, "type": "string" });
    match auth.active {
        // Cookie auth travels as a header; see `request_object`.
        AuthKind::None | AuthKind::Cookie | AuthKind::Inherit => json!({ "type": "noauth" }),
        AuthKind::Bearer => json!({
            "type": "bearer",
            "bearer": [setting("token", &auth.bearer.token)],
        }),
        AuthKind::Basic => json!({
            "type": "basic",
            "basic": [
                setting("username", &auth.basic.user),
                setting("password", &auth.basic.pass),
            ],
        }),
        AuthKind::ApiKey => json!({
            "type": "apikey",
            "apikey": [
                setting("key", &auth.api_key.name),
                setting("value", &auth.api_key.value),
                setting("in", auth.api_key.location.as_str()),
            ],
        }),
        AuthKind::Digest => json!({
            "type": "digest",
            "digest": [
                setting("username", &auth.digest.user),
                setting("password", &auth.digest.pass),
            ],
        }),
        AuthKind::AwsSigV4 => json!({
            "type": "awsv4",
            "awsv4": [
                setting("accessKey", &auth.aws_sigv4.access_key),
                setting("secretKey", &auth.aws_sigv4.secret_key),
                setting("sessionToken", &auth.aws_sigv4.session_token),
                setting("region", &auth.aws_sigv4.region),
                setting("service", &auth.aws_sigv4.service),
            ],
        }),
        AuthKind::Jwt => json!({
            "type": "jwt",
            "jwt": [
                setting("algorithm", "HS256"),
                setting("secret", &auth.jwt.secret),
                { "key": "isSecretBase64Encoded", "value": false, "type": "boolean" },
                setting("payload", &json!({ "sub": auth.jwt.subject }).to_string()),
                setting("addTokenTo", "header"),
                setting("headerPrefix", "Bearer"),
            ],
        }),
        AuthKind::OAuth2 => {
            let oauth2 = &auth.oauth2;
            let mut settings = vec![
                setting("accessToken", &oauth2.access_token),
                setting("headerPrefix", &oauth2.header_prefix),
                setting("addTokenTo", "header"),
            ];
            let grant = match oauth2.grant {
                OAuth2Grant::Manual => None,
                OAuth2Grant::ClientCredentials => Some("client_credentials"),
                OAuth2Grant::Password => Some("password_credentials"),
            };
            if let Some(grant) = grant {
                settings.push(setting("grant_type", grant));
                settings.push(setting("accessTokenUrl", &oauth2.token_url));
                settings.push(setting("clientId", &oauth2.client_id));
                settings.push(setting("clientSecret", &oauth2.client_secret));
                settings.push(setting("scope", &oauth2.scope));
            }
            if oauth2.grant == OAuth2Grant::Password {
                settings.push(setting("username", &oauth2.username));
                settings.push(setting("password", &oauth2.password));
            }
            json!({ "type": "oauth2", "oauth2": settings })
        }
    }
}

#[cfg(test)]
mod import_export_tests {
    use super::*;
    use rustman_core::domain::group::{Group, inherited_auth};
    use rustman_testkit::{blank_request, form_fields, request_variants, sample_collection};

    /// Round trips compare every field, credentials included.
    const WITH_SECRETS: ExportOptions = ExportOptions {
        include_secrets: true,
    };

    fn fixture(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn import_one(text: &str) -> ImportedCollection {
        let mut collections = import(text).expect("imports").collections;
        assert_eq!(collections.len(), 1);
        collections.remove(0)
    }

    fn storefront() -> ImportedCollection {
        import_one(&fixture("postman-v2.1-storefront.json"))
    }

    fn group<'a>(groups: &'a [ImportedGroup], name: &str) -> &'a ImportedGroup {
        groups
            .iter()
            .find(|g| g.name == name)
            .unwrap_or_else(|| panic!("no folder {name}"))
    }

    fn request<'a>(ic: &'a ImportedCollection, name: &str) -> &'a SavedRequest {
        ic.all_requests()
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no request {name}"))
    }

    fn names(requests: &[SavedRequest]) -> Vec<(&str, i64)> {
        requests
            .iter()
            .map(|r| (r.name.as_str(), r.sort_order))
            .collect()
    }

    fn kvs(rows: &[KeyValue]) -> Vec<(&str, &str, bool)> {
        rows.iter()
            .map(|r| (r.key.as_str(), r.value.as_str(), r.enabled))
            .collect()
    }

    /// The URL and params a tab shows once it opens `r`. The import moves a
    /// query into the params table, so this is how two requests compare.
    fn as_opened(r: &SavedRequest) -> (String, Vec<(String, String, bool)>) {
        let (url, params) = reconcile_url_params(&r.url, &r.params);
        let params = params
            .into_iter()
            .map(|p| (p.key, p.value, p.enabled))
            .collect();
        (url, params)
    }

    fn form_rows(r: &SavedRequest) -> Vec<(String, String, FormFieldType, bool)> {
        r.form_data_fields
            .iter()
            .map(|f| {
                (
                    f.key.clone(),
                    f.value.clone(),
                    f.field_type.clone(),
                    f.enabled,
                )
            })
            .collect()
    }

    /// A collection holding only `req`.
    fn collection_of(req: SavedRequest) -> ImportedCollection {
        ImportedCollection {
            collection: sample_collection().collection,
            requests: vec![req],
            groups: Vec::new(),
            flows: Vec::new(),
        }
    }

    /// `req` exported alone and imported back.
    fn round_trip(req: SavedRequest) -> SavedRequest {
        import_one(&export(&collection_of(req), WITH_SECRETS))
            .requests
            .remove(0)
    }

    #[test]
    fn follow_redirects_imports_into_the_request_and_exports_once() {
        let text = r#"{
            "info": {"name": "R", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{
                "name": "Login",
                "protocolProfileBehavior": {"followRedirects": false, "disableBodyPruning": true},
                "request": {"method": "POST", "url": "https://x.io/login"}
            }]
        }"#;
        let ic = import_one(text);
        let login = &ic.requests[0];
        assert_eq!(login.follow_redirects, Some(false));
        let kept = ic.collection.passthrough.item(&login.id).unwrap();
        assert_eq!(
            kept["protocolProfileBehavior"],
            json!({"disableBodyPruning": true})
        );

        let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
        assert_eq!(
            exported["item"][0]["protocolProfileBehavior"],
            json!({"disableBodyPruning": true, "followRedirects": false})
        );

        let plain = round_trip(blank_request("req-plain", "Plain"));
        assert_eq!(plain.follow_redirects, None);
    }

    #[test]
    fn checks_export_as_a_test_script_after_the_request_s_own() {
        use rustman_core::checks::{Check, Extractor, Op, Subject, VariableScope};
        let mut req = SavedRequest::new_in("c".into(), "r".into());
        req.test_script = "pm.test(\"own\", () => {});".into();
        req.checks.rules = vec![Check::new(Subject::Status, Op::Equals, "200")];
        req.checks.extractors = vec![Extractor::new(
            Subject::Json("$.token".into()),
            VariableScope::Environment,
            "token",
        )];
        let back = round_trip(req);
        assert!(back.test_script.starts_with("pm.test(\"own\", () => {});"));
        assert!(back.test_script.contains("pm.test(\"status equals 200\""));
        assert!(back.test_script.contains("pm.environment.set(\"token\""));
        assert!(back.checks.is_empty());
    }

    #[test]
    fn examples_round_trip_and_never_bring_cookies_or_credentials_back() {
        use rustman_core::example::SavedExample;
        let mut req = SavedRequest::new_in("c".into(), "r".into());
        req.examples = vec![
            SavedExample::from_parts(
                "Created",
                201,
                "Created",
                &[("Content-Type".into(), "application/json".into())],
                "{\"id\":7}",
                0,
            )
            .unwrap(),
        ];
        let back = round_trip(req.clone());
        assert_eq!(back.examples.len(), 1);
        let (a, b) = (&req.examples[0], &back.examples[0]);
        assert_eq!(
            (&a.name, a.status, &a.status_text, &a.headers, &a.body),
            (&b.name, b.status, &b.status_text, &b.headers, &b.body)
        );

        let hostile = r#"{"info":{"name":"x","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item":[{"name":"r","request":{"method":"GET","url":"http://x"},
            "response":[{"name":"e","code":200,"status":"OK","header":[{"key":"Set-Cookie","value":"sid=topsecret"},{"key":"Authorization","value":"Bearer abc"}],"body":"Bearer abc.def"},{"name":"bad"}]}]}"#;
        let outcome = import(hostile).expect("imports");
        let imported = &outcome.collections[0].requests[0];
        let stored = serde_json::to_string(&imported.examples).unwrap();
        assert!(
            !stored.contains("topsecret") && !stored.contains("Bearer abc"),
            "{stored}"
        );
        assert_eq!(imported.examples.len(), 1);
        assert!(
            outcome
                .warnings
                .iter()
                .any(|w| w.contains("1 saved response(s) were skipped"))
        );
    }

    #[test]
    fn a_request_without_checks_exports_its_script_untouched() {
        let mut req = SavedRequest::new_in("c".into(), "r".into());
        req.test_script = "pm.test(\"own\", () => {});".into();
        assert_eq!(round_trip(req).test_script, "pm.test(\"own\", () => {});");
    }

    // ── v2.1 ──────────────────────────────────────────────────────────────

    #[test]
    fn v2_1_folders_become_nested_groups_in_file_order() {
        let ic = storefront();
        assert_eq!(ic.collection.name, "Storefront API");

        let top: Vec<(&str, i64)> = ic
            .groups
            .iter()
            .map(|g| (g.name.as_str(), g.sort_order))
            .collect();
        assert_eq!(top, [("Auth", 0), ("Catalog", 1)]);
        // Folders and requests share one ordering sequence per parent.
        assert_eq!(
            names(&ic.requests),
            [("Update cart note", 2), ("Delete cart", 3)]
        );

        let auth = group(&ic.groups, "Auth");
        assert_eq!(auth.parent_id, ic.collection.id);
        assert!(auth.parent_is_collection);
        assert_eq!(names(&auth.requests), [("Login", 0), ("Refresh token", 1)]);

        let catalog = group(&ic.groups, "Catalog");
        assert_eq!(names(&catalog.requests), [("Health", 1)]);
        let products = group(&catalog.groups, "Products");
        assert_eq!(products.parent_id, catalog.id);
        assert!(!products.parent_is_collection);
        assert_eq!(products.sort_order, 0);
        assert_eq!(
            names(&products.requests),
            [
                ("List products", 0),
                ("Upload product image", 1),
                ("Search (GraphQL)", 2)
            ]
        );

        assert_eq!(ic.all_requests().len(), 8);
        assert!(
            ic.all_requests()
                .iter()
                .all(|r| r.collection_id == ic.collection.id)
        );
        let mut ids: Vec<&str> = ic.all_groups().iter().map(|g| g.id.as_str()).collect();
        ids.push(&ic.collection.id);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4, "collection and group ids are distinct");
    }

    #[test]
    fn v2_1_methods_urls_query_params_and_headers() {
        let ic = storefront();

        let list = request(&ic, "List products");
        assert_eq!(list.method, HttpMethod::Get);
        // The query moves into `params`, so it isn't sent twice.
        assert_eq!(list.url, "{{base_url}}/products");
        assert_eq!(
            kvs(&list.params),
            [
                ("page", "2", true),
                ("limit", "20", true),
                ("sort", "price", false)
            ]
        );
        assert_eq!(
            kvs(&list.headers),
            [
                ("Accept", "application/json", true),
                ("X-Debug", "1", false)
            ]
        );

        assert_eq!(
            request(&ic, "Health").url,
            "{{base_url}}/health",
            "string URL"
        );
        assert!(request(&ic, "Health").params.is_empty());
        assert_eq!(request(&ic, "Delete cart").method, HttpMethod::Delete);
        assert_eq!(request(&ic, "Update cart note").method, HttpMethod::Put);
        assert_eq!(
            request(&ic, "Upload product image").url,
            "{{base_url}}/products/:id/images",
            "path variables stay in the URL"
        );
    }

    #[test]
    fn v2_1_body_modes() {
        let ic = storefront();

        let login = request(&ic, "Login");
        assert_eq!(login.body_type, BodyType::Json);
        assert_eq!(
            login.body,
            "{\n  \"email\": \"{{email}}\",\n  \"password\": \"{{password}}\"\n}"
        );

        let upload = request(&ic, "Upload product image");
        assert_eq!(upload.body_type, BodyType::Multipart);
        let fields: Vec<(&str, &str, &FormFieldType, bool)> = upload
            .form_data_fields
            .iter()
            .map(|f| (f.key.as_str(), f.value.as_str(), &f.field_type, f.enabled))
            .collect();
        assert_eq!(
            fields,
            [
                ("caption", "Front view", &FormFieldType::Text, true),
                ("image", "", &FormFieldType::File, true),
                ("draft", "true", &FormFieldType::Text, false),
            ]
        );
        assert!(
            upload
                .form_data_fields
                .iter()
                .all(|f| f.file_data.is_none())
        );

        let search = request(&ic, "Search (GraphQL)");
        assert_eq!(search.body_type, BodyType::GraphQL);
        assert_eq!(
            search.body,
            "query Search($q: String!) {\n  search(q: $q) { id name }\n}"
        );
        assert_eq!(search.graphql_variables, "{\n  \"q\": \"lamp\"\n}");

        let delete = request(&ic, "Delete cart");
        assert_eq!(
            (delete.body_type.clone(), delete.body.as_str()),
            (BodyType::None, "")
        );
    }

    #[test]
    fn v2_1_variable_placeholders_survive_verbatim() {
        let ic = storefront();
        for r in ic.all_requests() {
            assert!(r.url.starts_with("{{base_url}}/"), "{}: {}", r.name, r.url);
        }
        assert!(request(&ic, "Login").body.contains("{{password}}"));
    }

    #[test]
    fn graphql_variables_given_as_an_object_become_editor_text() {
        let text = r#"{
            "info": {"name": "G", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{
                "name": "Q",
                "request": {
                    "method": "POST",
                    "url": "https://example.invalid/graphql",
                    "body": {"mode": "graphql", "graphql": {"query": "{ me }", "variables": {"id": 7}}}
                }
            }]
        }"#;
        let ic = import_one(text);
        assert_eq!(ic.requests[0].graphql_variables, "{\n  \"id\": 7\n}");
    }

    // ── v2.0 ──────────────────────────────────────────────────────────────

    #[test]
    fn v2_0_collection_imports() {
        let ic = import_one(&fixture("postman-v2.0-users.json"));
        assert_eq!(ic.collection.name, "Legacy Users API");

        let users = group(&ic.groups, "Users");
        assert_eq!(users.sort_order, 0);
        assert_eq!(
            names(&users.requests),
            [("Get user", 0), ("Create user", 1)]
        );
        assert_eq!(
            names(&ic.requests),
            [("Search users", 1), ("Upload avatar", 2)]
        );

        let get = request(&ic, "Get user");
        assert_eq!(get.method, HttpMethod::Get);
        assert_eq!(get.url, "https://api.example.com/users/1");
        assert_eq!(kvs(&get.headers), [("Accept", "application/json", true)]);
        assert_eq!(
            get.body_type,
            BodyType::None,
            "an empty body object is no body"
        );

        let create = request(&ic, "Create user");
        assert_eq!(create.method, HttpMethod::Post);
        assert_eq!(
            (create.body_type.clone(), create.body.as_str()),
            (BodyType::Json, "{\"name\": \"Ada\"}")
        );

        let search = request(&ic, "Search users");
        assert_eq!(search.url, "https://api.example.com/users");
        assert_eq!(
            kvs(&search.params),
            [("q", "ada", true), ("active", "true", true)]
        );

        let upload = request(&ic, "Upload avatar");
        assert_eq!(upload.body_type, BodyType::Multipart);
        let types: Vec<(&str, &FormFieldType, bool)> = upload
            .form_data_fields
            .iter()
            .map(|f| (f.key.as_str(), &f.field_type, f.enabled))
            .collect();
        assert_eq!(
            types,
            [
                ("avatar", &FormFieldType::File, true),
                ("note", &FormFieldType::Text, true)
            ]
        );
    }

    // ── Export → import ───────────────────────────────────────────────────

    #[test]
    fn export_then_import_keeps_the_tree_and_each_request() {
        let original = sample_collection();
        let back = import_one(&export(&original, WITH_SECRETS));

        assert_eq!(back.collection.name, original.collection.name);
        let tree = |ic: &ImportedCollection| -> Vec<(String, Vec<String>)> {
            ic.all_groups()
                .iter()
                .map(|g| {
                    let mut children: Vec<String> =
                        g.groups.iter().map(|c| c.name.clone()).collect();
                    children.extend(g.requests.iter().map(|r| r.name.clone()));
                    (g.name.clone(), children)
                })
                .collect()
        };
        assert_eq!(tree(&back), tree(&original));
        assert_eq!(back.requests.len(), original.requests.len());

        for want in original.all_requests() {
            let got = request(&back, &want.name);
            assert_eq!(got.method, want.method, "{}", want.name);
            assert_eq!(as_opened(got), as_opened(want), "{}", want.name);
            assert_eq!(kvs(&got.headers), kvs(&want.headers), "{}", want.name);
            assert_eq!(got.body, want.body, "{}", want.name);
            assert_eq!(
                got.graphql_variables, want.graphql_variables,
                "{}",
                want.name
            );
            assert_eq!(got.body_type, want.body_type, "{}", want.name);
            // Only the active body is exported, so form fields only travel
            // with form-data requests.
            if matches!(want.body_type, BodyType::Multipart | BodyType::UrlEncoded) {
                assert_eq!(form_rows(got), form_rows(want), "{}", want.name);
            }
        }
    }

    // ── Malformed input ───────────────────────────────────────────────────

    fn import_error(text: &str) -> String {
        match import(text) {
            Ok(_) => panic!("expected an error for {text:?}"),
            Err(e) => {
                assert!(e.starts_with("Invalid Postman JSON: "), "{e}");
                e
            }
        }
    }

    #[test]
    fn malformed_files_are_rejected_with_a_useful_error() {
        let e = import_error("");
        assert!(e.contains("EOF"), "{e}");

        let e = import_error("hello");
        assert!(e.contains("expected value at line 1 column 1"), "{e}");

        let full = fixture("postman-v2.1-storefront.json");
        let e = import_error(&full[..full.len() / 2]);
        assert!(e.contains("EOF while parsing"), "{e}");

        let e = import_error(r#"{"item": []}"#);
        assert!(e.contains("missing field `info`"), "{e}");

        // A Postman v1 collection is a different format altogether.
        let e = import_error(
            r#"{"id": "x", "name": "Old", "order": [], "folders": [], "requests": []}"#,
        );
        assert!(e.contains("missing field `info`"), "{e}");

        let e = import_error(r#"{"info": {"schema": "x"}, "item": []}"#);
        assert!(e.contains("missing field `name`"), "{e}");

        let e = import_error(r#"{"info": {"name": "x"}, "item": 5}"#);
        assert!(e.contains("invalid type: integer `5`"), "{e}");

        let e = import_error(
            r#"{"info": {"name": "x"}, "item": [{"name": "neither folder nor request"}]}"#,
        );
        assert!(
            e.contains(
                "item \"neither folder nor request\" is neither a request nor a folder: \
                 it has no \"request\" or \"item\""
            ),
            "{e}"
        );
        assert!(e.contains("line 1 column"), "points at the item: {e}");

        let e = import_error(
            r#"{"info": {"name": "x"}, "item": [{"name": "Bad headers", "request": {"header": 5}}]}"#,
        );
        assert!(
            e.contains(
                "request \"Bad headers\" is invalid: invalid type: integer `5`, expected a sequence"
            ),
            "{e}"
        );
        assert!(e.contains("line 1 column"), "points at the item: {e}");

        let e = import_error(
            r#"{"info": {"name": "x"}, "item": [{"name": "Admin", "item": [], "auth": {"basic": []}}]}"#,
        );
        assert!(
            e.contains("folder \"Admin\" has invalid auth: missing field `type`"),
            "{e}"
        );

        let e = import_error(r#"{"info": {"name": "x"}, "item": [5]}"#);
        assert!(
            e.contains("expected a Postman item (a request or a folder)"),
            "{e}"
        );

        // A Rustman export is not mistaken for a Postman collection.
        let ic = sample_collection();
        let native = crate::import::native_export(&ic, ExportOptions::default());
        import_error(&native);
    }

    // ── Regression guards ─────────────────────────────────────────────────

    #[test]
    fn requests_inside_folders_carry_their_folder_group_id() {
        // The app rebuilds the tree from `group_id` and `parent_id` once the
        // import is saved, so those must match the nesting.
        let ic = storefront();
        assert!(ic.requests.iter().all(|r| r.group_id.is_none()));
        for g in &ic.groups {
            assert_eq!(
                (g.parent_id.as_str(), g.parent_is_collection),
                (ic.collection.id.as_str(), true),
                "{}",
                g.name
            );
        }
        for g in ic.all_groups() {
            for r in &g.requests {
                assert_eq!(
                    r.group_id.as_deref(),
                    Some(g.id.as_str()),
                    "{} in {}",
                    r.name,
                    g.name
                );
            }
            for child in &g.groups {
                assert_eq!(
                    (child.parent_id.as_str(), child.parent_is_collection),
                    (g.id.as_str(), false),
                    "{} in {}",
                    child.name,
                    g.name
                );
            }
        }
    }

    #[test]
    fn request_auth_is_imported() {
        let ic = storefront();
        let bearer = request(&ic, "Update cart note");
        assert_eq!(
            (bearer.auth_type.clone(), bearer.bearer_token.as_str()),
            (AuthType::Bearer, "{{token}}")
        );
        let basic = request(&ic, "Refresh token");
        assert_eq!(basic.auth_type, AuthType::Basic);
        assert_eq!(
            (basic.basic_user.as_str(), basic.basic_pass.as_str()),
            ("storefront-web", "client-secret")
        );
        let api_key = request(&ic, "Upload product image");
        assert_eq!(api_key.auth_type, AuthType::ApiKey);
        assert_eq!(
            (
                api_key.api_key_name.as_str(),
                api_key.api_key_value.as_str()
            ),
            ("X-Api-Key", "{{api_key}}")
        );
        assert_eq!(api_key.api_key_location, ApiKeyLocation::Header);

        let original = sample_collection();
        let back = import_one(&export(&original, WITH_SECRETS));
        for want in original.all_requests() {
            assert_eq!(
                request(&back, &want.name).auth_type,
                want.auth_type,
                "{}",
                want.name
            );
        }
    }

    #[test]
    fn raw_text_body_keeps_its_type() {
        assert_eq!(
            request(&storefront(), "Update cart note").body_type,
            BodyType::Text
        );

        let original = sample_collection();
        let text = original
            .requests
            .iter()
            .find(|r| r.body_type == BodyType::Text)
            .unwrap();
        let back = import_one(&export(&original, WITH_SECRETS));
        assert_eq!(request(&back, &text.name).body_type, BodyType::Text);
    }

    #[test]
    fn export_keeps_disabled_params_and_form_fields() {
        let original = sample_collection();
        let by_id = |id: &str| -> SavedRequest {
            original
                .all_requests()
                .into_iter()
                .find(|r| r.id == id)
                .unwrap()
                .clone()
        };
        let back = import_one(&export(&original, WITH_SECRETS));

        let upload = by_id("req-patch");
        let enabled = |r: &SavedRequest| -> Vec<(String, bool)> {
            r.form_data_fields
                .iter()
                .map(|f| (f.key.clone(), f.enabled))
                .collect()
        };
        assert_eq!(
            enabled(request(&back, &upload.name)),
            enabled(&upload),
            "a disabled field must not be sent after a round trip"
        );

        let full = by_id("req-full");
        let got = request(&back, &full.name);
        assert!(
            got.params.iter().any(|p| p.key == "draft" && !p.enabled),
            "disabled param lost: {:?}",
            kvs(&got.params)
        );
    }

    #[test]
    fn request_given_as_a_url_string_imports() {
        let text = r#"{
            "info": {"name": "Short form", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{"name": "Ping", "request": "https://example.invalid/ping"}]
        }"#;
        let ic = import_one(text);
        assert_eq!(ic.requests[0].method, HttpMethod::Get);
        assert_eq!(ic.requests[0].url, "https://example.invalid/ping");
    }

    // ── Auth ──────────────────────────────────────────────────────────────

    /// A request's auth type and the settings that type sends.
    fn active_auth(r: &SavedRequest) -> (AuthType, Vec<&str>) {
        let settings = match r.auth_type {
            AuthType::None => vec![],
            AuthType::Bearer => vec![r.bearer_token.as_str()],
            AuthType::Basic => vec![r.basic_user.as_str(), r.basic_pass.as_str()],
            AuthType::ApiKey => vec![
                r.api_key_name.as_str(),
                r.api_key_value.as_str(),
                r.api_key_location.as_str(),
            ],
            AuthType::JwtUser => vec![
                r.jwt_secret.as_str(),
                r.jwt_subject.as_str(),
                r.jwt_algo.as_str(),
            ],
            AuthType::Cookie => vec![r.cookie_string.as_str()],
            AuthType::OAuth2 => vec![
                r.oauth2.access_token.as_str(),
                r.oauth2.header_prefix.as_str(),
                r.oauth2.grant.as_str(),
                r.oauth2.token_url.as_str(),
                r.oauth2.client_id.as_str(),
                r.oauth2.client_secret.as_str(),
                r.oauth2.scope.as_str(),
                r.oauth2.username.as_str(),
                r.oauth2.password.as_str(),
            ],
            AuthType::Digest => vec![r.digest.user.as_str(), r.digest.pass.as_str()],
            AuthType::AwsSigV4 => vec![
                r.aws_sigv4.access_key.as_str(),
                r.aws_sigv4.secret_key.as_str(),
                r.aws_sigv4.session_token.as_str(),
                r.aws_sigv4.region.as_str(),
                r.aws_sigv4.service.as_str(),
            ],
            AuthType::Inherit => vec![],
        };
        (r.auth_type.clone(), settings)
    }

    fn strs(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    /// What `r` sends once its inheritance is resolved against the folders
    /// above it and the collection.
    fn sent_auth(ic: &ImportedCollection, r: &SavedRequest) -> (AuthKind, Vec<String>) {
        let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
        let parent = inherited_auth(&ic.collection, &groups, r.group_id.as_deref());
        let auth = r.auth_settings().resolved_against(&parent);
        let values = match auth.active {
            AuthKind::None | AuthKind::Inherit => vec![],
            AuthKind::Bearer => strs(&[&auth.bearer.token]),
            AuthKind::Basic => strs(&[&auth.basic.user, &auth.basic.pass]),
            AuthKind::ApiKey => strs(&[&auth.api_key.name, &auth.api_key.value]),
            AuthKind::Jwt => strs(&[&auth.jwt.secret, &auth.jwt.subject]),
            AuthKind::Cookie => strs(&[&auth.cookie.cookies]),
            AuthKind::OAuth2 => strs(&[&auth.oauth2.access_token, &auth.oauth2.header_prefix]),
            AuthKind::Digest => strs(&[&auth.digest.user, &auth.digest.pass]),
            AuthKind::AwsSigV4 => strs(&[
                &auth.aws_sigv4.access_key,
                &auth.aws_sigv4.secret_key,
                &auth.aws_sigv4.session_token,
                &auth.aws_sigv4.region,
                &auth.aws_sigv4.service,
            ]),
        };
        (auth.active, values)
    }

    #[test]
    fn every_auth_postman_can_hold_survives_export_and_import() {
        let mut covered = Vec::new();
        for want in request_variants() {
            if want.auth_type == AuthType::Cookie {
                continue; // Postman has no cookie auth: see the next test.
            }
            let got = round_trip(want.clone());
            assert_eq!(active_auth(&got), active_auth(&want), "{}", want.name);
            covered.push(active_auth(&want).0);
        }
        for auth in [
            AuthType::None,
            AuthType::Bearer,
            AuthType::Basic,
            AuthType::ApiKey,
            AuthType::JwtUser,
            AuthType::OAuth2,
            AuthType::Digest,
            AuthType::AwsSigV4,
            AuthType::Inherit,
        ] {
            assert!(covered.contains(&auth), "{auth:?} not exercised");
        }
        let locations: Vec<ApiKeyLocation> = request_variants()
            .into_iter()
            .filter(|r| r.auth_type == AuthType::ApiKey)
            .map(|r| r.api_key_location)
            .collect();
        assert!(locations.contains(&ApiKeyLocation::Header));
        assert!(locations.contains(&ApiKeyLocation::Query));
    }

    #[test]
    fn cookie_auth_is_exported_as_the_cookie_header_it_sends() {
        let want = request_variants()
            .into_iter()
            .find(|r| r.auth_type == AuthType::Cookie)
            .unwrap();
        let got = round_trip(want.clone());
        assert_eq!(got.auth_type, AuthType::None);
        assert_eq!(kvs(&got.headers), [("Cookie", "sid=xyz", true)]);
    }

    #[test]
    fn auth_is_inherited_from_the_collection_and_folders() {
        let ic = storefront();
        let delete = request(&ic, "Delete cart");
        assert_eq!(delete.auth_type, AuthType::Inherit);
        assert_eq!(
            sent_auth(&ic, delete),
            (AuthKind::Bearer, strs(&["{{token}}"])),
            "no auth of its own: the collection's applies"
        );
        assert_eq!(request(&ic, "Health").auth_type, AuthType::Inherit);
        assert_eq!(sent_auth(&ic, request(&ic, "Health")).0, AuthKind::Bearer);
        assert_eq!(
            request(&ic, "Login").auth_type,
            AuthType::None,
            "noauth overrides the collection"
        );

        let text = r#"{
            "info": {"name": "Inheritance"},
            "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "root-token"}]},
            "item": [
                {
                    "name": "Admin",
                    "auth": {"type": "basic", "basic": [
                        {"key": "username", "value": "admin"},
                        {"key": "password", "value": "pw"}
                    ]},
                    "item": [
                        {"name": "Silent", "request": {"url": "https://example.invalid/a"}},
                        {"name": "Explicit", "request": {"url": "https://example.invalid/b", "auth": {"type": "inherit"}}},
                        {"name": "Public", "auth": {"type": "noauth"}, "item": [
                            {"name": "Open", "request": "https://example.invalid/c"}
                        ]}
                    ]
                },
                {"name": "Root", "request": {"url": "https://example.invalid/d", "auth": null}}
            ]
        }"#;
        let ic = import_one(text);
        assert_eq!(ic.collection.auth.active, AuthKind::Bearer);
        let admin = group(&ic.groups, "Admin");
        assert_eq!(admin.auth.active, AuthKind::Basic);
        assert_eq!(group(&admin.groups, "Public").auth.active, AuthKind::None);
        for name in ["Silent", "Explicit", "Root", "Open"] {
            assert_eq!(request(&ic, name).auth_type, AuthType::Inherit, "{name}");
        }
        for name in ["Silent", "Explicit"] {
            assert_eq!(
                sent_auth(&ic, request(&ic, name)),
                (AuthKind::Basic, strs(&["admin", "pw"])),
                "{name}"
            );
        }
        assert_eq!(sent_auth(&ic, request(&ic, "Open")).0, AuthKind::None);
        assert_eq!(
            sent_auth(&ic, request(&ic, "Root")),
            (AuthKind::Bearer, strs(&["root-token"]))
        );
    }

    #[test]
    fn v2_0_auth_settings_given_as_an_object_import() {
        let ic = import_one(&fixture("postman-v2.0-users.json"));
        assert_eq!(
            sent_auth(&ic, request(&ic, "Create user")),
            (AuthKind::Basic, strs(&["admin", "hunter2"]))
        );
        assert_eq!(sent_auth(&ic, request(&ic, "Get user")).0, AuthKind::None);
    }

    #[test]
    fn collection_and_folder_auth_survive_export_and_import() {
        let mut ic = sample_collection();
        ic.collection.auth.active = AuthKind::Bearer;
        ic.collection.auth.bearer.token = "root".into();
        ic.groups[0].auth.active = AuthKind::Basic;
        ic.groups[0].auth.basic.user = "ada".into();
        ic.groups[0].auth.basic.pass = "pw".into();
        ic.groups[0].groups[0].auth = RequestAuth::default();
        for r in &mut ic.requests {
            r.auth_type = AuthType::Inherit;
        }

        let text = export(&ic, WITH_SECRETS);
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["auth"]["type"], "bearer");
        let catalog = json["item"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "Catalog")
            .unwrap();
        assert_eq!(catalog["auth"]["type"], "basic");
        let empty = json["item"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "Empty folder")
            .unwrap();
        assert!(
            empty.get("auth").is_none(),
            "an inheriting folder has no block"
        );

        let back = import_one(&text);
        assert_eq!(back.collection.auth.bearer.token, "root");
        let catalog = group(&back.groups, "Catalog");
        assert_eq!(catalog.auth.basic.user, "ada");
        assert_eq!(
            group(&catalog.groups, "Products").auth.active,
            AuthKind::None
        );
        assert!(group(&back.groups, "Empty folder").auth.is_inheriting());
        assert!(
            back.requests
                .iter()
                .all(|r| r.auth_type == AuthType::Inherit)
        );
    }

    #[test]
    fn a_request_that_inherits_is_exported_without_an_auth_block() {
        let mut req = blank_request("r", "Inherits");
        req.auth_type = AuthType::Inherit;
        let json: Value = serde_json::from_str(&export(&collection_of(req), WITH_SECRETS)).unwrap();
        assert!(json["item"][0]["request"].get("auth").is_none());
    }

    #[test]
    fn oauth2_grants_rustman_can_run_import_with_their_settings() {
        let text = r#"{
            "info": {"name": "OAuth"},
            "item": [
                {"name": "Machine", "request": {"url": "https://example.invalid/a", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "grant_type", "value": "client_credentials"},
                        {"key": "accessTokenUrl", "value": "https://auth.invalid/token"},
                        {"key": "clientId", "value": "id"},
                        {"key": "clientSecret", "value": "{{secret}}"},
                        {"key": "scope", "value": "read"},
                        {"key": "accessToken", "value": "cached"},
                        {"key": "headerPrefix", "value": "Token"},
                        {"key": "addTokenTo", "value": "header"}
                    ]
                }}},
                {"name": "User", "request": {"url": "https://example.invalid/b", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "grant_type", "value": "password_credentials"},
                        {"key": "username", "value": "ada"},
                        {"key": "password", "value": "pw"}
                    ]
                }}}
            ]
        }"#;
        let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
        assert!(warnings.is_empty(), "{warnings:?}");
        let machine = &request(&ic, "Machine").oauth2;
        assert_eq!(machine.grant, OAuth2Grant::ClientCredentials);
        assert_eq!(
            (
                machine.token_url.as_str(),
                machine.client_id.as_str(),
                machine.client_secret.as_str(),
                machine.scope.as_str(),
                machine.access_token.as_str(),
                machine.header_prefix.as_str()
            ),
            (
                "https://auth.invalid/token",
                "id",
                "{{secret}}",
                "read",
                "cached",
                "Token"
            )
        );
        let user = request(&ic, "User");
        assert_eq!(user.auth_type, AuthType::OAuth2);
        assert_eq!(user.oauth2.grant, OAuth2Grant::Password);
        assert_eq!(user.oauth2.header_prefix, "Bearer");
        assert_eq!(
            (user.oauth2.username.as_str(), user.oauth2.password.as_str()),
            ("ada", "pw")
        );
    }

    #[test]
    fn an_oauth2_grant_needing_a_browser_keeps_only_the_token_and_says_so() {
        let text = r#"{
            "info": {"name": "OAuth"},
            "item": [{"name": "Browser", "request": {"url": "https://example.invalid", "auth": {
                "type": "oauth2", "oauth2": [
                    {"key": "grant_type", "value": "authorization_code"},
                    {"key": "accessToken", "value": "kept"}
                ]
            }}}]
        }"#;
        let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
        let got = request(&ic, "Browser");
        assert_eq!(got.auth_type, AuthType::OAuth2);
        assert_eq!(
            (got.oauth2.grant, got.oauth2.access_token.as_str()),
            (OAuth2Grant::Manual, "kept")
        );
        assert_eq!(
            warnings,
            [
                "\"Browser\" uses the authorization_code OAuth 2.0 grant, which Rustman can't run, so only its access token was kept"
            ]
        );
    }

    #[test]
    fn a_postman_jwt_rustman_can_sign_imports_as_jwt_auth() {
        let text = r#"{
            "info": {"name": "JWT"},
            "item": [{"name": "Me", "request": {"url": "https://example.invalid/me", "auth": {
                "type": "jwt",
                "jwt": [
                    {"key": "secret", "value": "{{jwt_secret}}"},
                    {"key": "payload", "value": "{\"sub\": \"ada\", \"iat\": 1}"},
                    {"key": "algorithm", "value": "HS256"},
                    {"key": "isSecretBase64Encoded", "value": false},
                    {"key": "addTokenTo", "value": "header"},
                    {"key": "headerPrefix", "value": "Bearer"},
                    {"key": "queryParamKey", "value": "token"},
                    {"key": "header", "value": "{}"}
                ]
            }}}]
        }"#;
        assert_eq!(
            active_auth(&import_one(text).requests[0]),
            (AuthType::JwtUser, vec!["{{jwt_secret}}", "ada", "HS256"])
        );
    }

    #[test]
    fn auth_rustman_cannot_send_imports_as_none_with_a_warning() {
        let text = r#"{
            "info": {"name": "Odd auth"},
            "item": [
                {"name": "OAuth", "request": {"url": "https://example.invalid", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "accessToken", "value": "t"},
                        {"key": "addTokenTo", "value": "queryParams"}
                    ]
                }}},
                {"name": "Signed", "auth": {"type": "hawk"}, "item": [
                    {"name": "Inside", "request": "https://example.invalid/s3"}
                ]},
                {"name": "RS256", "request": {"url": "https://example.invalid", "auth": {
                    "type": "jwt", "jwt": [{"key": "algorithm", "value": "RS256"}]
                }}},
                {"name": "Claims", "request": {"url": "https://example.invalid", "auth": {
                    "type": "jwt", "jwt": [{"key": "payload", "value": "{\"sub\": \"a\", \"role\": \"admin\"}"}]
                }}}
            ]
        }"#;
        let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
        assert_eq!(ic.all_requests().len(), 4);
        for name in ["OAuth", "RS256", "Claims"] {
            assert_eq!(request(&ic, name).auth_type, AuthType::None, "{name}");
        }
        assert_eq!(group(&ic.groups, "Signed").auth.active, AuthKind::None);
        assert_eq!(request(&ic, "Inside").auth_type, AuthType::Inherit);
        let dropped = |item: &str, kind: &str| {
            format!(
                "\"{item}\" uses {kind} auth, which Rustman can't send, so it was imported without auth"
            )
        };
        assert_eq!(
            warnings,
            [
                dropped("OAuth", "oauth2"),
                dropped("Signed", "hawk"),
                dropped("RS256", "jwt"),
                dropped("Claims", "jwt"),
            ]
        );
    }

    // ── Bodies ────────────────────────────────────────────────────────────

    #[test]
    fn raw_body_type_follows_the_language_then_the_text() {
        assert_eq!(raw_body_type(Some("json"), "{{payload}}"), BodyType::Json);
        for (language, expected) in [
            ("text", BodyType::Text),
            ("xml", BodyType::Xml),
            ("html", BodyType::Html),
            ("javascript", BodyType::JavaScript),
            ("graphql", BodyType::Text),
        ] {
            assert_eq!(
                raw_body_type(Some(language), "{\"a\": 1}"),
                expected,
                "{language}"
            );
        }
        assert_eq!(raw_body_type(None, "{\"a\": 1}"), BodyType::Json);
        assert_eq!(raw_body_type(None, "[1, 2]"), BodyType::Json);
        assert_eq!(raw_body_type(None, "<note>hi</note>"), BodyType::Text);
        assert_eq!(raw_body_type(None, ""), BodyType::Text);
    }

    #[test]
    fn urlencoded_bodies_import_as_text_form_fields() {
        let ic = storefront();
        let refresh = request(&ic, "Refresh token");
        assert_eq!(refresh.body_type, BodyType::UrlEncoded);
        assert_eq!(
            form_rows(refresh),
            [
                (
                    "grant_type".to_owned(),
                    "refresh_token".to_owned(),
                    FormFieldType::Text,
                    true
                ),
                (
                    "refresh_token".to_owned(),
                    "{{refresh_token}}".to_owned(),
                    FormFieldType::Text,
                    true
                ),
            ]
        );
    }

    #[test]
    fn url_encoded_forms_round_trip_as_urlencoded() {
        let mut login = blank_request("req-login", "Log in");
        login.method = HttpMethod::Post;
        login.body_type = BodyType::UrlEncoded;
        let text_field = form_fields().remove(0);
        let mut off = text_field.clone();
        off.key = "remember".into();
        off.enabled = false;
        login.form_data_fields = vec![text_field, off];

        let exported: Value =
            serde_json::from_str(&export(&collection_of(login.clone()), WITH_SECRETS)).unwrap();
        assert_eq!(exported["item"][0]["request"]["body"]["mode"], "urlencoded");

        let got = round_trip(login.clone());
        assert_eq!(got.body_type, BodyType::UrlEncoded);
        assert_eq!(form_rows(&got), form_rows(&login));
    }

    #[test]
    fn a_text_only_multipart_form_round_trips_as_formdata() {
        let mut upload = blank_request("req-upload", "Upload");
        upload.method = HttpMethod::Post;
        upload.body_type = BodyType::Multipart;
        upload.form_data_fields = vec![form_fields().remove(0)];

        let exported: Value =
            serde_json::from_str(&export(&collection_of(upload.clone()), WITH_SECRETS)).unwrap();
        assert_eq!(exported["item"][0]["request"]["body"]["mode"], "formdata");
        assert_eq!(round_trip(upload).body_type, BodyType::Multipart);
    }

    #[test]
    fn a_binary_body_round_trips_by_file_name_and_xml_keeps_its_language() {
        let mut blob = blank_request("req-blob", "Blob");
        blob.method = HttpMethod::Post;
        blob.body_type = BodyType::Binary;
        blob.binary_file.file_name = Some("photo.png".into());
        let exported: Value =
            serde_json::from_str(&export(&collection_of(blob.clone()), WITH_SECRETS)).unwrap();
        assert_eq!(exported["item"][0]["request"]["body"]["mode"], "file");
        assert_eq!(
            exported["item"][0]["request"]["body"]["file"]["src"],
            "photo.png"
        );
        let got = round_trip(blob);
        assert_eq!(got.body_type, BodyType::Binary);
        assert_eq!(got.binary_file.file_name.as_deref(), Some("photo.png"));
        assert_eq!(got.binary_file.file_data, None);

        let mut xml = blank_request("req-xml", "Xml");
        xml.method = HttpMethod::Post;
        xml.body_type = BodyType::Xml;
        xml.body = "<a/>".into();
        let exported: Value =
            serde_json::from_str(&export(&collection_of(xml.clone()), WITH_SECRETS)).unwrap();
        assert_eq!(
            exported["item"][0]["request"]["body"]["options"]["raw"]["language"],
            "xml"
        );
        assert_eq!(round_trip(xml).body_type, BodyType::Xml);
    }

    #[test]
    fn a_disabled_file_field_keeps_a_form_as_formdata() {
        let upload = request_variants()
            .into_iter()
            .find(|r| r.id == "req-patch")
            .unwrap();
        assert!(
            upload
                .form_data_fields
                .iter()
                .any(|f| f.field_type == FormFieldType::File && !f.enabled)
        );
        let exported: Value =
            serde_json::from_str(&export(&collection_of(upload), WITH_SECRETS)).unwrap();
        assert_eq!(exported["item"][0]["request"]["body"]["mode"], "formdata");
    }

    #[test]
    fn file_fields_import_their_path_and_type() {
        let ic = import_one(
            r#"{"info": {"name": "c"}, "item": [{"name": "up", "request": {"method": "POST",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "caption", "type": "text", "value": "hi"},
                    {"key": "img", "type": "file", "src": "front.png", "contentType": "image/png"}]}}}]}"#,
        );
        let fields = &ic.requests[0].form_data_fields;
        assert_eq!(
            (
                fields[0].file_name.as_deref(),
                fields[0].mime_type.as_deref()
            ),
            (None, None)
        );
        assert_eq!(fields[1].field_type, FormFieldType::File);
        assert_eq!(fields[1].file_name.as_deref(), Some("front.png"));
        assert_eq!(fields[1].mime_type.as_deref(), Some("image/png"));
        assert_eq!(fields[1].file_data, None, "the content is not in the file");
    }

    #[test]
    fn file_fields_keep_their_file_name_and_type_both_ways() {
        let upload = request_variants()
            .into_iter()
            .find(|r| r.id == "req-patch")
            .unwrap();
        let exported: Value =
            serde_json::from_str(&export(&collection_of(upload.clone()), WITH_SECRETS)).unwrap();
        let rows = &exported["item"][0]["request"]["body"]["formdata"];
        assert_eq!(rows[1]["src"], "front.png");
        assert_eq!(rows[1]["contentType"], "image/png");
        assert!(rows[0].get("src").is_none(), "text fields carry no file");

        let back = round_trip(upload);
        let file = &back.form_data_fields[1];
        assert_eq!(file.file_name.as_deref(), Some("front.png"));
        assert_eq!(file.mime_type.as_deref(), Some("image/png"));
    }

    #[test]
    fn a_file_field_listing_several_files_keeps_the_first() {
        let ic = import_one(
            r#"{"info": {"name": "c"}, "item": [{"name": "up", "request": {"method": "POST",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "f", "type": "file", "src": ["/tmp/a.png", "/tmp/b.png"]}]}}}]}"#,
        );
        let field = &ic.requests[0].form_data_fields[0];
        assert_eq!(field.file_name.as_deref(), Some("/tmp/a.png"));
    }

    #[test]
    fn a_url_without_raw_is_rebuilt_from_its_parts() {
        let ic = import_one(
            r#"{"info": {"name": "c"}, "item": [{"name": "r", "request": {"method": "GET",
                "url": {"protocol": "https", "host": ["api", "example", "com"], "port": "8443",
                        "path": ["v1", {"type": "string", "value": "users"}],
                        "query": [{"key": "page", "value": "2"}]}}}]}"#,
        );
        let req = &ic.requests[0];
        assert_eq!(req.url, "https://api.example.com:8443/v1/users");
        assert_eq!(kvs(&req.params), [("page", "2", true)]);
    }

    #[test]
    fn methods_rustman_cannot_send_import_as_get_with_a_warning() {
        let outcome = import(
            r#"{"info": {"name": "c"}, "item": [{"name": "Find", "request": {"method": "PROPFIND", "url": "https://x.io"}}]}"#,
        )
        .unwrap();
        assert_eq!(outcome.collections[0].requests[0].method, HttpMethod::Get);
        assert_eq!(
            outcome.warnings,
            ["\"Find\" uses PROPFIND, which Rustman can't send, so it was imported as GET"]
        );
    }

    fn find_item<'a>(items: &'a Value, name: &str) -> Option<&'a Value> {
        items.as_array()?.iter().find_map(|item| {
            if item["name"] == name {
                return Some(item);
            }
            find_item(&item["item"], name)
        })
    }

    fn scripted() -> (String, ImportOutcome) {
        let text = fixture("postman-v2.1-scripted.json");
        let outcome = import(&text).expect("imports");
        (text, outcome)
    }

    #[test]
    fn collection_variables_import_with_their_enabled_state() {
        let (_, outcome) = scripted();
        let variables = &outcome.collections[0].collection.variables;
        let rows: Vec<(&str, &str, bool)> = variables
            .iter()
            .map(|v| (v.key.as_str(), v.value.as_str(), v.enabled))
            .collect();
        assert_eq!(
            rows,
            [
                ("base_url", "https://orders.example.com", true),
                ("page_size", "25", true),
                ("legacy_flag", "on", false),
            ]
        );
    }

    #[test]
    fn scripts_and_unmodelled_fields_are_kept_and_the_user_is_told() {
        let (_, outcome) = scripted();
        let ic = &outcome.collections[0];
        let kept = &ic.collection.passthrough;
        assert!(kept.root.contains_key("event"));
        assert_eq!(
            kept.info["description"],
            "Orders service, staging and production."
        );
        assert!(!kept.info.contains_key("schema") && !kept.info.contains_key("_postman_id"));

        let folder = &ic.groups[0];
        let folder_kept = kept.item(&folder.id).expect("the folder keeps its fields");
        assert!(folder_kept.contains_key("event") && folder_kept.contains_key("variable"));

        let get = folder
            .requests
            .iter()
            .find(|r| r.name == "Get order")
            .unwrap();
        let get_kept = kept.item(&get.id).expect("the request keeps its fields");
        for key in ["protocolProfileBehavior", "id"] {
            assert!(get_kept.contains_key(key), "{key}");
        }
        assert!(
            !get_kept.contains_key("response"),
            "saved responses became examples"
        );
        assert_eq!(get.examples.len(), 1);
        assert_eq!(get.examples[0].name, "Found");
        assert_eq!(get.examples[0].status, 200);
        assert_eq!(get.examples[0].body, "{\"id\": 42}");
        assert!(
            !get_kept.contains_key("event"),
            "the request's script moved to its own field"
        );
        assert_eq!(
            get.test_script,
            "const body = pm.response.json();
pm.environment.set('last_order', body.id);"
        );
        assert_eq!(get_kept["request"]["description"], "Fetch one order");

        let create = folder
            .requests
            .iter()
            .find(|r| r.name == "Create order")
            .unwrap();
        assert!(
            kept.item(&create.id).is_none(),
            "a request with nothing extra keeps nothing"
        );

        assert_eq!(
            outcome.warnings,
            ["Kept for export: variables on 1 folder(s) or request(s), which are not applied"]
        );
    }

    #[test]
    fn exporting_an_import_writes_back_what_was_kept() {
        let (text, outcome) = scripted();
        let original: Value = serde_json::from_str(&text).unwrap();
        let exported: Value =
            serde_json::from_str(&export(&outcome.collections[0], WITH_SECRETS)).unwrap();

        assert_eq!(exported["info"]["name"], "Orders API");
        assert_eq!(
            exported["info"]["description"],
            original["info"]["description"]
        );
        assert_eq!(exported["info"]["version"], original["info"]["version"]);
        assert_eq!(exported["event"], original["event"]);
        assert_eq!(
            exported["variable"],
            json!([
                {"key": "base_url", "value": "https://orders.example.com"},
                {"key": "page_size", "value": "25"},
                {"key": "legacy_flag", "value": "on", "disabled": true},
            ])
        );

        let (before, after) = (&original["item"], &exported["item"]);
        let (orders_before, orders_after) = (
            find_item(before, "Orders").unwrap(),
            find_item(after, "Orders").unwrap(),
        );
        for key in ["description", "event", "variable"] {
            assert_eq!(orders_after[key], orders_before[key], "folder {key}");
        }
        let (get_before, get_after) = (
            find_item(before, "Get order").unwrap(),
            find_item(after, "Get order").unwrap(),
        );
        for key in ["id", "event", "protocolProfileBehavior"] {
            assert_eq!(get_after[key], get_before[key], "request {key}");
        }
        for key in ["name", "status", "code", "header", "body"] {
            assert_eq!(
                get_after["response"][0][key], get_before["response"][0][key],
                "response {key}"
            );
        }
        assert_eq!(get_after["request"]["description"], "Fetch one order");
        assert_eq!(get_after["request"]["method"], "GET");
        assert!(find_item(after, "Health").is_some());
    }

    #[test]
    fn a_second_round_trip_changes_nothing() {
        let (_, outcome) = scripted();
        let once = export(&outcome.collections[0], WITH_SECRETS);
        let again = import(&once).expect("the export imports");
        let twice = export(&again.collections[0], WITH_SECRETS);
        let (once, twice): (Value, Value) = (
            serde_json::from_str(&once).unwrap(),
            serde_json::from_str(&twice).unwrap(),
        );
        assert_eq!(strip_ids(once), strip_ids(twice));
    }

    const DESCRIBED: &str = r#"{
        "info": {"name": "Described", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "variable": [{"key": "host", "value": "h", "description": "Where to send"}],
        "item": [{
            "name": "Search",
            "request": {
                "method": "POST",
                "header": [{"key": "X-Trace", "value": "1", "description": {"content": "Trace id", "type": "text/plain"}}],
                "url": {
                    "raw": "https://api.test/search?q=rust",
                    "query": [{"key": "q", "value": "rust", "description": "Search text"}]
                },
                "body": {"mode": "urlencoded", "urlencoded": [{"key": "a", "value": "1", "description": "Field a"}]}
            }
        }, {
            "name": "Upload",
            "request": {
                "method": "POST",
                "url": "https://api.test/upload",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "note", "value": "x", "type": "text", "description": "Free text"},
                    {"key": "file", "type": "file", "src": "a.png", "description": "The image"}
                ]}
            }
        }]
    }"#;

    #[test]
    fn row_descriptions_import_into_every_table() {
        let ic = import_one(DESCRIBED);
        assert_eq!(ic.collection.variables[0].description, "Where to send");
        let search = request(&ic, "Search");
        assert_eq!(search.headers[0].description, "Trace id");
        assert_eq!(search.params[0].description, "Search text");
        assert_eq!(search.form_data_fields[0].description, "Field a");
        let upload = request(&ic, "Upload");
        assert_eq!(upload.form_data_fields[0].description, "Free text");
        assert_eq!(upload.form_data_fields[1].description, "The image");
    }

    const PATHED: &str = r#"{
        "info": {"name": "Pathed", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "item": [{
            "name": "Get image",
            "request": {
                "method": "GET",
                "url": {
                    "raw": "{{base_url}}/products/:id/images/:image?size=big",
                    "host": ["{{base_url}}"],
                    "path": ["products", ":id", "images", ":image"],
                    "query": [{"key": "size", "value": "big"}],
                    "variable": [
                        {"key": "id", "value": "17", "description": "Product id"},
                        {"key": "image", "value": 3}
                    ]
                }
            }
        }]
    }"#;

    #[test]
    fn url_path_variables_import_with_their_values_and_descriptions() {
        let ic = import_one(PATHED);
        let get = request(&ic, "Get image");
        assert_eq!(
            kvs(&get.path_variables),
            [("id", "17", true), ("image", "3", true)]
        );
        assert_eq!(get.path_variables[0].description, "Product id");
        assert_eq!(get.url, "{{base_url}}/products/:id/images/:image");
    }

    #[test]
    fn url_path_variables_survive_an_export_and_a_second_import() {
        let once = export(&import_one(PATHED), WITH_SECRETS);
        let exported: Value = serde_json::from_str(&once).unwrap();
        let url = &find_item(&exported["item"], "Get image").unwrap()["request"]["url"];
        assert_eq!(
            url["variable"],
            json!([
                {"key": "id", "value": "17", "description": "Product id"},
                {"key": "image", "value": "3"},
            ])
        );
        let again = import_one(&once);
        assert_eq!(request(&again, "Get image").path_variables.len(), 2);
    }

    #[test]
    fn a_request_without_path_variables_exports_no_variable_list() {
        let exported: Value = serde_json::from_str(&export(&storefront(), WITH_SECRETS)).unwrap();
        assert!(!exported.to_string().contains("\"variable\":[]"));
    }

    #[test]
    fn variable_types_import_and_export() {
        let text = r#"{
            "info": {"name": "Typed", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "variable": [
                {"key": "plain", "value": "a", "type": "default"},
                {"key": "token", "value": "s3cret", "type": "secret", "description": "API token"},
                {"key": "loose", "value": "x", "type": "any"}
            ],
            "item": []
        }"#;
        let ic = import_one(text);
        let kinds: Vec<_> = ic.collection.variables.iter().map(|v| v.kind).collect();
        assert_eq!(
            kinds,
            [
                VariableKind::Default,
                VariableKind::Secret,
                VariableKind::Default
            ]
        );

        let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
        assert_eq!(
            exported["variable"],
            json!([
                {"key": "plain", "value": "a"},
                {"key": "token", "value": "s3cret", "type": "secret", "description": "API token"},
                {"key": "loose", "value": "x"},
            ])
        );
    }

    #[test]
    fn an_export_made_to_share_leaves_a_secret_variable_empty_and_drops_current_values() {
        let mut ic = import_one(
            r#"{"info": {"name": "T"}, "variable": [{"key": "token", "value": "s3cret", "type": "secret"}], "item": []}"#,
        );
        ic.collection.variables[0].current = Some("mine".into());
        let exported: Value = serde_json::from_str(&export(&ic, ExportOptions::default())).unwrap();
        assert_eq!(
            exported["variable"],
            json!([{"key": "token", "value": "", "type": "secret"}])
        );
        assert!(!exported.to_string().contains("mine"));
        let with_secrets: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
        assert!(
            !with_secrets.to_string().contains("mine"),
            "Postman has no current value to write"
        );
    }

    #[test]
    fn row_descriptions_survive_an_export_and_a_second_import() {
        let once = export(&import_one(DESCRIBED), WITH_SECRETS);
        let exported: Value = serde_json::from_str(&once).unwrap();
        assert_eq!(exported["variable"][0]["description"], "Where to send");
        let search = &find_item(&exported["item"], "Search").unwrap()["request"];
        assert_eq!(search["header"][0]["description"], "Trace id");
        assert_eq!(search["url"]["query"][0]["description"], "Search text");
        assert_eq!(search["body"]["urlencoded"][0]["description"], "Field a");
        let upload = &find_item(&exported["item"], "Upload").unwrap()["request"];
        assert_eq!(upload["body"]["formdata"][1]["description"], "The image");

        let again = import_one(&once);
        assert_eq!(
            request(&again, "Search").params[0].description,
            "Search text"
        );
        assert_eq!(
            request(&again, "Upload").form_data_fields[0].description,
            "Free text"
        );
    }

    #[test]
    fn rows_without_a_description_export_without_the_key() {
        let exported: Value = serde_json::from_str(&export(&storefront(), WITH_SECRETS)).unwrap();
        let text = exported.to_string();
        assert!(!text.contains("\"description\":\"\""));
    }

    fn strip_ids(mut value: Value) -> Value {
        match &mut value {
            Value::Object(map) => {
                map.remove("_postman_id");
                map.values_mut().for_each(|v| *v = strip_ids(v.take()));
            }
            Value::Array(items) => items.iter_mut().for_each(|v| *v = strip_ids(v.take())),
            _ => {}
        }
        value
    }

    #[test]
    fn what_was_kept_for_a_deleted_request_is_not_written_back() {
        let (_, outcome) = scripted();
        let mut ic = outcome.collections.into_iter().next().unwrap();
        ic.groups[0].requests.retain(|r| r.name != "Get order");
        let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
        assert!(find_item(&exported["item"], "Get order").is_none());
        assert!(
            !exported.to_string().contains("Found"),
            "its saved example went with it"
        );
    }

    #[test]
    fn a_collection_with_nothing_extra_exports_as_before() {
        let ic = import_one(r#"{"info": {"name": "c"}, "item": []}"#);
        assert!(ic.collection.passthrough.is_empty());
        let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
        assert!(exported.get("variable").is_none() && exported.get("event").is_none());
    }
}
