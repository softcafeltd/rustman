use serde::{Deserialize, Serialize};

use super::metrics::LoadSummary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Min,
    Avg,
    P50,
    P90,
    P95,
    P99,
    Max,
    ErrorRate,
    Rps,
    Checks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Threshold {
    pub text: String,
    pub metric: Metric,
    pub compare: Compare,
    pub limit: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThresholdResult {
    pub text: String,
    pub actual: f64,
    pub passed: bool,
}

const OPERATORS: [(&str, Compare); 4] = [
    ("<=", Compare::LessOrEqual),
    (">=", Compare::GreaterOrEqual),
    ("<", Compare::Less),
    (">", Compare::Greater),
];

impl Threshold {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (position, operator, compare) = OPERATORS
            .iter()
            .filter_map(|(op, compare)| text.find(op).map(|at| (at, *op, *compare)))
            .min_by_key(|(at, op, _)| (*at, usize::MAX - op.len()))
            .ok_or_else(|| format!("{text:?} has no comparison; write it like p95<500ms"))?;
        let name = text[..position].trim().to_ascii_lowercase();
        let value = text[position + operator.len()..].trim();
        let metric = metric_named(&name)
            .ok_or_else(|| format!("{name:?} is not a metric; use p50, p90, p95, p99, avg, min, max, error_rate, rps or checks"))?;
        let limit = limit_of(metric, value)?;
        Ok(Self {
            text: text.to_owned(),
            metric,
            compare,
            limit,
        })
    }

    pub fn evaluate(&self, summary: &LoadSummary) -> ThresholdResult {
        let actual = match self.metric {
            Metric::Min => micros_as_ms(summary.latency.min_us),
            Metric::Avg => micros_as_ms(summary.latency.mean_us),
            Metric::P50 => micros_as_ms(summary.latency.p50_us),
            Metric::P90 => micros_as_ms(summary.latency.p90_us),
            Metric::P95 => micros_as_ms(summary.latency.p95_us),
            Metric::P99 => micros_as_ms(summary.latency.p99_us),
            Metric::Max => micros_as_ms(summary.latency.max_us),
            Metric::ErrorRate => summary.error_rate * 100.0,
            Metric::Rps => summary.rps,
            Metric::Checks => summary.checks_pass_rate() * 100.0,
        };
        let passed = match self.compare {
            Compare::Less => actual < self.limit,
            Compare::LessOrEqual => actual <= self.limit,
            Compare::Greater => actual > self.limit,
            Compare::GreaterOrEqual => actual >= self.limit,
        };
        ThresholdResult {
            text: self.text.clone(),
            actual,
            passed,
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn micros_as_ms(micros: u64) -> f64 {
    micros as f64 / 1000.0
}

fn metric_named(name: &str) -> Option<Metric> {
    Some(match name {
        "min" => Metric::Min,
        "avg" | "mean" => Metric::Avg,
        "p50" | "med" | "median" => Metric::P50,
        "p90" => Metric::P90,
        "p95" => Metric::P95,
        "p99" => Metric::P99,
        "max" => Metric::Max,
        "error_rate" | "errors" => Metric::ErrorRate,
        "rps" => Metric::Rps,
        "checks" => Metric::Checks,
        _ => return None,
    })
}

fn limit_of(metric: Metric, value: &str) -> Result<f64, String> {
    let lowered = value.to_ascii_lowercase();
    let (number, factor) = match metric {
        Metric::Min
        | Metric::Avg
        | Metric::P50
        | Metric::P90
        | Metric::P95
        | Metric::P99
        | Metric::Max => {
            if let Some(n) = lowered.strip_suffix("ms") {
                (n, 1.0)
            } else if let Some(n) = lowered
                .strip_suffix("us")
                .or_else(|| lowered.strip_suffix("µs"))
            {
                (n, 0.001)
            } else if let Some(n) = lowered.strip_suffix('s') {
                (n, 1000.0)
            } else {
                (lowered.as_str(), 1.0)
            }
        }
        Metric::ErrorRate | Metric::Checks => match lowered.strip_suffix('%') {
            Some(n) => (n, 1.0),
            None => (lowered.as_str(), 100.0),
        },
        Metric::Rps => (lowered.as_str(), 1.0),
    };
    let parsed: f64 = number
        .trim()
        .parse()
        .map_err(|_| format!("{value:?} is not a number"))?;
    if !parsed.is_finite() || parsed < 0.0 {
        return Err(format!("{value:?} is not a usable limit"));
    }
    Ok(parsed * factor)
}

#[cfg(test)]
mod tests {
    use super::super::metrics::{LatencyStats, LoadSummary};
    use super::*;

    fn summary() -> LoadSummary {
        LoadSummary {
            requests: 1000,
            errors: 5,
            error_rate: 0.005,
            rps: 120.0,
            checks_passed: 995,
            checks_failed: 5,
            latency: LatencyStats {
                p95_us: 450_000,
                ..LatencyStats::default()
            },
            ..LoadSummary::default()
        }
    }

    fn check(text: &str) -> bool {
        Threshold::parse(text).unwrap().evaluate(&summary()).passed
    }

    #[test]
    fn the_four_documented_forms_parse_and_evaluate() {
        assert!(check("p95<500ms"));
        assert!(!check("p95<400ms"));
        assert!(check("p95<0.5s"));
        assert!(check("error_rate<1%"));
        assert!(!check("error_rate<0.1%"));
        assert!(check("rps>100"));
        assert!(!check("rps>=121"));
        assert!(check("checks>99%"));
        assert!(!check("checks>99.9%"));
    }

    #[test]
    fn spaces_case_and_aliases_are_forgiven_and_nonsense_is_an_error() {
        assert!(check(" P95  <=  450 ms "));
        assert!(check("median < 1s"));
        for bad in [
            "", "p95", "p95<", "<5", "p96<5ms", "p95<fast", "p95<-1ms", "rps>nan", "p95<=>1",
        ] {
            assert!(Threshold::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn random_text_never_panics() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let alphabet: Vec<char> = "p95<>=!ms%.-0123456789 abcxyzµ\u{0}\u{1F600}"
            .chars()
            .collect();
        for _ in 0..5_000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let length = usize::try_from((seed >> 33) % 16).unwrap();
            let text: String = (0..length)
                .map(|i| {
                    let pick = (seed >> (i % 40)) ^ u64::try_from(i).unwrap();
                    alphabet
                        [usize::try_from(pick % u64::try_from(alphabet.len()).unwrap()).unwrap()]
                })
                .collect();
            let _ = Threshold::parse(&text);
        }
    }
}
