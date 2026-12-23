//! Running saved requests one after another, as `rustman-cli run` and the
//! app's collection runner do: each request inherits its auth, runs the
//! script chain of its collection and folders, and what its scripts set
//! carries over to the requests after it.

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};

use crate::baseline::{BaselineResult, Snapshot, compare, snapshot};
use crate::contract::ContractHandle;
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::{AppEnvironment, layered_with_globals};
use crate::domain::group::{Group, inherited_auth};
use crate::domain::model::{Request, Scripts};
use crate::domain::request::HttpMethod;
use crate::domain::variable::{Variable, apply_script_changes};
use crate::iteration::Iteration;
use crate::run::{Clock, HttpTransport, Run, Runner};
use crate::script::{FetchHandle, Next, ScriptHost};
use crate::script_chain::{Listen, build_chain, variable_pairs};

/// The shortest timeout a request may set for itself; shorter ones use the
/// run's.
const MIN_OWN_TIMEOUT: Duration = Duration::from_secs(1);

/// What a run does with each response besides checking it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BaselineMode {
    #[default]
    Off,
    Record,
    Check,
}

/// What lives for a whole run: the environment, the globals, each
/// collection's variables, and the global scripts.
#[derive(Debug, Clone)]
pub struct Batch {
    pub env: AppEnvironment,
    pub globals: Vec<Variable>,
    /// Each collection's variables as the run changed them, by collection id,
    /// from the first request of that collection on.
    pub collection_vars: HashMap<String, Vec<Variable>>,
    pub global_scripts: Scripts,
    /// The data row this pass reads, over the environment's variables.
    pub iteration: Option<Iteration>,
    /// What scripts send `pm.sendRequest` through.
    pub fetch: FetchHandle,
    /// Each collection's API contract, by collection id.
    pub contracts: HashMap<String, ContractHandle>,
    pub baseline: BaselineMode,
    /// The recorded responses to compare with, by request id.
    pub baselines: HashMap<String, Snapshot>,
    /// What a recording run took, in the order the requests ran.
    pub recorded: Vec<Snapshot>,
}

/// One request's run, and how it is reported.
#[derive(Debug, Clone)]
pub struct Step {
    pub outcome: Outcome,
    pub run: Run,
    pub baseline: Option<BaselineStep>,
}

/// How a response stood against its baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineStep {
    pub result: Option<BaselineResult>,
    pub current: Snapshot,
}

impl Batch {
    /// A run in `env`, with no globals, collection variables or global
    /// scripts yet.
    pub fn new(env: AppEnvironment) -> Self {
        Self {
            env,
            globals: Vec::new(),
            collection_vars: HashMap::new(),
            global_scripts: Scripts::default(),
            iteration: None,
            fetch: FetchHandle::default(),
            contracts: HashMap::new(),
            baseline: BaselineMode::Off,
            baselines: HashMap::new(),
            recorded: Vec::new(),
        }
    }

    /// Sends `saved`, a request of `collection` among `groups`, through
    /// `runner` (or a copy with the request's own timeout), and carries what
    /// its scripts set into this batch.
    pub async fn run_step<T, C>(
        &mut self,
        runner: &Runner<T, C>,
        host: &impl ScriptHost,
        collection: &Collection,
        groups: &[Group],
        saved: &SavedRequest,
    ) -> Step
    where
        T: HttpTransport + Clone,
        C: Clock + Clone,
    {
        let group_id = saved.group_id.as_deref();
        let parent_auth = inherited_auth(collection, groups, group_id);
        let mut request = Request::from(saved.clone());
        request.auth = request.auth.resolved_against(&parent_auth);

        let vars = self
            .collection_vars
            .entry(collection.id.clone())
            .or_insert_with(|| collection.variables.clone());
        let mut current = collection.clone();
        current.variables.clone_from(vars);
        let chain = |global: &str, listen| {
            let mut chain = build_chain(global, &current, groups, group_id, listen);
            chain.globals = variable_pairs(&self.globals);
            chain.secrets.add_variables(&self.globals);
            chain.iteration.clone_from(&self.iteration);
            chain.fetch = self.fetch.clone();
            chain.contract = self.contracts.get(&current.id).cloned().unwrap_or_default();
            chain
        };
        let pre = chain(&self.global_scripts.pre_request, Listen::PreRequest);
        let test = chain(&self.global_scripts.test, Listen::Test);

        let mut scope = layered_with_globals(&self.globals, &current.variables, Some(&self.env))
            .unwrap_or_else(|| self.env.clone());
        if let Some(iteration) = &self.iteration {
            scope.variables.extend(iteration.data.iter().cloned());
        }
        let before = scope.variables.clone();
        let own_timeout = saved
            .timeout_ms
            .map(Duration::from_millis)
            .filter(|own| *own >= MIN_OWN_TIMEOUT);
        let own = match (own_timeout, saved.retry) {
            (None, None) => None,
            (timeout, retry) => {
                let mut own = timeout.map_or_else(|| runner.clone(), |t| runner.with_timeout(t));
                if let Some(retry) = retry {
                    own = own.with_retry(retry);
                }
                Some(own)
            }
        };
        let run = own
            .as_ref()
            .unwrap_or(runner)
            .run(host, &pre, &test, request, Some(&mut scope))
            .await;

        apply_script_changes(vars, &run.pre_request.collection_vars);
        apply_script_changes(vars, &run.tests.collection_vars);
        apply_script_changes(&mut self.globals, &run.pre_request.globals);
        apply_script_changes(&mut self.globals, &run.tests.globals);
        let url = run.request.resolve(Some(&scope)).full_url();
        let unresolved = run.request.unresolved(Some(&scope));
        self.env.variables.extend(
            scope
                .variables
                .iter()
                .filter(|(k, v)| before.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        let mut outcome = Outcome::new(&saved.name, url, &run);
        outcome.unresolved = unresolved;
        outcome.iteration = self.iteration.as_ref().map(|i| i.index + 1);
        let baseline = self.baseline_step(collection, saved, &run, &mut outcome);
        Step {
            outcome,
            run,
            baseline,
        }
    }

    fn baseline_step(
        &mut self,
        collection: &Collection,
        saved: &SavedRequest,
        run: &Run,
        outcome: &mut Outcome,
    ) -> Option<BaselineStep> {
        let response = run.response.as_ref()?;
        if self.baseline == BaselineMode::Off
            || run.skipped()
            || response.error.is_some()
            || response.status == 0
        {
            return None;
        }
        let current = snapshot(&saved.id, response, &collection.baseline_rules);
        if self.baseline == BaselineMode::Record {
            self.recorded.push(current.clone());
            return Some(BaselineStep {
                result: None,
                current,
            });
        }
        let result = self
            .baselines
            .get(&saved.id)
            .map(|recorded| compare(recorded, response, &collection.baseline_rules));
        let (name, passed) = match &result {
            Some(result) => (result.summary(), result.is_match()),
            None => ("baseline: none recorded for this request".to_owned(), false),
        };
        if !passed {
            outcome.passed = false;
        }
        outcome.tests.push(TestOutcome { name, passed });
        Some(BaselineStep { result, current })
    }
}

/// The order a run takes through its requests: one after another, unless a
/// script jumps or stops it.
#[derive(Debug, Clone)]
pub struct Plan {
    keys: Vec<(String, String)>,
    cursor: usize,
    steps: usize,
    stopped: bool,
}

impl Plan {
    /// Each request's `(id, name)`, in listed order.
    pub fn new(keys: Vec<(String, String)>) -> Self {
        Self {
            keys,
            cursor: 0,
            steps: 0,
            stopped: false,
        }
    }

    /// The most requests a run sends, so a script that jumps back to itself
    /// ends.
    fn limit(&self) -> usize {
        self.keys.len().saturating_mul(10)
    }

    /// The index of the request to send now, `None` when the run is over.
    pub fn advance(&mut self) -> Result<Option<usize>, String> {
        if self.cursor >= self.keys.len() {
            return Ok(None);
        }
        if self.steps >= self.limit() {
            return Err(format!(
                "stopped after {} requests: a script keeps jumping around (limit is 10 times the request count)",
                self.steps
            ));
        }
        self.steps += 1;
        self.cursor += 1;
        Ok(Some(self.cursor - 1))
    }

    /// Follows what the request just sent chose.
    pub fn follow(&mut self, next: Option<&Next>) -> Result<(), String> {
        match next {
            None => Ok(()),
            Some(Next::Stop) => {
                self.cursor = self.keys.len();
                self.stopped = true;
                Ok(())
            }
            Some(Next::Jump(target)) => {
                let found = self
                    .keys
                    .iter()
                    .position(|(_, name)| name == target)
                    .or_else(|| self.keys.iter().position(|(id, _)| id == target))
                    .ok_or_else(|| format!("setNextRequest: no request is called '{target}'"))?;
                self.cursor = found;
                Ok(())
            }
        }
    }

    /// A script ended the run early.
    pub fn stopped_by_script(&self) -> bool {
        self.stopped
    }
}

/// How one request went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub name: String,
    pub method: &'static str,
    pub url: String,
    /// `0` when no response came back.
    pub status: u16,
    pub duration_ms: u64,
    pub size: usize,
    /// Why nothing came back, or why a script didn't run to the end.
    pub error: Option<String>,
    pub tests: Vec<TestOutcome>,
    /// `{{names}}` sent as written because nothing defined them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<String>,
    /// The one-based pass of a data-driven run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iteration: Option<usize>,
    /// A pre-request script ended the request before it was sent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
    /// Times the request was sent, when it was sent again after a failure.
    #[serde(skip_serializing_if = "is_single_attempt")]
    pub attempts: u32,
    pub passed: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_single_attempt(attempts: &u32) -> bool {
    *attempts <= 1
}

/// [`Outcome`] as read back: its method is a name, and only the methods
/// Rustman sends are accepted.
#[derive(Deserialize)]
struct OutcomeFields {
    name: String,
    method: String,
    url: String,
    status: u16,
    duration_ms: u64,
    size: usize,
    error: Option<String>,
    tests: Vec<TestOutcome>,
    #[serde(default)]
    unresolved: Vec<String>,
    #[serde(default)]
    iteration: Option<usize>,
    #[serde(default)]
    skipped: bool,
    #[serde(default)]
    attempts: u32,
    passed: bool,
}

impl<'de> Deserialize<'de> for Outcome {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        OutcomeFields::deserialize(deserializer)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl TryFrom<OutcomeFields> for Outcome {
    type Error = String;

    fn try_from(fields: OutcomeFields) -> Result<Self, String> {
        let method = HttpMethod::all()
            .iter()
            .map(HttpMethod::as_str)
            .find(|known| *known == fields.method)
            .ok_or_else(|| format!("unknown HTTP method {}", fields.method))?;
        Ok(Self {
            name: fields.name,
            method,
            url: fields.url,
            status: fields.status,
            duration_ms: fields.duration_ms,
            size: fields.size,
            error: fields.error,
            tests: fields.tests,
            unresolved: fields.unresolved,
            iteration: fields.iteration,
            skipped: fields.skipped,
            attempts: fields.attempts,
            passed: fields.passed,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
}

impl Outcome {
    /// A request fails when nothing came back, a script failed, its status
    /// is 400 or more, or one of its tests failed.
    pub fn new(name: &str, url: String, run: &Run) -> Self {
        let response = run.response.clone().unwrap_or_default();
        let error = response
            .error
            .or_else(|| run.pre_request.error.clone())
            .or_else(|| run.tests.error.clone());
        let tests: Vec<TestOutcome> = run
            .tests
            .tests
            .iter()
            .map(|t| TestOutcome {
                name: t.name.clone(),
                passed: t.passed,
            })
            .collect();
        Self {
            name: name.to_owned(),
            method: run.request.method.as_str(),
            url,
            status: response.status,
            duration_ms: response.duration_ms,
            size: response.body_size,
            attempts: response.attempts,
            skipped: run.skipped(),
            passed: run.skipped()
                || (error.is_none() && response.status < 400 && tests.iter().all(|t| t.passed)),
            error,
            tests,
            unresolved: Vec::new(),
            iteration: None,
        }
    }

    /// Fails the request when it was sent with an undefined `{{name}}`.
    #[must_use]
    pub fn strict(mut self) -> Self {
        if !self.unresolved.is_empty() {
            self.passed = false;
        }
        self
    }
}

/// How many of `outcomes` failed.
pub fn failures(outcomes: &[Outcome]) -> usize {
    outcomes.iter().filter(|o| !o.passed).count()
}

/// A run's outcomes as `rustman-cli run --json` prints them.
#[derive(Debug, Serialize)]
pub struct Report<'a> {
    pub requests: &'a [Outcome],
    pub total: usize,
    pub failed: usize,
}

impl<'a> Report<'a> {
    pub fn of(outcomes: &'a [Outcome]) -> Self {
        Self {
            requests: outcomes,
            total: outcomes.len(),
            failed: failures(outcomes),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::ready;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::domain::headers::Headers;
    use crate::domain::request::KeyValue;
    use crate::domain::resolved::ResolvedRequest;
    use crate::run::{BodySize, Response, SendOptions, TransportError};
    use crate::script::tests::{FakeHost, set_env};

    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    #[derive(Clone)]
    struct Echo;

    impl HttpTransport for Echo {
        fn send(
            &self,
            request: ResolvedRequest<'_>,
            _options: &SendOptions,
        ) -> impl Future<Output = Result<Response, TransportError>> + Send {
            let token = request
                .headers
                .get("x-token")
                .unwrap_or_default()
                .to_owned();
            ready(Ok(Response {
                status: if token.is_empty() { 401 } else { 200 },
                reason: String::new(),
                headers: Headers::default(),
                body: token.into_bytes(),
                truncated: false,
                size: BodySize::default(),
                redirects: Vec::new(),
                sent: None,
                attempts: 1,
                timings: None,
                grpc: None,
            }))
        }
    }

    #[derive(Clone, Default)]
    struct Still(Cell<u64>);

    impl Clock for Still {
        fn now(&self) -> Duration {
            Duration::from_millis(self.0.get())
        }
    }

    fn env() -> AppEnvironment {
        AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: HashMap::new(),
            is_active: true,
            ..Default::default()
        }
    }

    fn saved(collection: &Collection, name: &str, token: &str) -> SavedRequest {
        let mut request = SavedRequest::new_in(collection.id.clone(), name.into());
        request.url = "http://api.test/x".into();
        request.headers = vec![KeyValue {
            key: "X-Token".into(),
            value: token.into(),
            ..KeyValue::new_empty()
        }];
        request
    }

    #[test]
    fn what_one_request_s_scripts_set_the_next_one_sends() {
        let collection = Collection::new("c".into());
        let mut login = saved(&collection, "login", "");
        login.test_script = "set token".into();
        let profile = saved(&collection, "profile", "{{token}}");
        let runner = Runner::with_clock(Echo, Still::default(), SendOptions::default());
        let host = FakeHost {
            effects: vec![("set token", vec![set_env("token", "t0k")])],
            ..FakeHost::default()
        };
        let mut batch = Batch::new(env());

        let first = block_on(batch.run_step(&runner, &host, &collection, &[], &login));
        let second = block_on(batch.run_step(&runner, &host, &collection, &[], &profile));

        assert_eq!(first.outcome.status, 401);
        assert!(!first.outcome.passed);
        assert_eq!(second.outcome.status, 200);
        assert_eq!(second.run.response.unwrap().body, "t0k");
        assert_eq!(batch.env.variables["token"], "t0k");
        assert_eq!(failures(&[first.outcome, second.outcome.clone()]), 1);
        assert!(second.outcome.unresolved.is_empty());
    }

    #[test]
    fn checks_extract_for_the_next_request_and_a_failed_check_fails_the_request() {
        use crate::checks::{Check, Extractor, Op, Subject, VariableScope};
        let collection = Collection::new("c".into());
        let mut login = saved(&collection, "login", "");
        login.checks.rules = vec![Check::new(Subject::Status, Op::Equals, "401")];
        login.checks.extractors = vec![Extractor::new(
            Subject::Status,
            VariableScope::Environment,
            "code",
        )];
        let profile = saved(&collection, "profile", "{{code}}");
        let mut strict = saved(&collection, "strict", "x");
        strict.checks.rules = vec![Check::new(Subject::Status, Op::Equals, "500")];
        let runner = Runner::with_clock(Echo, Still::default(), SendOptions::default());
        let host = FakeHost::default();
        let mut batch = Batch::new(env());

        let first = block_on(batch.run_step(&runner, &host, &collection, &[], &login));
        let second = block_on(batch.run_step(&runner, &host, &collection, &[], &profile));
        let third = block_on(batch.run_step(&runner, &host, &collection, &[], &strict));

        assert!(first.outcome.tests.iter().all(|t| t.passed));
        assert_eq!(second.run.response.unwrap().body, "401");
        assert_eq!(batch.env.variables["code"], "401");
        assert!(!third.outcome.passed);
        assert_eq!(third.outcome.tests[0].name, "status equals 500 (got 200)");
    }

    #[test]
    fn a_recording_run_takes_snapshots_and_a_checking_run_compares_with_them() {
        let collection = Collection::new("c".into());
        let same = saved(&collection, "same", "a");
        let changed = saved(&collection, "changed", "b");
        let unrecorded = saved(&collection, "unrecorded", "c");
        let runner = Runner::with_clock(Echo, Still::default(), SendOptions::default());
        let host = FakeHost::default();

        let mut recording = Batch::new(env());
        recording.baseline = BaselineMode::Record;
        for request in [&same, &changed] {
            let step = block_on(recording.run_step(&runner, &host, &collection, &[], request));
            assert!(step.outcome.passed);
            assert!(step.outcome.tests.is_empty());
            assert!(step.baseline.unwrap().result.is_none());
        }
        assert_eq!(recording.recorded.len(), 2);

        let mut checking = Batch::new(env());
        checking.baseline = BaselineMode::Check;
        checking.baselines = recording
            .recorded
            .iter()
            .map(|snapshot| (snapshot.request_id.clone(), snapshot.clone()))
            .collect();
        let mut drifted = changed.clone();
        drifted.headers[0].value = "z".into();

        let kept = block_on(checking.run_step(&runner, &host, &collection, &[], &same));
        let moved = block_on(checking.run_step(&runner, &host, &collection, &[], &drifted));
        let none = block_on(checking.run_step(&runner, &host, &collection, &[], &unrecorded));

        assert!(kept.outcome.passed);
        assert_eq!(
            kept.outcome.tests[0].name,
            "baseline: matches the recorded response"
        );
        assert!(!moved.outcome.passed);
        assert_eq!(
            moved.outcome.tests[0].name,
            "baseline: body changed (+1 -1 lines)"
        );
        assert!(!moved.baseline.unwrap().result.unwrap().is_match());
        assert!(!none.outcome.passed);
        assert_eq!(
            none.outcome.tests[0].name,
            "baseline: none recorded for this request"
        );
    }

    fn plan(names: &[&str]) -> Plan {
        Plan::new(
            names
                .iter()
                .map(|n| (format!("id-{n}"), (*n).to_owned()))
                .collect(),
        )
    }

    fn order(plan: &mut Plan, choices: &[(&str, Next)]) -> Result<Vec<usize>, String> {
        let mut seen = Vec::new();
        while let Some(index) = plan.advance()? {
            seen.push(index);
            let name = ["A", "B", "C"][index];
            let choice = choices
                .iter()
                .find(|(from, _)| *from == name)
                .map(|(_, n)| n);
            plan.follow(choice)?;
        }
        Ok(seen)
    }

    #[test]
    fn a_plan_runs_in_order_and_jumps_by_name_or_id_and_stops() {
        assert_eq!(order(&mut plan(&["A", "B", "C"]), &[]), Ok(vec![0, 1, 2]));
        let jump = [("A", Next::Jump("C".into()))];
        assert_eq!(order(&mut plan(&["A", "B", "C"]), &jump), Ok(vec![0, 2]));
        let by_id = [("A", Next::Jump("id-C".into()))];
        assert_eq!(order(&mut plan(&["A", "B", "C"]), &by_id), Ok(vec![0, 2]));
        let stop = [("A", Next::Stop)];
        let mut stopped = plan(&["A", "B", "C"]);
        assert_eq!(order(&mut stopped, &stop), Ok(vec![0]));
        assert!(stopped.stopped_by_script());
        let missing = [("A", Next::Jump("nope".into()))];
        assert!(
            order(&mut plan(&["A", "B", "C"]), &missing)
                .unwrap_err()
                .contains("nope")
        );
    }

    #[test]
    fn a_self_loop_ends_with_the_guard_error() {
        let again = [("A", Next::Jump("A".into()))];
        let error = order(&mut plan(&["A", "B", "C"]), &again).unwrap_err();
        assert!(error.contains("stopped after 30 requests"), "{error}");
    }

    #[test]
    fn an_undefined_name_is_reported_and_fails_only_under_strict() {
        let collection = Collection::new("c".into());
        let request = saved(&collection, "r", "{{missing}}");
        let runner = Runner::with_clock(Echo, Still::default(), SendOptions::default());
        let host = FakeHost::default();
        let step = block_on(Batch::new(env()).run_step(&runner, &host, &collection, &[], &request));
        assert_eq!(step.outcome.unresolved, ["missing"]);
        assert!(
            step.outcome.passed,
            "the literal text was sent and answered"
        );
        assert!(!step.outcome.clone().strict().passed);
        let outcomes = [step.outcome];
        let report = serde_json::to_value(Report::of(&outcomes)).unwrap();
        assert_eq!(report["requests"][0]["unresolved"][0], "missing");
        assert_eq!(
            (report["total"].as_u64(), report["failed"].as_u64()),
            (Some(1), Some(0))
        );
    }

    #[test]
    fn each_pass_reads_its_data_row_without_leaking_it_into_the_environment() {
        let collection = Collection::new("c".into());
        let request = saved(&collection, "profile", "{{user}}");
        let runner = Runner::with_clock(Echo, Still::default(), SendOptions::default());
        let host = FakeHost::default();
        let mut batch = Batch::new(env());
        batch.env.variables.insert("user".into(), "from-env".into());
        let mut bodies = Vec::new();
        for (index, user) in ["ann", "bob"].into_iter().enumerate() {
            batch.iteration = Some(Iteration {
                index,
                count: 2,
                data: vec![("user".into(), user.into())],
            });
            let step = block_on(batch.run_step(&runner, &host, &collection, &[], &request));
            assert_eq!(step.outcome.iteration, Some(index + 1));
            bodies.push(step.run.response.unwrap().body);
        }
        assert_eq!(bodies, ["ann", "bob"]);
        assert_eq!(batch.env.variables["user"], "from-env");
        batch.iteration = None;
        let step = block_on(batch.run_step(&runner, &host, &collection, &[], &request));
        assert_eq!(step.run.response.unwrap().body, "from-env");
        assert_eq!(step.outcome.iteration, None);
        let json = serde_json::to_value(&step.outcome).unwrap();
        assert!(json.get("iteration").is_none());
    }
}
