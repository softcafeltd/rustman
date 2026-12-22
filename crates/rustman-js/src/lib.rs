mod native;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use boa_engine::{Context, Source};
use rustman_core::script::{Effect, ScriptError, ScriptHost, ScriptInput, ScriptResponse};
use rustman_core::sse;
use serde_json::{Value, json};

const PRELUDE: &str = include_str!("prelude.js");
const LOOP_ITERATION_LIMIT: u64 = 5_000_000;
const RECURSION_LIMIT: usize = 256;
const WORKER_STACK_BYTES: usize = 16 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, Default)]
pub struct JsHost;

impl ScriptHost for JsHost {
    fn run(&self, source: &str, input: ScriptInput) -> Result<Vec<Effect>, ScriptError> {
        let input_fetch = input.fetch.clone();
        let input = input_json(&input).to_string();
        let source = source.to_owned();
        let fetch = input_fetch.clone();
        let started = Instant::now();
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("rustman-js".to_owned())
            .stack_size(WORKER_STACK_BYTES)
            .spawn(move || {
                native::install_fetch(fetch, started, DEADLINE);
                let _ = sender.send(evaluate(&source, &input));
            })
            .map_err(|e| ScriptError::new(format!("cannot start the script thread: {e}")))?;
        match receiver.recv_timeout(DEADLINE) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(ScriptError::new(format!(
                "the script ran for more than {} seconds and was stopped",
                DEADLINE.as_secs()
            ))),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(ScriptError::new("the script engine stopped unexpectedly"))
            }
        }
    }
}

fn pairs(rows: &[(String, String)]) -> Value {
    Value::Array(rows.iter().map(|(k, v)| json!([k, v])).collect())
}

/// The events of a `text/event-stream` response; of any other, none.
fn stream_events(response: &ScriptResponse) -> Vec<Value> {
    let is_stream = response.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && sse::is_event_stream(value)
    });
    if !is_stream {
        return Vec::new();
    }
    sse::parse(&response.body)
        .iter()
        .map(|event| json!({ "event": event.name(), "data": event.data, "id": event.id }))
        .collect()
}

fn input_json(input: &ScriptInput) -> Value {
    let response_headers = |rows: &[(String, String)]| pairs(rows);
    let (request_headers, response) = match &input.response {
        Some(response) => (
            &input.request_headers,
            json!({
                "status": response.status,
                "reason": response.reason,
                "timeMs": response.time_ms,
                "timings": response.timings.map(|t| json!({
                    "dns": t.dns_us.map(|us| us as f64 / 1000.0),
                    "connect": t.connect_us.map(|us| us as f64 / 1000.0),
                    "ttfb": t.ttfb_us as f64 / 1000.0,
                    "download": t.download_us as f64 / 1000.0,
                })),
                "events": stream_events(response),
                "messages": response.messages,
                "body": response.body,
                "headers": response_headers(&response.headers),
            }),
        ),
        None => (&input.headers, Value::Null),
    };
    json!({
        "phase": if input.response.is_some() { "test" } else { "prerequest" },
        "env": pairs(&input.env),
        "collectionVariables": pairs(&input.collection_vars),
        "globals": pairs(&input.globals),
        "cookies": pairs(&input.cookies),
        "iteration": input.iteration.as_ref().map(|i| json!({
            "index": i.index,
            "count": i.count,
            "data": pairs(&i.data),
        })),
        "request": {
            "method": input.method,
            "url": input.url,
            "body": input.body,
            "headers": pairs(request_headers),
        },
        "response": response,
    })
}

fn evaluate(source: &str, input: &str) -> Result<Vec<Effect>, ScriptError> {
    let mut context = Context::default();
    let limits = context.runtime_limits_mut();
    limits.set_loop_iteration_limit(LOOP_ITERATION_LIMIT);
    limits.set_recursion_limit(RECURSION_LIMIT);
    native::register(&mut context).map_err(|e| ScriptError::new(format!("setup: {e}")))?;

    let bootstrap = format!(
        "globalThis.__input = {};",
        serde_json::to_string(input).expect("a string is always JSON")
    );
    for (label, code) in [("setup", bootstrap.as_str()), ("setup", PRELUDE)] {
        context
            .eval(Source::from_bytes(code))
            .map_err(|e| ScriptError::new(format!("{label}: {e}")))?;
    }
    context
        .eval(Source::from_bytes(source))
        .map_err(|e| ScriptError::new(e.to_string()))?;
    let finished = context
        .eval(Source::from_bytes("__finish()"))
        .map_err(|e| ScriptError::new(e.to_string()))?;
    let text = finished
        .to_string(&mut context)
        .map_err(|e| ScriptError::new(e.to_string()))?
        .to_std_string_escaped();
    effects(&text)
}

fn effects(text: &str) -> Result<Vec<Effect>, ScriptError> {
    let list: Vec<Value> = serde_json::from_str(text)
        .map_err(|e| ScriptError::new(format!("the script's results are unreadable: {e}")))?;
    let field = |effect: &Value, key: &str| {
        effect
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Ok(list
        .iter()
        .filter_map(|effect| {
            Some(match effect.get("t")?.as_str()? {
                "env" => Effect::SetEnv {
                    name: field(effect, "name"),
                    value: field(effect, "value"),
                },
                "unset_env" => Effect::UnsetEnv(field(effect, "name")),
                "collection" => Effect::SetCollectionVar {
                    name: field(effect, "name"),
                    value: field(effect, "value"),
                },
                "unset_collection" => Effect::UnsetCollectionVar(field(effect, "name")),
                "global" => Effect::SetGlobal {
                    name: field(effect, "name"),
                    value: field(effect, "value"),
                },
                "unset_global" => Effect::UnsetGlobal(field(effect, "name")),
                "header" => Effect::SetHeader {
                    name: field(effect, "name"),
                    value: field(effect, "value"),
                },
                "remove_header" => Effect::RemoveHeader(field(effect, "name")),
                "url" => Effect::SetUrl(field(effect, "value")),
                "method" => Effect::SetMethod(field(effect, "value")),
                "body" => Effect::SetBody(field(effect, "value")),
                "test" => Effect::Test {
                    name: field(effect, "name"),
                    passed: effect
                        .get("passed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                },
                "log" => Effect::Log(field(effect, "text")),
                "next" => Effect::NextRequest(
                    effect
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                ),
                "skip" => Effect::SkipRequest,
                _ => return None,
            })
        })
        .collect())
}
