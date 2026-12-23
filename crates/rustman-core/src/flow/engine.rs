use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::time::Duration;

use serde_json::Value;

use super::{Assignment, Flow, NodeId, NodeKind, Port};
use crate::batch::{Batch, Outcome, Step};
use crate::checks::{Check, Checks, VariableScope, evaluate};
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::{AppEnvironment, layered_with_globals};
use crate::domain::group::Group;
use crate::domain::model::Request;
use crate::domain::response::HttpResponse;
use crate::domain::variable::{Variable, VariableKind, apply_script_changes};
use crate::json_path::JsonPath;
use crate::run::{Clock, HttpTransport, Runner};
use crate::script::{ScriptChain, ScriptHost, prepare};
use crate::template::substitute;

pub const STEP_CAP: usize = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub struct RequestResult {
    pub outcome: Outcome,
    /// `None` when nothing was sent.
    pub response: Option<HttpResponse>,
    pub logs: Vec<String>,
}

/// A variable a node set, or removed when it has no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableChange {
    pub scope: VariableScope,
    pub name: String,
    pub value: Option<String>,
    pub secret: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeResult {
    Request(Box<RequestResult>),
    Condition(bool),
    Delay,
    Variables,
    Each { index: usize, total: usize },
    Done,
    Script,
    Stop,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum FlowEvent {
    NodeStarted(NodeId),
    NodeFinished {
        node: NodeId,
        result: NodeResult,
        port: Option<Port>,
        changed: Vec<VariableChange>,
    },
    Done(FlowSummary),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowEnd {
    Finished,
    Stopped,
    UnhandledFailure {
        node: NodeId,
    },
    Error {
        node: Option<NodeId>,
        message: String,
    },
    StepCap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSummary {
    pub steps: usize,
    pub end: FlowEnd,
}

impl FlowSummary {
    pub fn passed(&self) -> bool {
        matches!(self.end, FlowEnd::Finished | FlowEnd::Stopped)
    }

    /// Why the run of `flow` did not go through.
    pub fn problem(&self, flow: &Flow) -> Option<String> {
        let name = |id: &NodeId| {
            flow.node(id)
                .map_or("Deleted node", |node| node.name.as_str())
        };
        match &self.end {
            FlowEnd::Finished | FlowEnd::Stopped => None,
            FlowEnd::UnhandledFailure { node } => Some(format!(
                "{} failed, and its fail port leads nowhere",
                name(node)
            )),
            FlowEnd::Error {
                node: Some(node),
                message,
            } => Some(format!("{}: {message}", name(node))),
            FlowEnd::Error { message, .. } => Some(message.clone()),
            FlowEnd::StepCap => Some(format!(
                "Ended after {} steps, the most a flow may take",
                self.steps
            )),
        }
    }
}

impl FlowEnd {
    /// An error names the node it happened in; any other end stays as it is.
    fn at(self, id: &NodeId) -> Self {
        match self {
            Self::Error { message, .. } => Self::Error {
                node: Some(id.clone()),
                message,
            },
            other => other,
        }
    }
}

struct Loop {
    items: Vec<String>,
    next: usize,
}

struct Finished {
    result: NodeResult,
    port: Option<Port>,
    end: Option<FlowEnd>,
}

impl Finished {
    fn through(result: NodeResult, port: Port) -> Self {
        Self {
            result,
            port: Some(port),
            end: None,
        }
    }

    fn sent(step: Step) -> Self {
        let port = if step.outcome.passed {
            Port::Ok
        } else {
            Port::Fail
        };
        let logs = step.run.pre_request.logs.into_iter();
        let result = RequestResult {
            outcome: step.outcome,
            response: step.run.response,
            logs: logs.chain(step.run.tests.logs).collect(),
        };
        Self::through(NodeResult::Request(Box::new(result)), port)
    }

    fn failed(message: String) -> Self {
        Self {
            result: NodeResult::Failed(message.clone()),
            port: None,
            end: Some(FlowEnd::Error {
                node: None,
                message,
            }),
        }
    }
}

fn holds(check: &Check, response: &HttpResponse) -> bool {
    let checks = Checks {
        rules: vec![check.clone()],
        extractors: Vec::new(),
    };
    evaluate(&checks, response)
        .tests
        .first()
        .is_some_and(|test| test.passed)
}

#[allow(clippy::too_many_arguments)]
pub async fn run<T, C, H, S, F>(
    flow: &Flow,
    batch: &mut Batch,
    runner: &Runner<T, C>,
    host: &H,
    collection: &Collection,
    groups: &[Group],
    requests: &[SavedRequest],
    pause: S,
    mut on_event: impl FnMut(FlowEvent),
) -> FlowSummary
where
    T: HttpTransport + Clone,
    C: Clock + Clone,
    H: ScriptHost,
    S: Fn(Duration) -> F,
    F: Future<Output = ()>,
{
    let mut loops: HashMap<NodeId, Loop> = HashMap::new();
    let mut last_response: Option<HttpResponse> = None;
    let mut current = flow.entry.clone();
    let mut steps = 0;
    let mut known = values(batch, collection);
    let end = loop {
        if steps >= STEP_CAP {
            break FlowEnd::StepCap;
        }
        let Some(node) = flow.node(&current) else {
            break FlowEnd::Error {
                node: None,
                message: "The flow points at a node that does not exist".to_owned(),
            };
        };
        steps += 1;
        on_event(FlowEvent::NodeStarted(node.id.clone()));
        let finished = match &node.kind {
            NodeKind::Request { request_id } => {
                match requests.iter().find(|request| &request.id == request_id) {
                    None => {
                        Finished::failed("The request this node sends no longer exists".to_owned())
                    }
                    Some(saved) => {
                        let step = batch
                            .run_step(runner, host, collection, groups, saved)
                            .await;
                        last_response.clone_from(&step.run.response);
                        Finished::sent(step)
                    }
                }
            }
            NodeKind::Condition { check } => {
                let verdict = last_response
                    .as_ref()
                    .is_some_and(|response| holds(check, response));
                Finished::through(
                    NodeResult::Condition(verdict),
                    if verdict { Port::True } else { Port::False },
                )
            }
            NodeKind::Delay { ms } => {
                pause(Duration::from_millis(*ms)).await;
                Finished::through(NodeResult::Delay, Port::Next)
            }
            NodeKind::SetVariables { assignments } => {
                set_variables(batch, collection, assignments);
                Finished::through(NodeResult::Variables, Port::Next)
            }
            NodeKind::ForEach {
                variable,
                path,
                item_var,
            } => for_each(
                &node.id, variable, path, item_var, &mut loops, batch, collection,
            ),
            NodeKind::Script { source } => match run_script(batch, host, collection, source) {
                Ok(()) => Finished::through(NodeResult::Script, Port::Next),
                Err(message) => Finished::failed(message),
            },
            NodeKind::Stop => Finished {
                result: NodeResult::Stop,
                port: None,
                end: Some(FlowEnd::Stopped),
            },
        };
        let Finished { result, port, end } = finished;
        let now = values(batch, collection);
        let changed = changes(&known, &now);
        known = now;
        on_event(FlowEvent::NodeFinished {
            node: node.id.clone(),
            result,
            port,
            changed,
        });
        if let Some(end) = end {
            break end.at(&node.id);
        }
        let Some(port) = port else {
            break FlowEnd::Finished;
        };
        match flow.target(&node.id, port) {
            Some(next) => current.clone_from(next),
            None if port == Port::Fail => {
                break FlowEnd::UnhandledFailure {
                    node: node.id.clone(),
                };
            }
            None => break FlowEnd::Finished,
        }
    };
    let summary = FlowSummary { steps, end };
    on_event(FlowEvent::Done(summary.clone()));
    summary
}

/// Each scope's variables, with whether they are secret, in the order of
/// [`VariableScope::ALL`].
type Values = [BTreeMap<String, (String, bool)>; 3];

fn values(batch: &Batch, collection: &Collection) -> Values {
    let listed = |variables: &[Variable]| {
        variables
            .iter()
            .map(|variable| {
                let is_secret = variable.kind == VariableKind::Secret;
                let value = variable.effective_value().to_owned();
                (variable.key.clone(), (value, is_secret))
            })
            .collect()
    };
    let own = batch
        .collection_vars
        .get(&collection.id)
        .map_or(collection.variables.as_slice(), Vec::as_slice);
    let env = &batch.env;
    [
        env.all_values()
            .map(|(name, value)| (name.clone(), (value.clone(), env.secret.contains(name))))
            .collect(),
        listed(own),
        listed(&batch.globals),
    ]
}

fn changes(before: &Values, after: &Values) -> Vec<VariableChange> {
    let mut changed = Vec::new();
    for ((scope, before), after) in VariableScope::ALL.into_iter().zip(before).zip(after) {
        let set = after
            .iter()
            .filter(|(name, now)| before.get(*name) != Some(*now))
            .map(|(name, (value, secret))| (name, Some(value.clone()), *secret));
        let removed = before
            .iter()
            .filter(|(name, _)| !after.contains_key(*name))
            .map(|(name, (_, secret))| (name, None, *secret));
        changed.extend(
            set.chain(removed)
                .map(|(name, value, secret)| VariableChange {
                    scope,
                    name: name.clone(),
                    value,
                    secret,
                }),
        );
    }
    changed
}

fn scope_of(batch: &Batch, collection: &Collection) -> AppEnvironment {
    let variables = batch
        .collection_vars
        .get(&collection.id)
        .map_or(collection.variables.as_slice(), Vec::as_slice);
    layered_with_globals(&batch.globals, variables, Some(&batch.env))
        .unwrap_or_else(|| batch.env.clone())
}

fn set_variable(
    batch: &mut Batch,
    collection: &Collection,
    scope: VariableScope,
    name: &str,
    value: String,
) {
    match scope {
        VariableScope::Environment => batch.env.put(name, value),
        VariableScope::Collection => {
            let variables = batch
                .collection_vars
                .entry(collection.id.clone())
                .or_insert_with(|| collection.variables.clone());
            apply_script_changes(variables, &[(name.to_owned(), Some(value))]);
        }
        VariableScope::Global => {
            apply_script_changes(&mut batch.globals, &[(name.to_owned(), Some(value))]);
        }
    }
}

fn set_variables(batch: &mut Batch, collection: &Collection, assignments: &[Assignment]) {
    for assignment in assignments {
        let name = assignment.name.trim();
        if name.is_empty() {
            continue;
        }
        let value = substitute(&assignment.template, Some(&scope_of(batch, collection)));
        set_variable(batch, collection, assignment.scope, name, value);
    }
}

fn item_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn for_each(
    node: &NodeId,
    variable: &str,
    path: &str,
    item_var: &str,
    loops: &mut HashMap<NodeId, Loop>,
    batch: &mut Batch,
    collection: &Collection,
) -> Finished {
    if !loops.contains_key(node) {
        let scope = scope_of(batch, collection);
        let Some(text) = scope.variables.get(variable.trim()) else {
            return Finished::failed(format!("The variable {variable} is not defined"));
        };
        let Ok(root) = serde_json::from_str::<Value>(text) else {
            return Finished::failed(format!("The variable {variable} does not hold JSON"));
        };
        let selector = match JsonPath::parse(path) {
            Ok(selector) => selector,
            Err(error) => return Finished::failed(format!("The JSONPath is not valid: {error}")),
        };
        let selection = selector.select(&root);
        let items: Vec<String> = match selection.items.as_slice() {
            [only] => match only.value {
                Value::Array(values) => values.iter().map(item_text).collect(),
                other => vec![item_text(other)],
            },
            many => many
                .iter()
                .map(|selected| item_text(selected.value))
                .collect(),
        };
        loops.insert(node.clone(), Loop { items, next: 0 });
    }
    let Some(state) = loops.get_mut(node) else {
        return Finished::failed("The loop state was lost".to_owned());
    };
    let total = state.items.len();
    if state.next >= total {
        loops.remove(node);
        return Finished::through(NodeResult::Done, Port::Done);
    }
    let item = state.items[state.next].clone();
    let index = state.next;
    state.next += 1;
    set_variable(
        batch,
        collection,
        VariableScope::Environment,
        item_var.trim(),
        item,
    );
    Finished::through(NodeResult::Each { index, total }, Port::Each)
}

fn run_script(
    batch: &mut Batch,
    host: &impl ScriptHost,
    collection: &Collection,
    source: &str,
) -> Result<(), String> {
    let mut request = Request::from(SavedRequest::new_in(
        collection.id.clone(),
        "script".to_owned(),
    ));
    source.clone_into(&mut request.scripts.pre_request);
    let outcome = prepare(
        host,
        &ScriptChain::default(),
        &mut request,
        Some(&mut batch.env),
    );
    if let Some(error) = outcome.error {
        return Err(error);
    }
    let variables = batch
        .collection_vars
        .entry(collection.id.clone())
        .or_insert_with(|| collection.variables.clone());
    apply_script_changes(variables, &outcome.collection_vars);
    apply_script_changes(&mut batch.globals, &outcome.globals);
    Ok(())
}
