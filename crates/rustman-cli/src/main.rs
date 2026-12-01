//! `rustman-cli`: sends the requests of a Rustman collection from the
//! command line, for scripts and CI.

mod args;
mod report;
mod source;

use std::collections::HashMap;
use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::environment::layered_with_globals;
use rustman_core::domain::group::{Group, ImportedCollection, inherited_auth};
use rustman_core::domain::variable::{Variable, apply_script_changes};
use rustman_core::script_chain::{Listen, build_chain, variable_pairs};
use rustman_core::domain::model::Request;
use rustman_core::run::{Runner, SendOptions};
use rustman_core::script::{Effect, ScriptError, ScriptHost, ScriptInput};
use rustman_http::{
    ClientCert, ClientOptions, ProxyOptions, ReqwestTransport, TlsOptions, try_build_client_with,
};
#[cfg(feature = "js-scripts")]
use rustman_js::JsHost as Engine;
#[cfg(not(feature = "js-scripts"))]
use rustman_core::script::DisabledHost as Engine;

use crate::args::{Command, RunOptions, USAGE};
use crate::report::Outcome;

fn main() -> ExitCode {
    match args::parse(std::env::args().skip(1)) {
        Ok(Command::Run(options)) => match run(&options) {
            Ok(0) => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("rustman-cli: {e}");
                ExitCode::from(2)
            }
        },
        Ok(Command::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("rustman-cli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rustman-cli: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The scripting engine, or nothing with `--no-scripts`.
struct Scripting {
    enabled: bool,
}

impl ScriptHost for Scripting {
    fn run(&self, source: &str, input: ScriptInput) -> Result<Vec<Effect>, ScriptError> {
        if self.enabled {
            Engine.run(source, input)
        } else {
            Ok(Vec::new())
        }
    }
}

/// The client `--insecure`, `--cacert`, `--cert`, `--key`, `--proxy` and
/// `--no-proxy` ask for.
fn client_options(options: &RunOptions) -> Result<ClientOptions, String> {
    let client_cert = match (&options.cert, &options.key) {
        (Some(cert_pem), Some(key_pem)) => Some(ClientCert {
            cert_pem: cert_pem.clone(),
            key_pem: key_pem.clone(),
        }),
        (None, None) => None,
        _ => return Err("--cert and --key go together".to_owned()),
    };
    Ok(ClientOptions {
        tls: TlsOptions {
            accept_invalid_certs: options.insecure,
            ..TlsOptions::default()
        },
        ca_pem: options.cacert.clone(),
        client_cert,
        proxy: options.proxy.as_ref().map(|url| ProxyOptions {
            url: url.clone(),
            bypass: options.no_proxy.clone(),
        }),
    })
}

/// The runner every request goes through unless it has its own timeout.
fn runner(options: &RunOptions) -> Result<Runner<ReqwestTransport>, String> {
    let client = try_build_client_with(&client_options(options)?)?;
    Ok(Runner::new(
        ReqwestTransport::new(client),
        SendOptions {
            timeout: options.timeout,
            ..SendOptions::default()
        },
    ))
}

/// Sends the requests in order, reporting each as it finishes, and returns
/// how many failed.
fn run(options: &RunOptions) -> Result<usize, String> {
    let loaded = source::load(options)?;
    let requests: Vec<(&SavedRequest, &ImportedCollection)> = loaded
        .collections
        .iter()
        .flat_map(|ic| {
            ic.all_requests()
                .into_iter()
                .map(move |request| (request, ic))
        })
        .filter(|(r, _)| {
            options
                .request
                .as_ref()
                .is_none_or(|wanted| r.id == *wanted || r.name == *wanted)
        })
        .collect();
    if requests.is_empty() {
        return Err(match &options.request {
            Some(wanted) => format!("no request is called '{wanted}'"),
            None => "the collection has no requests".to_owned(),
        });
    }

    let runner = runner(options)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;

    let output_error = |e: io::Error| format!("cannot write the results: {e}");
    let host = Scripting {
        enabled: options.scripts,
    };
    let mut env = loaded.env;
    let mut globals = loaded.globals;
    let mut out = io::stdout().lock();
    let mut outcomes = Vec::with_capacity(requests.len());
    let mut collection_vars: HashMap<String, Vec<Variable>> = HashMap::new();
    for (saved, ic) in requests {
        let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
        let parent_auth = inherited_auth(&ic.collection, &groups, saved.group_id.as_deref());
        let mut request = Request::from(saved.clone());
        request.auth = request.auth.resolved_against(&parent_auth);
        let vars = collection_vars
            .entry(ic.collection.id.clone())
            .or_insert_with(|| ic.collection.variables.clone());
        let mut collection = ic.collection.clone();
        collection.variables.clone_from(vars);
        let group_id = saved.group_id.as_deref();
        let chain = |global: &str, listen| build_chain(global, &collection, &groups, group_id, listen);
        let mut pre = chain(&loaded.global.pre_request, Listen::PreRequest);
        let mut test = chain(&loaded.global.test, Listen::Test);
        pre.globals = variable_pairs(&globals);
        test.globals = variable_pairs(&globals);
        let mut scope = layered_with_globals(&globals, &collection.variables, Some(&env))
            .unwrap_or_else(|| env.clone());
        let before = scope.variables.clone();
        let own_timeout = saved
            .timeout_ms
            .map(Duration::from_millis)
            .filter(|own| *own >= Duration::from_secs(1));
        let request_runner = own_timeout.map(|own| runner.with_timeout(own));
        let run = runtime.block_on(request_runner.as_ref().unwrap_or(&runner).run(
            &host,
            &pre,
            &test,
            request,
            Some(&mut scope),
        ));
        apply_script_changes(vars, &run.pre_request.collection_vars);
        apply_script_changes(vars, &run.tests.collection_vars);
        apply_script_changes(&mut globals, &run.pre_request.globals);
        apply_script_changes(&mut globals, &run.tests.globals);
        let url = run.request.resolve(Some(&scope)).full_url();
        let unresolved = run.request.unresolved(Some(&scope));
        env.variables.extend(
            scope
                .variables
                .iter()
                .filter(|(k, v)| before.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        let outcome = Outcome::new(&saved.name, url, run).with_unresolved(unresolved, options.strict);
        if !options.json {
            report::line(&mut out, &outcome).map_err(output_error)?;
        }
        outcomes.push(outcome);
    }
    if options.json {
        report::json(&mut out, &outcomes)
    } else {
        report::summary(&mut out, &outcomes)
    }
    .map_err(output_error)?;
    out.flush().map_err(output_error)?;
    Ok(report::failures(&outcomes))
}
