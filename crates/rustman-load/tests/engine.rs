use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rustman_core::batch::Batch;
use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::headers::Headers;
use rustman_core::domain::resolved::ResolvedRequest;
use rustman_core::load::{LoadEvent, LoadPlan, LoadSummary, Profile, Stage, Threshold};
use rustman_core::run::{
    BodySize, Clock, HttpTransport, Response, Runner, SendOptions, TransportError,
};
use rustman_core::script::DisabledHost;
use rustman_load::run;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Fake {
    latency: Duration,
    status: u16,
    calls: Arc<AtomicU64>,
}

impl HttpTransport for Fake {
    fn send(
        &self,
        _request: ResolvedRequest<'_>,
        _options: &SendOptions,
    ) -> impl Future<Output = Result<Response, TransportError>> + Send {
        let (latency, status, calls) = (self.latency, self.status, self.calls.clone());
        async move {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(latency).await;
            Ok(Response {
                status,
                reason: String::new(),
                headers: Headers::default(),
                body: b"ok".to_vec(),
                truncated: false,
                size: BodySize {
                    wire: 2,
                    decoded: 2,
                },
                redirects: Vec::new(),
                sent: None,
                attempts: 1,
                timings: None,
                grpc: None,
            })
        }
    }
}

#[derive(Clone)]
struct VirtualClock(Instant);

impl Clock for VirtualClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

fn plan(profile: Profile, think_ms: u64) -> LoadPlan {
    let collection = Collection::new("Load".into());
    let request = SavedRequest {
        url: "http://load.test/x".into(),
        ..SavedRequest::new_in(collection.id.clone(), "x".into())
    };
    LoadPlan {
        collection,
        groups: Vec::new(),
        requests: vec![request],
        profile,
        think_time: Duration::from_millis(think_ms),
        scripts: false,
        env: AppEnvironment::default(),
        thresholds: Vec::new(),
    }
}

async fn go(plan: LoadPlan, latency_ms: u64, status: u16) -> (LoadSummary, u64) {
    let (summary, calls, _) = go_with(plan, latency_ms, status, CancellationToken::new()).await;
    (summary, calls)
}

async fn go_with(
    plan: LoadPlan,
    latency_ms: u64,
    status: u16,
    cancel: CancellationToken,
) -> (LoadSummary, u64, Vec<LoadEvent>) {
    let calls = Arc::new(AtomicU64::new(0));
    let transport = Fake {
        latency: Duration::from_millis(latency_ms),
        status,
        calls: calls.clone(),
    };
    let runner = Runner::with_clock(
        transport,
        VirtualClock(Instant::now()),
        SendOptions::default(),
    );
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let batch = Batch::new(plan.env.clone());
    let summary = run(plan, batch, runner, DisabledHost, cancel, sender)
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    (summary, calls.load(Ordering::SeqCst), events)
}

fn within(actual: u64, expected: u64, percent: u64) {
    let slack = (expected * percent / 100).max(1);
    assert!(
        actual.abs_diff(expected) <= slack,
        "{actual} is not within {percent} % of {expected}"
    );
}

#[tokio::test(start_paused = true)]
async fn constant_users_send_the_expected_number_of_requests() {
    let (summary, calls) = go(
        plan(
            Profile::Constant {
                vus: 4,
                duration_ms: 10_000,
            },
            0,
        ),
        100,
        200,
    )
    .await;
    within(calls, 400, 1);
    assert_eq!(summary.requests, calls);
    assert_eq!(summary.errors, 0);
    assert!(
        summary.latency.p50_us.abs_diff(100_000) <= 1_000,
        "{:?}",
        summary.latency
    );
    assert!(!summary.stopped_early);
    let seconds: Vec<u64> = summary.series.iter().map(|s| s.second).collect();
    assert_eq!(seconds, (1..=11).collect::<Vec<_>>());
}

#[tokio::test(start_paused = true)]
async fn think_time_slows_each_user_down() {
    let (_, calls) = go(
        plan(
            Profile::Constant {
                vus: 2,
                duration_ms: 10_000,
            },
            400,
        ),
        100,
        200,
    )
    .await;
    within(calls, 40, 1);
}

#[tokio::test(start_paused = true)]
async fn a_ramp_sends_the_area_under_its_curve() {
    let profile = Profile::Ramp {
        stages: vec![
            Stage {
                vus: 10,
                duration_ms: 10_000,
            },
            Stage {
                vus: 10,
                duration_ms: 10_000,
            },
        ],
    };
    let (_, calls) = go(plan(profile, 0), 100, 200).await;
    within(calls, 1_000 + 500, 5);
}

#[tokio::test(start_paused = true)]
async fn an_arrival_rate_sends_that_many_requests_per_second() {
    let profile = Profile::Rate {
        rps: 50,
        duration_ms: 10_000,
        max_vus: 100,
    };
    let (summary, calls) = go(plan(profile, 0), 10, 200).await;
    within(calls, 500, 1);
    assert_eq!(summary.dropped_iterations, 0);
}

#[tokio::test(start_paused = true)]
async fn a_rate_the_users_cannot_keep_up_with_drops_iterations() {
    let profile = Profile::Rate {
        rps: 10,
        duration_ms: 5_000,
        max_vus: 1,
    };
    let (summary, calls) = go(plan(profile, 0), 1_000, 200).await;
    assert!(calls <= 6, "{calls}");
    assert!(
        summary.dropped_iterations >= 40,
        "{}",
        summary.dropped_iterations
    );
}

#[tokio::test(start_paused = true)]
async fn server_errors_are_counted_and_thresholds_are_judged() {
    let mut load = plan(
        Profile::Constant {
            vus: 1,
            duration_ms: 2_000,
        },
        0,
    );
    load.thresholds = vec![
        Threshold::parse("error_rate<1%").unwrap(),
        Threshold::parse("p95<500ms").unwrap(),
    ];
    let (summary, _) = go(load, 100, 503).await;
    assert!(summary.errors > 0 && (summary.error_rate - 1.0).abs() < 1e-9);
    let passed: Vec<bool> = summary.thresholds.iter().map(|t| t.passed).collect();
    assert_eq!(passed, [false, true]);
    assert!(!summary.passed());
}

#[tokio::test(start_paused = true)]
async fn stopping_drains_what_is_in_flight_and_keeps_a_partial_summary() {
    let cancel = CancellationToken::new();
    let stopper = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2_050)).await;
        stopper.cancel();
    });
    let load = plan(
        Profile::Constant {
            vus: 1,
            duration_ms: 60_000,
        },
        0,
    );
    let (summary, calls, events) = go_with(load, 100, 200, cancel).await;
    assert!(summary.stopped_early);
    within(calls, 21, 5);
    assert_eq!(summary.requests, calls);
    assert!(matches!(events.last(), Some(LoadEvent::Done(_))));
    assert!(events.iter().any(|e| matches!(e, LoadEvent::Tick(_))));
}

#[tokio::test(start_paused = true)]
async fn a_plan_that_breaks_a_limit_fails_before_sending() {
    let calls = Arc::new(AtomicU64::new(0));
    let transport = Fake {
        latency: Duration::ZERO,
        status: 200,
        calls: calls.clone(),
    };
    let runner = Runner::with_clock(
        transport,
        VirtualClock(Instant::now()),
        SendOptions::default(),
    );
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let load = plan(
        Profile::Constant {
            vus: 5_000,
            duration_ms: 1_000,
        },
        0,
    );
    let batch = Batch::new(load.env.clone());
    let failure = run(
        load,
        batch,
        runner,
        DisabledHost,
        CancellationToken::new(),
        sender,
    )
    .await;
    assert!(failure.unwrap_err().contains("2000"));
    assert!(matches!(receiver.try_recv(), Ok(LoadEvent::Failed(_))));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
