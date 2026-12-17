use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustman_core::batch::{Batch, Step};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::model::Scripts;
use rustman_core::load::{ErrorKind, LoadEvent, LoadPlan, LoadSummary, Profile, Recorder, Sample};
use rustman_core::run::{Clock, HttpTransport, Runner};
use rustman_core::script::ScriptHost;
use rustman_core::script_chain::write_scripts;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout};
use tokio_util::sync::CancellationToken;

pub const DRAIN: Duration = Duration::from_secs(5);

const SCHEDULE_STEP: Duration = Duration::from_millis(100);
const PARKED_POLL: Duration = Duration::from_millis(50);

struct Shared<T, C, H> {
    plan: LoadPlan,
    base: Batch,
    runner: Runner<T, C>,
    host: H,
    recorder: Mutex<Recorder>,
    target: AtomicU32,
    active: AtomicU32,
    stop: CancellationToken,
}

impl<T, C, H> Shared<T, C, H> {
    fn recorder(&self) -> MutexGuard<'_, Recorder> {
        self.recorder.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub async fn run<T, C, H>(
    mut plan: LoadPlan,
    mut base: Batch,
    runner: Runner<T, C>,
    host: H,
    cancel: CancellationToken,
    events: mpsc::UnboundedSender<LoadEvent>,
) -> Result<LoadSummary, String>
where
    T: HttpTransport + Clone + Send + Sync + 'static,
    C: Clock + Clone + Send + Sync + 'static,
    H: ScriptHost + Send + Sync + 'static,
{
    if let Err(message) = plan.validate() {
        let _ = events.send(LoadEvent::Failed(message.clone()));
        return Err(message);
    }
    if !plan.scripts {
        silence_scripts(&mut plan);
        base.global_scripts = Scripts::default();
    }
    let names = plan.requests.iter().map(|r| r.name.clone()).collect();
    let shared = Arc::new(Shared {
        base,
        plan,
        runner,
        host,
        recorder: Mutex::new(Recorder::new(names)),
        target: AtomicU32::new(0),
        active: AtomicU32::new(0),
        stop: cancel.child_token(),
    });
    let started = Instant::now();
    let finished = CancellationToken::new();
    let ticker = tokio::spawn(tick(
        shared.clone(),
        started,
        finished.clone(),
        events.clone(),
    ));

    let mut workers = JoinSet::new();
    match shared.plan.profile.clone() {
        Profile::Rate { rps, max_vus, .. } => {
            schedule_rate(&shared, &mut workers, started, rps, max_vus).await;
        }
        _ => schedule_users(&shared, &mut workers, started).await,
    }
    let cancelled = cancel.is_cancelled();
    shared.stop.cancel();
    if timeout(DRAIN, async {
        while workers.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        workers.abort_all();
    }

    finished.cancel();
    let _ = ticker.await;
    let elapsed = started.elapsed();
    let mut recorder = shared.recorder();
    let seconds = elapsed.as_secs().max(1);
    let last = recorder.close_second(seconds, shared.active.load(Ordering::Relaxed));
    drop(recorder);
    let _ = events.send(LoadEvent::Tick(last));
    let recorder = std::mem::replace(&mut *shared.recorder(), Recorder::new(Vec::new()));
    let mut summary = recorder.finish(elapsed, cancelled);
    summary.evaluate(&shared.plan.thresholds);
    let _ = events.send(LoadEvent::Done(summary.clone()));
    Ok(summary)
}

fn silence_scripts(plan: &mut LoadPlan) {
    write_scripts(&mut plan.collection, None, "", "");
    for group in &plan.groups {
        write_scripts(&mut plan.collection, Some(&group.id), "", "");
    }
    for request in &mut plan.requests {
        request.pre_request_script.clear();
        request.test_script.clear();
    }
}

async fn tick<T, C, H>(
    shared: Arc<Shared<T, C, H>>,
    started: Instant,
    finished: CancellationToken,
    events: mpsc::UnboundedSender<LoadEvent>,
) {
    let mut every = interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(MissedTickBehavior::Delay);
    every.tick().await;
    loop {
        tokio::select! {
            () = finished.cancelled() => return,
            _ = every.tick() => {
                let second = started.elapsed().as_secs();
                let stats = shared
                    .recorder()
                    .close_second(second, shared.active.load(Ordering::Relaxed));
                let _ = events.send(LoadEvent::Tick(stats));
            }
        }
    }
}

async fn schedule_users<T, C, H>(
    shared: &Arc<Shared<T, C, H>>,
    workers: &mut JoinSet<()>,
    started: Instant,
) where
    T: HttpTransport + Clone + Send + Sync + 'static,
    C: Clock + Clone + Send + Sync + 'static,
    H: ScriptHost + Send + Sync + 'static,
{
    let duration = shared.plan.profile.duration();
    let mut spawned = 0_u32;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= duration || shared.stop.is_cancelled() {
            return;
        }
        let target = shared.plan.profile.target_vus(elapsed);
        shared.target.store(target, Ordering::Relaxed);
        while spawned < target {
            workers.spawn(user(shared.clone(), spawned));
            spawned += 1;
        }
        tokio::select! {
            () = sleep(SCHEDULE_STEP.min(duration - elapsed)) => {}
            () = shared.stop.cancelled() => return,
        }
    }
}

async fn user<T, C, H>(shared: Arc<Shared<T, C, H>>, id: u32)
where
    T: HttpTransport + Clone + Send + Sync + 'static,
    C: Clock + Clone + Send + Sync + 'static,
    H: ScriptHost + Send + Sync + 'static,
{
    let mut batch = shared.base.clone();
    while !shared.stop.is_cancelled() {
        if id >= shared.target.load(Ordering::Relaxed) {
            tokio::select! {
                () = sleep(PARKED_POLL) => continue,
                () = shared.stop.cancelled() => return,
            }
        }
        shared.active.fetch_add(1, Ordering::Relaxed);
        iteration(&shared, &mut batch).await;
        shared.active.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn schedule_rate<T, C, H>(
    shared: &Arc<Shared<T, C, H>>,
    workers: &mut JoinSet<()>,
    started: Instant,
    rps: u32,
    max_vus: u32,
) where
    T: HttpTransport + Clone + Send + Sync + 'static,
    C: Clock + Clone + Send + Sync + 'static,
    H: ScriptHost + Send + Sync + 'static,
{
    let duration = shared.plan.profile.duration();
    let permits = Arc::new(Semaphore::new(
        usize::try_from(max_vus).unwrap_or(usize::MAX),
    ));
    let mut arrivals = interval(Duration::from_secs(1) / rps.max(1));
    arrivals.set_missed_tick_behavior(MissedTickBehavior::Burst);
    loop {
        tokio::select! {
            _ = arrivals.tick() => {}
            () = shared.stop.cancelled() => return,
        }
        if started.elapsed() >= duration {
            return;
        }
        match permits.clone().try_acquire_owned() {
            Ok(permit) => {
                let shared = shared.clone();
                workers.spawn(async move {
                    let mut batch = shared.base.clone();
                    shared.active.fetch_add(1, Ordering::Relaxed);
                    iteration(&shared, &mut batch).await;
                    shared.active.fetch_sub(1, Ordering::Relaxed);
                    drop(permit);
                });
            }
            Err(_) => shared.recorder().drop_iteration(),
        }
        while workers.try_join_next().is_some() {}
    }
}

async fn iteration<T, C, H>(shared: &Shared<T, C, H>, batch: &mut Batch)
where
    T: HttpTransport + Clone + Send + Sync + 'static,
    C: Clock + Clone + Send + Sync + 'static,
    H: ScriptHost + Send + Sync + 'static,
{
    for (index, request) in shared.plan.requests.iter().enumerate() {
        if shared.stop.is_cancelled() {
            return;
        }
        let step = batch
            .run_step(
                &shared.runner,
                &shared.host,
                &shared.plan.collection,
                &shared.plan.groups,
                request,
            )
            .await;
        if let Some(sample) = sample_of(index, request, &step) {
            shared.recorder().record(sample);
        }
        if !shared.plan.think_time.is_zero() {
            tokio::select! {
                () = sleep(shared.plan.think_time) => {}
                () = shared.stop.cancelled() => return,
            }
        }
    }
}

fn sample_of(index: usize, _request: &SavedRequest, step: &Step) -> Option<Sample> {
    let outcome = &step.outcome;
    if outcome.skipped {
        return None;
    }
    let transport_error = step
        .run
        .response
        .as_ref()
        .and_then(|response| response.error.as_deref());
    let failed_checks = outcome.tests.iter().filter(|t| !t.passed).count();
    let error = if let Some(message) = transport_error {
        Some(ErrorKind::of_transport_error(message))
    } else if outcome.error.is_some() {
        Some(ErrorKind::Other)
    } else if outcome.status >= 400 {
        Some(ErrorKind::Status)
    } else if failed_checks > 0 {
        Some(ErrorKind::Check)
    } else {
        None
    };
    Some(Sample {
        request: index,
        latency: latency_of(step),
        status: outcome.status,
        error,
        bytes_in: u64::try_from(outcome.size).unwrap_or(u64::MAX),
        checks_passed: u32::try_from(outcome.tests.len() - failed_checks).unwrap_or(u32::MAX),
        checks_failed: u32::try_from(failed_checks).unwrap_or(u32::MAX),
    })
}

fn latency_of(step: &Step) -> Duration {
    let timings = step
        .run
        .response
        .as_ref()
        .and_then(|response| response.timings);
    match timings {
        Some(t) => Duration::from_micros(
            t.dns_us.unwrap_or(0) + t.connect_us.unwrap_or(0) + t.ttfb_us + t.download_us,
        ),
        None => Duration::from_millis(step.outcome.duration_ms),
    }
}
