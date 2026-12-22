//! `rustman-cli`: sends the requests of a Rustman collection from the
//! command line, for scripts and CI.

mod args;
mod flow;
mod load;
mod mock;
mod report;
mod source;

use std::io::{self, Write};
use std::process::ExitCode;

use rustman_core::batch::{BaselineMode, Batch, Plan};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::group::{Group, ImportedCollection};
use rustman_core::iteration::{self, Iteration, Row};
use rustman_core::run::{Runner, SendOptions};
#[cfg(not(feature = "js-scripts"))]
use rustman_core::script::DisabledHost as Engine;
use rustman_core::script::{Effect, FetchHandle, ScriptError, ScriptHost, ScriptInput};
use rustman_http::grpc::GrpcClient;
use rustman_http::{
    ClientCert, ClientOptions, ProxyOptions, ReqwestTransport, TlsOptions, try_build_client_with,
};
#[cfg(feature = "js-scripts")]
use rustman_js::JsHost as Engine;

use crate::args::{Command, RunOptions, USAGE};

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
        Ok(Command::Load(options)) => match load::load(&options) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("rustman-cli: {e}");
                ExitCode::from(2)
            }
        },
        Ok(Command::Flow(args)) => match flow::flow(&args) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("rustman-cli: {e}");
                ExitCode::from(2)
            }
        },
        Ok(Command::Mock(args)) => match mock::mock(&args) {
            Ok(()) => ExitCode::SUCCESS,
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
        cookies: None,
        pool_max_idle_per_host: None,
    })
}

/// The runner every request goes through unless it has its own timeout.
fn runner(options: &RunOptions) -> Result<(Runner<ReqwestTransport>, FetchHandle), String> {
    let client_options = client_options(options)?;
    let client = try_build_client_with(&client_options)?;
    let fetch = rustman_http::TransportFetch::handle(client.clone());
    let runner = Runner::new(
        ReqwestTransport::new(client).with_grpc(GrpcClient::new(client_options)),
        SendOptions {
            timeout: options.timeout,
            ..SendOptions::default()
        },
    );
    Ok((runner, fetch))
}

const MAX_DATA_FILE: u64 = 64 * 1024 * 1024;

/// The passes a run makes: one per row of `--data` (the first `-n` of
/// them), else `-n` plain repeats, else a single pass without iteration.
fn passes(options: &RunOptions) -> Result<Vec<Option<Row>>, String> {
    let Some(path) = &options.data else {
        return Ok(match options.iterations {
            Some(count) => vec![Some(Row::new()); count],
            None => vec![None],
        });
    };
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        .len();
    if size > MAX_DATA_FILE {
        return Err(format!("{} is larger than 64 MB", path.display()));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut rows =
        iteration::parse(&name, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(count) = options.iterations {
        rows.truncate(count);
    }
    Ok(rows.into_iter().map(Some).collect())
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

    let passes = passes(options)?;
    let (runner, fetch) = runner(options)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;

    let output_error = |e: io::Error| format!("cannot write the results: {e}");
    let host = Scripting {
        enabled: options.scripts,
    };
    let mut batch = Batch::new(loaded.env);
    batch.fetch = fetch;
    batch.contracts = loaded.contracts;
    batch.baseline = options.baseline;
    batch.baselines = loaded.baselines;
    batch.globals = loaded.globals;
    batch.global_scripts = loaded.global;
    let mut out = io::stdout().lock();
    let count = passes.len();
    let mut outcomes = Vec::with_capacity(requests.len() * count);
    let mut suites: Vec<String> = Vec::with_capacity(requests.len() * count);
    for (index, data) in passes.into_iter().enumerate() {
        if let Some(data) = data {
            batch.iteration = Some(Iteration { index, count, data });
            if !options.json {
                writeln!(out, "Iteration {} of {count}", index + 1).map_err(output_error)?;
            }
        }
        let mut plan = Plan::new(
            requests
                .iter()
                .map(|(saved, _)| (saved.id.clone(), saved.name.clone()))
                .collect(),
        );
        while let Some(position) = plan.advance()? {
            let (saved, ic) = requests[position];
            let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
            let step =
                runtime.block_on(batch.run_step(&runner, &host, &ic.collection, &groups, saved));
            let next = step.run.next().cloned();
            let outcome = if options.strict {
                step.outcome.strict()
            } else {
                step.outcome
            };
            if !options.json {
                report::line(&mut out, &outcome).map_err(output_error)?;
            }
            suites.push(ic.collection.name.clone());
            outcomes.push(outcome);
            plan.follow(next.as_ref())?;
        }
    }
    if options.json {
        report::json(&mut out, &outcomes)
    } else {
        report::summary(&mut out, &outcomes)
    }
    .map_err(output_error)?;
    out.flush().map_err(output_error)?;
    report::write_files(&options.reporters, &suites, &outcomes)?;
    if options.baseline == BaselineMode::Record {
        let count = source::record_baselines(options, &loaded.baseline_env_id, batch.recorded)?;
        eprintln!(
            "rustman-cli: recorded {count} baseline{}",
            if count == 1 { "" } else { "s" }
        );
    }
    Ok(report::failures(&outcomes))
}
