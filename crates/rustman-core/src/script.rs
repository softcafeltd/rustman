//! Pre-request and test scripts, run through a [`ScriptHost`] whatever
//! language implements it.
//!
//! Each phase runs the global script, then the request's own. A script's
//! effects are applied when it ends: environment changes at once, so the next
//! script reads them, and everything else collected in a [`ScriptsOutcome`].

use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::domain::collection::SavedRequest;
use crate::domain::environment::AppEnvironment;
use crate::domain::model::{BodyKind, Request};
use crate::domain::request::{HttpMethod, KeyValue, reconcile_url_params};
use crate::domain::response::HttpResponse;
use crate::leaks::KnownSecrets;

/// What a script can read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptInput {
    pub env: Vec<(String, String)>,
    /// The request's enabled headers before it is sent; the response's after.
    pub headers: Vec<(String, String)>,
    pub cookies: Vec<(String, String)>,
    /// The request body, in both phases.
    pub body: String,
    pub url: String,
    pub response: Option<ScriptResponse>,
    pub method: String,
    /// The request's enabled headers, in both phases (`headers` holds the
    /// response's in the test phase).
    pub request_headers: Vec<(String, String)>,
    pub collection_vars: Vec<(String, String)>,
    pub globals: Vec<(String, String)>,
    pub iteration: Option<crate::iteration::Iteration>,
    pub fetch: FetchHandle,
}

/// A request a script sends with `pm.sendRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// How long the exchange may take: what is left of the script's own deadline.
    pub timeout: Duration,
}

/// Sends the requests scripts make, blocking until the response is in.
/// Scripts run on their own threads, so blocking is fine.
pub trait ScriptFetch: Send + Sync {
    fn fetch(&self, request: FetchRequest) -> Result<ScriptResponse, String>;
}

/// The fetch port a script run may use, if any. All handles compare equal:
/// what a script can do is not part of what it reads.
#[derive(Clone, Default)]
pub struct FetchHandle(Option<Arc<dyn ScriptFetch>>);

impl FetchHandle {
    pub fn new(fetch: Arc<dyn ScriptFetch>) -> Self {
        Self(Some(fetch))
    }

    pub fn get(&self) -> Option<&Arc<dyn ScriptFetch>> {
        self.0.as_ref()
    }
}

impl fmt::Debug for FetchHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "FetchHandle(set)"
        } else {
            "FetchHandle(none)"
        })
    }
}

impl PartialEq for FetchHandle {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for FetchHandle {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptResponse {
    pub status: u16,
    pub body: String,
    pub reason: String,
    pub time_ms: u64,
    pub timings: Option<crate::domain::response::Timings>,
    pub headers: Vec<(String, String)>,
    /// The replies of a gRPC call.
    pub messages: Vec<serde_json::Value>,
}

/// Something a script asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    SetEnv {
        name: String,
        value: String,
    },
    SetHeader {
        name: String,
        value: String,
    },
    SetBody(String),
    Test {
        name: String,
        passed: bool,
    },
    Log(String),
    UnsetEnv(String),
    SetCollectionVar {
        name: String,
        value: String,
    },
    UnsetCollectionVar(String),
    SetGlobal {
        name: String,
        value: String,
    },
    UnsetGlobal(String),
    SetUrl(String),
    SetMethod(String),
    RemoveHeader(String),
    /// `Some(name)` jumps to that request in a run, `None` ends the run.
    NextRequest(Option<String>),
    SkipRequest,
}

/// Where a run goes after the request whose script chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// The request with this name, or failing that this id.
    Jump(String),
    Stop,
}

/// Why a script didn't run to the end, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError(String);

impl ScriptError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for ScriptError {}

/// A script that runs before the request's own, with the name errors give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainScript {
    pub label: String,
    pub source: String,
}

/// The scripts of one phase that run before the request's own (the global
/// one, then the collection's and its folders'), and the collection's
/// variables as the scripts see them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptChain {
    pub scripts: Vec<ChainScript>,
    pub collection_vars: Vec<(String, String)>,
    pub globals: Vec<(String, String)>,
    pub iteration: Option<crate::iteration::Iteration>,
    pub fetch: FetchHandle,
    /// Checked against the response by the test phase's last step.
    pub contract: crate::contract::ContractHandle,
    /// Masked in what the scripts log.
    pub secrets: crate::leaks::KnownSecrets,
}

impl ScriptChain {
    /// A chain of the one script `source`, labelled `label`.
    pub fn single(label: &str, source: &str) -> Self {
        Self {
            scripts: vec![ChainScript {
                label: label.to_owned(),
                source: source.to_owned(),
            }],
            collection_vars: Vec::new(),
            globals: Vec::new(),
            iteration: None,
            fetch: FetchHandle::default(),
            contract: crate::contract::ContractHandle::default(),
            secrets: crate::leaks::KnownSecrets::default(),
        }
    }
}

/// Something that runs a script and reports what it asked for.
pub trait ScriptHost {
    fn run(&self, source: &str, input: ScriptInput) -> Result<Vec<Effect>, ScriptError>;
}

/// The host of a build without a script engine: a script that is not blank
/// fails with a message saying so, and blank ones never reach it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DisabledHost;

impl ScriptHost for DisabledHost {
    fn run(&self, _source: &str, _input: ScriptInput) -> Result<Vec<Effect>, ScriptError> {
        Err(ScriptError::new(
            "this build has no JavaScript engine (compiled without the `js-scripts` feature)",
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
}

/// What a phase's scripts did, together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptsOutcome {
    /// Headers set, in order, to add to the outgoing request.
    pub headers: Vec<(String, String)>,
    /// The body last set, to send instead of the request's.
    pub body: Option<String>,
    pub tests: Vec<TestResult>,
    pub logs: Vec<String>,
    /// Whether a script changed the environment, which then needs saving.
    pub env_changed: bool,
    /// Collection variables set (`Some`) or unset (`None`), in order, for
    /// the caller to apply to the collection.
    pub collection_vars: Vec<(String, Option<String>)>,
    /// Global variables set (`Some`) or unset (`None`), in order, for the
    /// caller to apply to the workspace's globals.
    pub globals: Vec<(String, Option<String>)>,
    /// The URL last set, to send to instead of the request's.
    pub url: Option<String>,
    pub method: Option<HttpMethod>,
    /// Headers to take off the outgoing request, in order.
    pub removed_headers: Vec<String>,
    /// Where the run goes next, as the last script that chose set it.
    pub next: Option<Next>,
    /// A pre-request script asked not to send the request.
    pub skipped: bool,
    /// `"<script> error: <why>"` for the script that failed. The scripts
    /// after it didn't run, and its own effects were dropped.
    pub error: Option<String>,
}

impl ScriptsOutcome {
    fn mask(&mut self, secrets: &KnownSecrets) {
        for text in self.logs.iter_mut().chain(&mut self.error) {
            *text = secrets.mask(text);
        }
    }

    fn mask_credentials_of(&mut self, request: &Request) {
        if self.logs.is_empty() && self.error.is_none() {
            return;
        }
        let mut secrets = KnownSecrets::default();
        secrets.add_request(&SavedRequest::from(request.clone()));
        self.mask(&secrets);
    }

    /// Sets the headers the scripts set on `request`, and makes the body
    /// they set the one it sends.
    fn apply_to(&self, request: &mut Request) {
        for name in &self.removed_headers {
            request
                .headers
                .retain(|row| !(row.enabled && row.key.eq_ignore_ascii_case(name)));
        }
        for (name, value) in &self.headers {
            set_header(&mut request.headers, name, value);
        }
        if let Some(url) = &self.url {
            let (url, params) = reconcile_url_params(url, &request.params);
            request.url = url;
            request.params = params;
        }
        if let Some(method) = &self.method {
            request.method = method.clone();
        }
        if let Some(body) = &self.body {
            request.body.text.clone_from(body);
            // The text is the whole body now: a GraphQL request's whole
            // document, and a body at all for one that had none or a form.
            request.body.kind = match request.body.kind {
                BodyKind::Json | BodyKind::GraphQl => BodyKind::Json,
                kind @ (BodyKind::Xml | BodyKind::Html | BodyKind::JavaScript) => kind,
                BodyKind::None
                | BodyKind::Text
                | BodyKind::Form
                | BodyKind::UrlEncoded
                | BodyKind::Binary => BodyKind::Text,
            };
        }
    }
}

/// Gives the enabled header rows named `name`, in any case, the one
/// `value`: the first of them takes it, under `name`, and the others go. A
/// header the request doesn't send yet is added as a new row.
fn set_header(rows: &mut Vec<KeyValue>, name: &str, value: &str) {
    let named = |row: &KeyValue| row.enabled && row.key.eq_ignore_ascii_case(name);
    let Some(first) = rows.iter().position(named) else {
        rows.push(KeyValue {
            id: uuid::Uuid::new_v4().to_string(),
            key: name.to_owned(),
            value: value.to_owned(),
            enabled: true,
            description: String::new(),
        });
        return;
    };
    let mut index = 0;
    rows.retain(|row| {
        index += 1;
        index - 1 == first || !named(row)
    });
    let row = &mut rows[first];
    name.clone_into(&mut row.key);
    value.clone_into(&mut row.value);
}

impl ScriptInput {
    /// What a pre-request script reads: the request about to be resolved,
    /// so `{{variables}}` are still unfilled, and the body it would send.
    pub fn pre_request(request: &Request, env: Option<&AppEnvironment>) -> Self {
        Self {
            env: env_pairs(env),
            headers: enabled_pairs(&request.headers),
            cookies: cookie_pairs(request),
            body: request.resolve(None).body.sent_text(),
            url: request.url.clone(),
            response: None,
            method: request.method.as_str().to_owned(),
            request_headers: enabled_pairs(&request.headers),
            collection_vars: Vec::new(),
            globals: Vec::new(),
            iteration: None,
            fetch: FetchHandle::default(),
        }
    }

    /// Test scripts read the response's headers, but the request's body and
    /// URL as `env` fills them in: `body()` answers "what did I send".
    pub fn test(request: &Request, env: Option<&AppEnvironment>, response: &HttpResponse) -> Self {
        Sent::of(request, env).input(request, env, response)
    }
}

/// The URL and body text a request went out with.
struct Sent {
    url: String,
    body: String,
}

impl Sent {
    fn of(request: &Request, env: Option<&AppEnvironment>) -> Self {
        let resolved = request.resolve(env);
        Self {
            url: resolved.full_url(),
            body: resolved.body.sent_text(),
        }
    }

    fn input(
        &self,
        request: &Request,
        env: Option<&AppEnvironment>,
        response: &HttpResponse,
    ) -> ScriptInput {
        ScriptInput {
            env: env_pairs(env),
            headers: response
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            cookies: cookie_pairs(request),
            body: self.body.clone(),
            url: self.url.clone(),
            response: Some(ScriptResponse {
                status: response.code(),
                body: response.body.clone(),
                reason: response.status_text.clone(),
                time_ms: response.duration_ms,
                timings: response.timings,
                messages: response
                    .grpc
                    .as_ref()
                    .map_or_else(Vec::new, |grpc| grpc.replies(&response.body)),
                headers: response
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            }),
            method: request.method.as_str().to_owned(),
            request_headers: enabled_pairs(&request.headers),
            collection_vars: Vec::new(),
            globals: Vec::new(),
            iteration: None,
            fetch: FetchHandle::default(),
        }
    }
}

/// Runs the global pre-request script, then `request`'s own, and unless one
/// failed applies the headers and body they set to `request`, which is then
/// ready to resolve and send.
pub fn prepare(
    host: &impl ScriptHost,
    chain: &ScriptChain,
    request: &mut Request,
    env: Option<&mut AppEnvironment>,
) -> ScriptsOutcome {
    let mut outcome = run_pre_request(host, chain, request, env);
    outcome.mask_credentials_of(request);
    if outcome.error.is_none() {
        outcome.apply_to(request);
    }
    outcome
}

/// The pre-request scripts in order; the second sees the headers and body
/// the first set.
fn run_pre_request(
    host: &impl ScriptHost,
    chain: &ScriptChain,
    request: &Request,
    env: Option<&mut AppEnvironment>,
) -> ScriptsOutcome {
    let scripts = labelled(chain, "Pre-request script", &request.scripts.pre_request);
    run_scripts(host, &scripts, chain, env, |done, env| {
        if done.headers.is_empty() && done.body.is_none() {
            return ScriptInput::pre_request(request, env);
        }
        let mut so_far = request.clone();
        done.apply_to(&mut so_far);
        ScriptInput::pre_request(&so_far, env)
    })
}

/// Runs the global test script, then `request`'s own, against `response`.
/// `request` is the one that was sent, as [`prepare`] left it.
pub fn run_tests(
    host: &impl ScriptHost,
    chain: &ScriptChain,
    request: &Request,
    response: &HttpResponse,
    mut env: Option<&mut AppEnvironment>,
) -> ScriptsOutcome {
    let scripts = labelled(chain, "Test script", &request.scripts.test);
    // As sent, before a test script changes a variable it was sent with.
    let sent = Sent::of(request, env.as_deref());
    let mut outcome = run_scripts(host, &scripts, chain, env.as_deref_mut(), |_, env| {
        sent.input(request, env, response)
    });
    outcome.mask_credentials_of(request);
    crate::checks::apply(&request.checks, response, env, &mut outcome);
    crate::contract::apply(
        &chain.contract,
        request.method.as_str(),
        &sent.url,
        response,
        &mut outcome,
    );
    outcome
}

/// Runs the non-blank `scripts` in order until one fails, each with the
/// input `input` builds from what ran before it and the environment as it
/// left it.
fn run_scripts(
    host: &impl ScriptHost,
    scripts: &[(&str, &str)],
    chain: &ScriptChain,
    mut env: Option<&mut AppEnvironment>,
    mut input: impl FnMut(&ScriptsOutcome, Option<&AppEnvironment>) -> ScriptInput,
) -> ScriptsOutcome {
    let mut outcome = ScriptsOutcome::default();
    let mut secrets = chain.secrets.clone();
    if let Some(env) = env.as_deref() {
        secrets.add_environment(env);
    }
    for (label, source) in scripts.iter().filter(|(_, s)| !s.trim().is_empty()) {
        let mut script_input = input(&outcome, env.as_deref());
        script_input.collection_vars = vars_after(&chain.collection_vars, &outcome.collection_vars);
        script_input.globals = vars_after(&chain.globals, &outcome.globals);
        script_input.iteration.clone_from(&chain.iteration);
        script_input.fetch = chain.fetch.clone();
        let effects = match host.run(source, script_input) {
            Ok(effects) => effects,
            Err(e) => {
                outcome.error = Some(format!("{label} error: {e}"));
                break;
            }
        };
        for effect in effects {
            match effect {
                Effect::SetEnv { name, value } => {
                    if let Some(env) = env.as_deref_mut() {
                        env.variables.insert(name, value);
                        outcome.env_changed = true;
                    }
                }
                Effect::SetHeader { name, value } => outcome.headers.push((name, value)),
                Effect::SetBody(body) => outcome.body = Some(body),
                Effect::Test { name, passed } => outcome.tests.push(TestResult { name, passed }),
                Effect::Log(text) => outcome.logs.push(text),
                Effect::UnsetEnv(name) => {
                    if let Some(env) = env.as_deref_mut()
                        && env.variables.remove(&name).is_some()
                    {
                        outcome.env_changed = true;
                    }
                }
                Effect::SetCollectionVar { name, value } => {
                    outcome.collection_vars.push((name, Some(value)));
                }
                Effect::UnsetCollectionVar(name) => outcome.collection_vars.push((name, None)),
                Effect::SetGlobal { name, value } => outcome.globals.push((name, Some(value))),
                Effect::UnsetGlobal(name) => outcome.globals.push((name, None)),
                Effect::SetUrl(url) => outcome.url = Some(url),
                Effect::SetMethod(method) => match method.parse() {
                    Ok(method) => outcome.method = Some(method),
                    Err(e) => outcome.logs.push(format!("pm.request.method: {e}")),
                },
                Effect::RemoveHeader(name) => outcome.removed_headers.push(name),
                Effect::NextRequest(name) => {
                    outcome.next = Some(name.map_or(Next::Stop, Next::Jump));
                }
                Effect::SkipRequest => outcome.skipped = true,
            }
        }
    }
    if let Some(env) = env.as_deref() {
        secrets.add_environment(env);
    }
    outcome.mask(&secrets);
    outcome
}

/// The chain's scripts, then the request's own `source` under `own`.
fn labelled<'a>(chain: &'a ScriptChain, own: &'a str, source: &'a str) -> Vec<(&'a str, &'a str)> {
    chain
        .scripts
        .iter()
        .map(|s| (s.label.as_str(), s.source.as_str()))
        .chain(std::iter::once((own, source)))
        .collect()
}

/// `vars` with the changes scripts made so far applied in order.
fn vars_after(
    vars: &[(String, String)],
    changes: &[(String, Option<String>)],
) -> Vec<(String, String)> {
    let mut out = vars.to_vec();
    for (name, value) in changes {
        out.retain(|(key, _)| key != name);
        if let Some(value) = value {
            out.push((name.clone(), value.clone()));
        }
    }
    out
}

fn env_pairs(env: Option<&AppEnvironment>) -> Vec<(String, String)> {
    env.map(|e| {
        e.variables
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    })
    .unwrap_or_default()
}

fn enabled_pairs(rows: &[KeyValue]) -> Vec<(String, String)> {
    rows.iter()
        .filter(|kv| kv.enabled && !kv.key.is_empty())
        .map(|kv| (kv.key.clone(), kv.value.clone()))
        .collect()
}

/// The structured cookies, then the ones in the raw `Cookie` string under
/// Auth: a browser's `Cookie:` header is naturally pasted there, and
/// `cookie()` should find its names too.
fn cookie_pairs(request: &Request) -> Vec<(String, String)> {
    let mut pairs = enabled_pairs(&request.script_cookies);
    pairs.extend(request.auth.cookie.cookies.split(';').filter_map(|part| {
        let (name, value) = part.split_once('=')?;
        let name = name.trim();
        (!name.is_empty()).then(|| (name.to_owned(), value.trim().to_owned()))
    }));
    pairs
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::domain::collection::SavedRequest;

    /// Answers each script by name with canned effects, and records the
    /// input each one was given. A script named `fail` fails.
    #[derive(Default)]
    pub(crate) struct FakeHost {
        pub(crate) effects: Vec<(&'static str, Vec<Effect>)>,
        pub(crate) inputs: RefCell<Vec<(String, ScriptInput)>>,
    }

    impl ScriptHost for FakeHost {
        fn run(&self, source: &str, input: ScriptInput) -> Result<Vec<Effect>, ScriptError> {
            self.inputs.borrow_mut().push((source.to_owned(), input));
            if source == "fail" {
                return Err(ScriptError::new("line 1: boom"));
            }
            Ok(self
                .effects
                .iter()
                .find(|(name, _)| *name == source)
                .map(|(_, effects)| effects.clone())
                .unwrap_or_default())
        }
    }

    pub(crate) fn set_env(name: &str, value: &str) -> Effect {
        Effect::SetEnv {
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    pub(crate) fn set_header(name: &str, value: &str) -> Effect {
        Effect::SetHeader {
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    fn pre(source: &str) -> ScriptChain {
        ScriptChain::single("Global pre-request script", source)
    }

    fn tst(source: &str) -> ScriptChain {
        ScriptChain::single("Global test script", source)
    }

    pub(crate) fn env() -> AppEnvironment {
        AppEnvironment {
            id: "e".into(),
            name: "e".into(),
            variables: [("token".to_owned(), "old".to_owned())].into(),
            is_active: true,
            ..Default::default()
        }
    }

    fn request(pre_request: &str, test: &str) -> Request {
        let mut request: Request = SavedRequest::new_in("c".into(), "r".into()).into();
        request.scripts.pre_request = pre_request.to_owned();
        request.scripts.test = test.to_owned();
        request.body.kind = BodyKind::Text;
        request.body.text = "typed".to_owned();
        request
    }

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

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn logs_and_errors_mask_secrets_from_every_scope() {
        let host = FakeHost {
            effects: vec![
                (
                    "global",
                    vec![
                        Effect::Log("env-secret chain-secret typed-token".into()),
                        set_env("token", "rotated-secret"),
                        Effect::Log("now rotated-secret".into()),
                    ],
                ),
                ("own", vec![Effect::Log("plain".into())]),
            ],
            ..FakeHost::default()
        };
        let mut chain = pre("global");
        chain.secrets.add("api_key", "chain-secret");
        let mut env = env();
        env.variables.insert("token".into(), "env-secret".into());
        env.secret.insert("token".into());
        let mut sent = request("own", "");
        sent.headers = vec![row("Authorization", "Bearer typed-token", true)];
        let mask = crate::leaks::MASK;
        assert_eq!(
            prepare(&host, &chain, &mut sent, Some(&mut env)).logs,
            [
                format!("{mask} {mask} {mask}"),
                format!("now {mask}"),
                "plain".to_owned()
            ]
        );
        assert_eq!(env.variables["token"], "rotated-secret", "only logs change");
    }

    /// `set_header` sets the header: every enabled row of that name, in any
    /// case, becomes the one value, where the first of them was.
    #[test]
    fn set_header_replaces_the_rows_of_that_name_in_place() {
        let host = FakeHost {
            effects: vec![
                ("global", vec![set_header("x-token", "new")]),
                ("own", vec![set_header("X-Added", "1")]),
            ],
            ..FakeHost::default()
        };
        let mut sent = request("own", "");
        sent.headers = vec![
            row("Accept", "*/*", true),
            row("X-Token", "old", true),
            row("X-TOKEN", "older", true),
            row("X-Token", "off", false),
        ];

        assert_eq!(prepare(&host, &pre("global"), &mut sent, None).error, None);

        assert_eq!(
            host.inputs.borrow()[1].1.headers,
            pairs(&[("Accept", "*/*"), ("x-token", "new")]),
            "the next script reads the value set"
        );
        assert_eq!(
            rows(&sent.headers),
            [
                ("Accept", "*/*", true),
                ("x-token", "new", true),
                ("X-Token", "off", false),
                ("X-Added", "1", true)
            ]
        );
    }

    /// The body a script sets is the one sent, whatever the request had;
    /// `body()` reads the body that goes out.
    #[test]
    fn set_body_sends_that_body_and_body_reads_what_is_sent() {
        use crate::domain::model::Body;
        let host = FakeHost {
            effects: vec![("global", vec![Effect::SetBody("{\"a\": 1}".into())])],
            ..FakeHost::default()
        };
        for kind in [
            BodyKind::None,
            BodyKind::Form,
            BodyKind::UrlEncoded,
            BodyKind::Binary,
            BodyKind::Text,
        ] {
            let mut sent = request("own", "");
            sent.body.kind = kind;
            prepare(&host, &pre("global"), &mut sent, None);
            assert_eq!(sent.body.effective(), Body::Text("{\"a\": 1}"), "{kind:?}");
        }
        let mut graphql = request("own", "");
        graphql.body.kind = BodyKind::GraphQl;
        graphql.body.text = "{ me }".into();
        assert_eq!(
            ScriptInput::pre_request(&graphql, None).body,
            r#"{"query":"{ me }"}"#
        );
        prepare(&host, &pre("global"), &mut graphql, None);
        assert_eq!(
            graphql.body.effective(),
            Body::Json("{\"a\": 1}"),
            "the whole document"
        );

        let mut none = request("", "");
        none.body.kind = BodyKind::None;
        assert_eq!(
            ScriptInput::pre_request(&none, None).body,
            "",
            "nothing is sent"
        );
    }

    /// In a test script, `body()` and `url()` are what went out, with the
    /// `{{variables}}` filled in as they were sent.
    #[test]
    fn test_scripts_read_the_sent_body_and_url_with_variables_filled_in() {
        let host = FakeHost {
            effects: vec![("global", vec![set_env("token", "changed")])],
            ..FakeHost::default()
        };
        let mut sent = request("", "own");
        sent.url = "{{host}}/items?t={{token}}".into();
        sent.params = vec![row("t", "{{token}}", true)];
        sent.body.kind = BodyKind::Json;
        sent.body.text = "{\"token\": \"{{token}}\"}".into();
        let mut env = env();
        env.variables
            .insert("host".into(), "api.example.com".into());

        run_tests(
            &host,
            &tst("global"),
            &sent,
            &HttpResponse::default(),
            Some(&mut env),
        );

        let inputs = host.inputs.borrow();
        let own = &inputs[1].1;
        assert_eq!(own.url, "https://api.example.com/items?t=old");
        assert_eq!(
            own.body, "{\"token\": \"old\"}",
            "as sent, before the global test script's change"
        );
    }

    #[test]
    fn the_collections_contract_checks_the_response_in_the_test_phase() {
        use crate::contract::{Contract, ContractHandle};
        use crate::domain::api_spec::SpecFormat;

        let mut chain = tst("");
        chain.contract = ContractHandle::new(Contract::new(
            SpecFormat::OpenApi3,
            serde_json::json!({"openapi": "3.0.0", "paths": {"/pets": {"get": {"responses": {"200": {
                "description": "ok",
                "content": {"application/json": {"schema": {"type": "object", "required": ["id"]}}}
            }}}}}}),
        ));
        let mut sent = request("", "");
        sent.method = HttpMethod::Get;
        sent.url = "https://api.test/pets".into();
        let mut response = HttpResponse {
            status: 200,
            body: "{}".into(),
            ..HttpResponse::default()
        };
        response
            .headers
            .insert("content-type".into(), "application/json".into());

        let outcome = run_tests(&FakeHost::default(), &chain, &sent, &response, None);
        assert_eq!(outcome.tests.len(), 1);
        assert!(!outcome.tests[0].passed);
        assert!(
            outcome.tests[0]
                .name
                .starts_with("contract: GET /pets: /: "),
            "{}",
            outcome.tests[0].name
        );

        response.body = r#"{"id": 1}"#.into();
        let outcome = run_tests(&FakeHost::default(), &chain, &sent, &response, None);
        assert!(
            outcome.tests.iter().all(|t| t.passed),
            "{:?}",
            outcome.tests
        );

        let outcome = run_tests(&FakeHost::default(), &tst(""), &sent, &response, None);
        assert!(outcome.tests.is_empty(), "no contract, no tests");

        let failed = HttpResponse {
            error: Some("refused".into()),
            ..HttpResponse::default()
        };
        let outcome = run_tests(&FakeHost::default(), &chain, &sent, &failed, None);
        assert!(
            outcome.tests.is_empty(),
            "a request without a response has nothing to check"
        );
    }

    #[test]
    fn the_request_script_sees_what_the_global_one_set() {
        let host = FakeHost {
            effects: vec![(
                "global",
                vec![
                    set_env("token", "new"),
                    set_header("X-A", "1"),
                    Effect::SetBody("from global".into()),
                    Effect::Log("hi".into()),
                ],
            )],
            ..FakeHost::default()
        };
        let mut env = env();

        let outcome = run_pre_request(&host, &pre("global"), &request("own", ""), Some(&mut env));

        let inputs = host.inputs.borrow();
        let (_, own) = &inputs[1];
        assert_eq!(own.env, [("token".to_owned(), "new".to_owned())]);
        assert_eq!(own.headers, [("X-A".to_owned(), "1".to_owned())]);
        assert_eq!(own.body, "from global");
        assert_eq!(
            inputs[0].1.body, "typed",
            "the global script saw the typed body"
        );
        assert!(outcome.env_changed && outcome.error.is_none());
        assert_eq!(outcome.logs, ["hi"]);
        assert_eq!(env.variables["token"], "new");
    }

    #[test]
    fn a_failing_script_stops_the_phase_and_names_itself() {
        let host = FakeHost {
            effects: vec![("global", vec![set_env("token", "new")])],
            ..FakeHost::default()
        };
        let mut env = env();

        let outcome = run_pre_request(&host, &pre("global"), &request("fail", ""), Some(&mut env));
        assert_eq!(
            outcome.error.as_deref(),
            Some("Pre-request script error: line 1: boom")
        );
        assert!(outcome.env_changed, "the global script's change stands");

        let outcome = run_tests(
            &host,
            &tst("fail"),
            &request("", "never"),
            &HttpResponse::default(),
            None,
        );
        assert_eq!(
            outcome.error.as_deref(),
            Some("Global test script error: line 1: boom")
        );
        assert_eq!(
            host.inputs.borrow().len(),
            3,
            "the request's test script didn't run"
        );
    }

    #[test]
    fn blank_scripts_do_not_run_and_no_environment_takes_no_changes() {
        let host = FakeHost {
            effects: vec![("own", vec![set_env("token", "new")])],
            ..FakeHost::default()
        };
        let outcome = run_pre_request(&host, &pre("  \n"), &request("own", ""), None);
        assert_eq!(host.inputs.borrow().len(), 1);
        assert!(!outcome.env_changed);
    }

    #[test]
    fn test_scripts_read_the_response_and_the_request_body() {
        let host = FakeHost {
            effects: vec![(
                "own",
                vec![Effect::Test {
                    name: "ok".into(),
                    passed: true,
                }],
            )],
            ..FakeHost::default()
        };
        let mut response = HttpResponse {
            status: 201,
            body: "made".into(),
            ..HttpResponse::default()
        };
        response.headers.insert("x-id".into(), "7".into());

        let outcome = run_tests(&host, &tst(""), &request("", "own"), &response, None);

        let input = &host.inputs.borrow()[0].1;
        assert_eq!(input.headers, [("x-id".to_owned(), "7".to_owned())]);
        assert_eq!(input.body, "typed");
        assert_eq!(
            input.response,
            Some(ScriptResponse {
                status: 201,
                body: "made".into(),
                headers: vec![("x-id".to_owned(), "7".to_owned())],
                ..ScriptResponse::default()
            })
        );
        assert_eq!(
            outcome.tests,
            [TestResult {
                name: "ok".into(),
                passed: true
            }]
        );
    }

    #[test]
    fn cookies_come_from_the_list_and_the_raw_cookie_string() {
        let mut request = request("", "");
        request.script_cookies = vec![KeyValue {
            id: "1".into(),
            key: "session".into(),
            value: "abc".into(),
            enabled: true,
            description: String::new(),
        }];
        request.auth.cookie.cookies = "a=1; =skip; b = 2 ;junk".into();
        assert_eq!(
            ScriptInput::pre_request(&request, None).cookies,
            [
                ("session".to_owned(), "abc".to_owned()),
                ("a".to_owned(), "1".to_owned()),
                ("b".to_owned(), "2".to_owned())
            ]
        );
    }

    #[test]
    fn a_failed_phase_leaves_the_request_as_it_was() {
        let host = FakeHost {
            effects: vec![("global", vec![set_header("X-A", "1")])],
            ..FakeHost::default()
        };
        let mut sent = request("own", "");
        assert!(
            prepare(&host, &pre("global"), &mut sent, None)
                .error
                .is_none()
        );
        assert_eq!(sent.headers.len(), 1);

        let mut failed = request("fail", "");
        assert!(
            prepare(&host, &pre("global"), &mut failed, None)
                .error
                .is_some()
        );
        assert!(failed.headers.is_empty());
    }

    #[test]
    fn script_changes_apply_to_the_outgoing_request() {
        let outcome = ScriptsOutcome {
            headers: vec![("X-A".into(), "1".into())],
            body: Some("swapped".into()),
            ..ScriptsOutcome::default()
        };
        let mut request = request("", "");
        outcome.apply_to(&mut request);
        assert_eq!(request.body.text, "swapped");
        assert_eq!(
            (request.headers[0].key.as_str(), request.headers[0].enabled),
            ("X-A", true)
        );
    }
}
