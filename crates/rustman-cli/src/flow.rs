use std::io::{self, Write};

use rustman_core::batch::{Batch, Outcome};
use rustman_core::domain::group::{Group, ImportedCollection};
use rustman_core::flow::{
    self, Flow, FlowEvent, FlowSummary, NodeId, NodeResult, Port, Severity, validate,
};

use crate::args::FlowArgs;
use crate::{Scripting, report, runner, source};

/// Runs one flow, reporting each step as it finishes, and returns whether it
/// went through.
pub(crate) fn flow(args: &FlowArgs) -> Result<bool, String> {
    let options = &args.run;
    let loaded = source::load(options)?;
    let (ic, flow) = pick(&loaded.collections, &args.flow)?;
    let requests: Vec<_> = ic.all_requests().into_iter().cloned().collect();
    let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
    let problems = validate(flow, &requests);
    let name_of = |id: &NodeId| flow.node(id).map_or("", |node| node.name.as_str());
    for problem in &problems {
        let place = problem.node.as_ref().map_or("", name_of);
        eprintln!("rustman-cli: {place}: {}", problem.message);
    }
    if problems.iter().any(|p| p.severity == Severity::Error) {
        return Err(format!("the flow '{}' cannot run as it is", flow.name));
    }

    let (runner, fetch) = runner(options)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;
    let host = Scripting {
        enabled: options.scripts,
    };
    let mut batch = Batch::new(loaded.env);
    batch.fetch = fetch;
    batch.contracts = loaded.contracts;
    batch.globals = loaded.globals;
    batch.global_scripts = loaded.global;

    let mut out = io::stdout().lock();
    let mut written = Ok(());
    let mut outcomes = Vec::new();
    let summary = runtime.block_on(flow::run(
        flow,
        &mut batch,
        &runner,
        &host,
        &ic.collection,
        &groups,
        &requests,
        tokio::time::sleep,
        |event| {
            let FlowEvent::NodeFinished {
                node, result, port, ..
            } = event
            else {
                return;
            };
            let step = step(flow, &node, result, port, options.strict);
            if !options.json && written.is_ok() {
                written = print(&mut out, name_of(&node), &step);
            }
            if let Step::Request(outcome) | Step::Failed(outcome) = step {
                outcomes.push(*outcome);
            }
        },
    ));
    let output_error = |e: io::Error| format!("cannot write the results: {e}");
    written.map_err(output_error)?;
    if summary.end == flow::FlowEnd::StepCap {
        outcomes.push(failure(&flow.name, why(flow, &summary)));
    }
    if options.json {
        report::json(&mut out, &outcomes)
    } else {
        report::summary(&mut out, &outcomes)
    }
    .map_err(output_error)?;
    out.flush().map_err(output_error)?;
    if !summary.passed() {
        eprintln!("rustman-cli: {}", why(flow, &summary));
    }
    let suites = vec![flow.name.clone(); outcomes.len()];
    report::write_files(&options.reporters, &suites, &outcomes)?;
    Ok(summary.passed() && report::failures(&outcomes) == 0)
}

fn why(flow: &Flow, summary: &FlowSummary) -> String {
    summary.problem(flow).unwrap_or_default()
}

fn pick<'a>(
    collections: &'a [ImportedCollection],
    wanted: &str,
) -> Result<(&'a ImportedCollection, &'a Flow), String> {
    let all = || {
        collections
            .iter()
            .flat_map(|ic| ic.flows.iter().map(move |flow| (ic, flow)))
    };
    let mut matches = all().filter(|(_, flow)| flow.id == wanted || flow.name == wanted);
    match (matches.next(), matches.next()) {
        (Some(found), None) => Ok(found),
        (Some(_), Some(_)) => Err(format!(
            "more than one flow is called '{wanted}'; use its id"
        )),
        (None, _) => {
            let names: Vec<&str> = all().map(|(_, flow)| flow.name.as_str()).collect();
            Err(if names.is_empty() {
                "the collection has no flows".to_owned()
            } else {
                format!(
                    "no flow is called '{wanted}'; there is {}",
                    names.join(", ")
                )
            })
        }
    }
}

enum Step {
    Request(Box<Outcome>),
    /// A step other than a request that failed, as the reports list it.
    Failed(Box<Outcome>),
    Other(String),
}

fn step(flow: &Flow, node: &NodeId, result: NodeResult, port: Option<Port>, strict: bool) -> Step {
    let label = match result {
        NodeResult::Request(sent) => {
            let mut outcome = sent.outcome;
            let is_handled = port.is_some_and(|port| flow.target(node, port).is_some());
            outcome.passed |= is_handled;
            return Step::Request(Box::new(if strict { outcome.strict() } else { outcome }));
        }
        NodeResult::Failed(message) => {
            let name = flow.node(node).map_or("", |node| node.name.as_str());
            return Step::Failed(Box::new(failure(name, message)));
        }
        NodeResult::Condition(verdict) => verdict.to_string(),
        NodeResult::Each { index, total } => format!("{}/{total}", index + 1),
        NodeResult::Delay => "waited".to_owned(),
        NodeResult::Variables => "set".to_owned(),
        NodeResult::Script | NodeResult::Done => "done".to_owned(),
        NodeResult::Stop => "stop".to_owned(),
    };
    Step::Other(label)
}

fn failure(name: &str, error: String) -> Outcome {
    Outcome {
        name: name.to_owned(),
        method: "FLOW",
        url: String::new(),
        status: 0,
        duration_ms: 0,
        size: 0,
        error: Some(error),
        tests: Vec::new(),
        unresolved: Vec::new(),
        iteration: None,
        skipped: false,
        attempts: 1,
        passed: false,
    }
}

/// Steps without a request line up under the statuses of those with one.
fn print(out: &mut impl Write, name: &str, step: &Step) -> io::Result<()> {
    match step {
        Step::Request(outcome) | Step::Failed(outcome) => report::line(out, outcome),
        Step::Other(label) => writeln!(out, "{label:<6} {:>8}  {:>9}  {name}", "-", "-"),
    }
}
