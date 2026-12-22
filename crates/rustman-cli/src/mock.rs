use std::io::{self, Write};

use rustman_core::contract::ContractHandle;
use rustman_core::mock::{MockEngine, MockOptions};
use rustman_serve::{MockServer, ServeEvent};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::args::MockArgs;
use crate::source;

/// Serves the collection's examples until Ctrl-C.
pub(crate) fn mock(args: &MockArgs) -> Result<(), String> {
    let loaded = source::load(&args.run)?;
    let requests: Vec<_> = loaded
        .collections
        .iter()
        .flat_map(|imported| imported.all_requests())
        .collect();
    let contract = loaded
        .contracts
        .into_values()
        .next()
        .or_else(|| contract_in(args))
        .unwrap_or_default();
    if requests.is_empty() && contract.get().is_none() {
        return Err("the collection has no requests".to_owned());
    }
    let saved = loaded.mock.unwrap_or_default();
    let options = MockOptions {
        base_path: args.base_path.clone().unwrap_or(saved.options.base_path),
        latency: args.latency.unwrap_or(saved.options.latency),
        cors: saved.options.cors && args.cors,
        use_spec: saved.options.use_spec && args.run.contract,
        validate: saved.options.validate || args.validate,
        matchers: saved.options.matchers,
    };
    let port = args.port.or(saved.port).unwrap_or(0);
    if options.validate && contract.get().is_none() {
        return Err("--validate needs an API spec: give one with --spec".to_owned());
    }
    let engine = MockEngine::new(requests, options.clone()).with_contract(contract);
    let routes = engine.table().routes().len();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;
    runtime.block_on(async {
        let cancel = CancellationToken::new();
        let (sender, mut events) = mpsc::channel(1024);
        let server = tokio::spawn(MockServer::new(engine).run(port, sender, cancel.clone()));
        tokio::spawn({
            let cancel = cancel.clone();
            async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    cancel.cancel();
                }
            }
        });
        while let Some(event) = events.recv().await {
            let line = match event {
                ServeEvent::Started { port } => format!(
                    "Mock of {routes} requests at {}  (Ctrl-C stops it)",
                    options.base_url(port)
                ),
                ServeEvent::Hit {
                    method,
                    path,
                    matched,
                    status,
                    ms,
                } => {
                    let note = if matched.is_none() && status == 404 {
                        "  no request matches"
                    } else {
                        ""
                    };
                    format!("{method:<7} {path}  {status}  {ms} ms{note}")
                }
                ServeEvent::Stopped => "Stopped.".to_owned(),
                ServeEvent::Failed(reason) => return Err(reason),
            };
            print_line(&line)?;
        }
        server.await.map_err(|e| format!("the mock failed: {e}"))
    })
}

/// The source itself, when it is an API spec rather than a collection.
fn contract_in(args: &MockArgs) -> Option<ContractHandle> {
    if !args.run.contract {
        return None;
    }
    let text = std::fs::read_to_string(&args.run.source).ok()?;
    let contract = rustman_formats::import::swagger::contract(&text).ok()?;
    Some(ContractHandle::new(contract))
}

fn print_line(line: &str) -> Result<(), String> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .map_err(|e| format!("cannot write the log: {e}"))
}
