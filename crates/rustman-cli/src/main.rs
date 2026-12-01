//! `rustman-cli`: sends the requests of a Rustman collection from the
//! command line, for scripts and CI.

mod args;
mod report;
mod source;

use std::io::{self, Write};
use std::process::ExitCode;

use rustman_core::batch::Batch;
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::group::{Group, ImportedCollection};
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
    let mut batch = Batch::new(loaded.env);
    batch.globals = loaded.globals;
    batch.global_scripts = loaded.global;
    let mut out = io::stdout().lock();
    let mut outcomes = Vec::with_capacity(requests.len());
    for (saved, ic) in requests {
        let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
        let step = runtime.block_on(batch.run_step(&runner, &host, &ic.collection, &groups, saved));
        let outcome = if options.strict { step.outcome.strict() } else { step.outcome };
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
