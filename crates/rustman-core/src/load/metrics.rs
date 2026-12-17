use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::histogram::Histogram;
use super::threshold::{Threshold, ThresholdResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Timeout,
    Connect,
    Tls,
    Other,
    Status,
    Check,
}

impl ErrorKind {
    pub fn of_transport_error(message: &str) -> Self {
        let message = message.to_ascii_lowercase();
        if message.contains("timed out") || message.contains("timeout") {
            Self::Timeout
        } else if message.contains("tls")
            || message.contains("certificate")
            || message.contains("handshake")
        {
            Self::Tls
        } else if message.contains("connect")
            || message.contains("refused")
            || message.contains("dns")
            || message.contains("resolve")
            || message.contains("reset")
        {
            Self::Connect
        } else {
            Self::Other
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub request: usize,
    pub latency: Duration,
    pub status: u16,
    pub error: Option<ErrorKind>,
    pub bytes_in: u64,
    pub checks_passed: u32,
    pub checks_failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SecondStats {
    pub second: u64,
    pub vus: u32,
    pub requests: u64,
    pub errors: u64,
    pub p50_us: u64,
    pub p90_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub bytes_in: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LatencyStats {
    pub min_us: u64,
    pub mean_us: u64,
    pub p50_us: u64,
    pub p90_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

impl LatencyStats {
    fn of(histogram: &Histogram) -> Self {
        Self {
            min_us: histogram.min(),
            mean_us: histogram.mean(),
            p50_us: histogram.quantile_permille(500),
            p90_us: histogram.quantile_permille(900),
            p95_us: histogram.quantile_permille(950),
            p99_us: histogram.quantile_permille(990),
            max_us: histogram.max(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RequestSummary {
    pub name: String,
    pub requests: u64,
    pub errors: u64,
    pub latency: LatencyStats,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LoadSummary {
    pub duration_ms: u64,
    pub stopped_early: bool,
    pub requests: u64,
    pub errors: u64,
    pub errors_by_kind: BTreeMap<ErrorKind, u64>,
    pub dropped_iterations: u64,
    pub error_rate: f64,
    pub rps: f64,
    pub checks_passed: u64,
    pub checks_failed: u64,
    pub bytes_in: u64,
    pub latency: LatencyStats,
    pub per_request: Vec<RequestSummary>,
    pub series: Vec<SecondStats>,
    pub thresholds: Vec<ThresholdResult>,
}

impl LoadSummary {
    #[allow(clippy::cast_precision_loss)]
    pub fn checks_pass_rate(&self) -> f64 {
        let total = self.checks_passed + self.checks_failed;
        if total == 0 {
            1.0
        } else {
            self.checks_passed as f64 / total as f64
        }
    }

    pub fn evaluate(&mut self, thresholds: &[Threshold]) {
        self.thresholds = thresholds.iter().map(|t| t.evaluate(self)).collect();
    }

    pub fn passed(&self) -> bool {
        self.thresholds.iter().all(|t| t.passed)
    }
}

#[derive(Debug, Default)]
struct Window {
    latency: Histogram,
    requests: u64,
    errors: u64,
    bytes_in: u64,
}

#[derive(Debug)]
struct PerRequest {
    name: String,
    latency: Histogram,
    errors: u64,
}

#[derive(Debug)]
pub struct Recorder {
    window: Window,
    overall: Histogram,
    per_request: Vec<PerRequest>,
    errors_by_kind: BTreeMap<ErrorKind, u64>,
    dropped: u64,
    checks_passed: u64,
    checks_failed: u64,
    bytes_in: u64,
    series: Vec<SecondStats>,
}

impl Recorder {
    pub fn new(request_names: Vec<String>) -> Self {
        Self {
            window: Window::default(),
            overall: Histogram::default(),
            per_request: request_names
                .into_iter()
                .map(|name| PerRequest {
                    name,
                    latency: Histogram::default(),
                    errors: 0,
                })
                .collect(),
            errors_by_kind: BTreeMap::new(),
            dropped: 0,
            checks_passed: 0,
            checks_failed: 0,
            bytes_in: 0,
            series: Vec::new(),
        }
    }

    pub fn record(&mut self, sample: Sample) {
        let micros = u64::try_from(sample.latency.as_micros()).unwrap_or(u64::MAX);
        self.window.latency.record(micros);
        self.window.requests += 1;
        self.window.bytes_in += sample.bytes_in;
        self.overall.record(micros);
        self.bytes_in += sample.bytes_in;
        self.checks_passed += u64::from(sample.checks_passed);
        self.checks_failed += u64::from(sample.checks_failed);
        if let Some(entry) = self.per_request.get_mut(sample.request) {
            entry.latency.record(micros);
            if sample.error.is_some() {
                entry.errors += 1;
            }
        }
        if let Some(kind) = sample.error {
            self.window.errors += 1;
            *self.errors_by_kind.entry(kind).or_default() += 1;
        }
    }

    pub fn drop_iteration(&mut self) {
        self.dropped += 1;
    }

    pub fn close_second(&mut self, second: u64, vus: u32) -> SecondStats {
        let window = std::mem::take(&mut self.window);
        let second = self
            .series
            .last()
            .map_or(second, |last| second.max(last.second + 1));
        let stats = SecondStats {
            second,
            vus,
            requests: window.requests,
            errors: window.errors,
            p50_us: window.latency.quantile_permille(500),
            p90_us: window.latency.quantile_permille(900),
            p95_us: window.latency.quantile_permille(950),
            p99_us: window.latency.quantile_permille(990),
            bytes_in: window.bytes_in,
        };
        self.series.push(stats.clone());
        stats
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn finish(self, elapsed: Duration, stopped_early: bool) -> LoadSummary {
        let requests = self.overall.count();
        let errors = self.errors_by_kind.values().sum();
        let seconds = elapsed.as_secs_f64();
        LoadSummary {
            duration_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            stopped_early,
            requests,
            errors,
            error_rate: if requests == 0 {
                0.0
            } else {
                errors as f64 / requests as f64
            },
            rps: if seconds > 0.0 {
                requests as f64 / seconds
            } else {
                0.0
            },
            errors_by_kind: self.errors_by_kind,
            dropped_iterations: self.dropped,
            checks_passed: self.checks_passed,
            checks_failed: self.checks_failed,
            bytes_in: self.bytes_in,
            latency: LatencyStats::of(&self.overall),
            per_request: self
                .per_request
                .into_iter()
                .map(|entry| RequestSummary {
                    name: entry.name,
                    requests: entry.latency.count(),
                    errors: entry.errors,
                    latency: LatencyStats::of(&entry.latency),
                })
                .collect(),
            series: self.series,
            thresholds: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(request: usize, ms: u64, error: Option<ErrorKind>) -> Sample {
        Sample {
            request,
            latency: Duration::from_millis(ms),
            status: if error.is_some() { 500 } else { 200 },
            error,
            bytes_in: 10,
            checks_passed: 2,
            checks_failed: u32::from(error == Some(ErrorKind::Check)),
        }
    }

    #[test]
    fn samples_roll_up_by_second_request_and_kind() {
        let mut recorder = Recorder::new(vec!["list".into(), "save".into()]);
        recorder.record(sample(0, 10, None));
        recorder.record(sample(1, 30, Some(ErrorKind::Status)));
        let first = recorder.close_second(1, 4);
        recorder.record(sample(0, 20, Some(ErrorKind::Timeout)));
        let second = recorder.close_second(2, 4);
        let summary = recorder.finish(Duration::from_secs(2), false);

        assert_eq!((first.requests, first.errors, first.vus), (2, 1, 4));
        assert_eq!((second.requests, second.errors), (1, 1));
        assert_eq!((summary.requests, summary.errors), (3, 2));
        assert_eq!(summary.errors_by_kind[&ErrorKind::Status], 1);
        assert_eq!(summary.errors_by_kind[&ErrorKind::Timeout], 1);
        assert!((summary.rps - 1.5).abs() < 1e-9);
        assert!((summary.error_rate - 2.0 / 3.0).abs() < 1e-9);
        assert_eq!(summary.per_request[0].requests, 2);
        assert_eq!(summary.per_request[1].errors, 1);
        assert_eq!(summary.series.len(), 2);
        assert_eq!(summary.bytes_in, 30);
    }

    #[test]
    fn transport_messages_are_sorted_into_kinds() {
        let kind = ErrorKind::of_transport_error;
        assert_eq!(kind("operation timed out"), ErrorKind::Timeout);
        assert_eq!(kind("Connection refused"), ErrorKind::Connect);
        assert_eq!(
            kind("error trying to connect: dns error"),
            ErrorKind::Connect
        );
        assert_eq!(kind("invalid peer certificate"), ErrorKind::Tls);
        assert_eq!(kind("something odd"), ErrorKind::Other);
    }

    #[test]
    fn an_empty_run_has_no_rate_and_passes_checks() {
        let summary = Recorder::new(Vec::new()).finish(Duration::ZERO, true);
        assert_eq!(
            (summary.requests, summary.rps, summary.error_rate),
            (0, 0.0, 0.0)
        );
        assert!((summary.checks_pass_rate() - 1.0).abs() < f64::EPSILON);
        assert!(summary.stopped_early && summary.passed());
    }
}
