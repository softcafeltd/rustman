use std::io::{self, IsTerminal, Write};
use std::path::Path;

use rustman_core::batch::Batch;
use rustman_core::domain::group::Group;
use rustman_core::load::{LoadEvent, LoadPlan, LoadSummary, SecondStats, Threshold};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::args::{LoadOptions, Reporter};
use crate::{Scripting, runner, source};

fn micros(us: u64) -> String {
    if us < 1_000 {
        format!("{us} us")
    } else if us < 1_000_000 {
        format!("{:.1} ms", us as f64 / 1_000.0)
    } else {
        format!("{:.2} s", us as f64 / 1_000_000.0)
    }
}

fn progress_line(stats: &SecondStats, total: u64) -> String {
    format!(
        "{:>4}s  {:>6} req/s  {:>3} users  p95 {:>9}  {} failed  ({total} sent)",
        stats.second,
        stats.requests,
        stats.vus,
        micros(stats.p95_us),
        stats.errors,
    )
}

fn print_summary(out: &mut impl Write, summary: &LoadSummary) -> io::Result<()> {
    writeln!(
        out,
        "\nRequests   {}  ({:.1} per second)",
        summary.requests, summary.rps
    )?;
    writeln!(
        out,
        "Failed     {}  ({:.2} %){}",
        summary.errors,
        summary.error_rate * 100.0,
        if summary.dropped_iterations > 0 {
            format!(
                ", {} iterations dropped for lack of users",
                summary.dropped_iterations
            )
        } else {
            String::new()
        }
    )?;
    let l = &summary.latency;
    writeln!(
        out,
        "Latency    min {}  p50 {}  p90 {}  p95 {}  p99 {}  max {}",
        micros(l.min_us),
        micros(l.p50_us),
        micros(l.p90_us),
        micros(l.p95_us),
        micros(l.p99_us),
        micros(l.max_us)
    )?;
    for request in &summary.per_request {
        writeln!(
            out,
            "  {:<32} {:>7} sent  {:>5} failed  p95 {}",
            request.name,
            request.requests,
            request.errors,
            micros(request.latency.p95_us)
        )?;
    }
    for threshold in &summary.thresholds {
        writeln!(
            out,
            "{}  {}  (measured {:.2})",
            if threshold.passed { "pass" } else { "FAIL" },
            threshold.text,
            threshold.actual
        )?;
    }
    if summary.stopped_early {
        writeln!(out, "Stopped early.")?;
    }
    Ok(())
}

fn render(reporter: Reporter, title: &str, summary: &LoadSummary) -> Result<String, String> {
    match reporter {
        Reporter::Json => serde_json::to_string_pretty(summary).map_err(|e| e.to_string()),
        Reporter::Junit => Ok(rustman_formats::report::load_junit(title, summary)),
        Reporter::Html => Ok(rustman_formats::report::load_html(title, summary)),
        Reporter::Table => Ok(String::new()),
    }
}

fn write_reports(options: &LoadOptions, title: &str, summary: &LoadSummary) -> Result<(), String> {
    for (reporter, path) in &options.run.reporters {
        let text = render(*reporter, title, summary)?;
        std::fs::write(Path::new(path), text)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    if options.run.json {
        println!("{}", render(Reporter::Json, title, summary)?);
    }
    Ok(())
}

async fn show_progress(receiver: &mut mpsc::UnboundedReceiver<LoadEvent>, live: bool) {
    let mut sent = 0_u64;
    while let Some(event) = receiver.recv().await {
        if let LoadEvent::Tick(stats) = event {
            sent += stats.requests;
            let line = progress_line(&stats, sent);
            if live {
                eprint!("\r\x1b[2K{line}");
            } else {
                eprintln!("{line}");
            }
        }
    }
    if live {
        eprint!("\r\x1b[2K");
    }
}

pub(crate) fn load(options: &LoadOptions) -> Result<bool, String> {
    let run = &options.run;
    let loaded = source::load(run)?;
    let mut matched = loaded.collections.iter().flat_map(|ic| {
        ic.all_requests()
            .into_iter()
            .filter(|r| {
                run.request
                    .as_ref()
                    .is_none_or(|wanted| r.id == *wanted || r.name == *wanted)
            })
            .map(move |r| (r.clone(), ic))
    });
    let Some((_, first)) = matched.next() else {
        return Err(match &run.request {
            Some(wanted) => format!("no request is called '{wanted}'"),
            None => "the collection has no requests".to_owned(),
        });
    };
    let collection = first.collection.clone();
    let groups: Vec<Group> = first.all_groups().into_iter().map(Group::from).collect();
    let requests: Vec<_> = loaded
        .collections
        .iter()
        .filter(|ic| ic.collection.id == collection.id)
        .flat_map(|ic| ic.all_requests())
        .filter(|r| {
            run.request
                .as_ref()
                .is_none_or(|wanted| r.id == *wanted || r.name == *wanted)
        })
        .cloned()
        .collect();
    let thresholds = options
        .thresholds
        .iter()
        .map(|text| Threshold::parse(text))
        .collect::<Result<Vec<_>, _>>()?;
    let title = collection.name.clone();
    let plan = LoadPlan {
        collection,
        groups,
        requests,
        profile: options.profile.clone(),
        think_time: options.think,
        scripts: run.scripts,
        env: loaded.env.clone(),
        thresholds,
    };
    let (runner, fetch) = runner(run)?;
    let mut batch = Batch::new(loaded.env);
    batch.fetch = fetch;
    batch.contracts = loaded.contracts;
    batch.globals = loaded.globals;
    batch.global_scripts = loaded.global;
    let host = Scripting {
        enabled: run.scripts,
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;
    let cancel = CancellationToken::new();
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let live = io::stderr().is_terminal();
    let consume = show_progress(&mut receiver, live);
    let stopper = {
        let cancel = cancel.clone();
        async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                cancel.cancel();
            }
            std::future::pending::<()>().await;
        }
    };
    let summary = runtime.block_on(async {
        let engine = rustman_load::run(plan, batch, runner, host, cancel.clone(), sender);
        tokio::select! {
            () = stopper => unreachable!("the stopper never ends"),
            (result, ()) = async { tokio::join!(engine, consume) } => result,
        }
    })?;

    let mut out = io::stdout().lock();
    print_summary(&mut out, &summary).map_err(|e| format!("cannot write the results: {e}"))?;
    out.flush()
        .map_err(|e| format!("cannot write the results: {e}"))?;
    write_reports(options, &title, &summary)?;
    Ok(summary.passed())
}
