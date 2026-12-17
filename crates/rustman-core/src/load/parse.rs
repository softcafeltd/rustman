use std::time::Duration;

use super::plan::Stage;

pub fn parse_duration(text: &str) -> Result<Duration, String> {
    let lowered = text.trim().to_ascii_lowercase();
    let (number, unit_ms) = if let Some(n) = lowered.strip_suffix("ms") {
        (n, 1.0)
    } else if let Some(n) = lowered.strip_suffix('s') {
        (n, 1000.0)
    } else if let Some(n) = lowered.strip_suffix('m') {
        (n, 60_000.0)
    } else if let Some(n) = lowered.strip_suffix('h') {
        (n, 3_600_000.0)
    } else {
        (lowered.as_str(), 1000.0)
    };
    let value: f64 = number
        .trim()
        .parse()
        .map_err(|_| format!("{text:?} is not a duration; write it like 30s, 1m or 500ms"))?;
    let millis = value * unit_ms;
    if !millis.is_finite() || !(0.0..=3.6e9).contains(&millis) {
        return Err(format!("{text:?} is not a usable duration"));
    }
    Ok(Duration::from_secs_f64(millis / 1000.0))
}

pub fn parse_stages(text: &str) -> Result<Vec<Stage>, String> {
    let mut stages = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (vus, duration) = part.split_once(':').ok_or_else(|| {
            format!("{part:?} is not a stage; write it like 10:30s (users:duration)")
        })?;
        let vus: u32 = vus
            .trim()
            .parse()
            .map_err(|_| format!("{vus:?} is not a number of users"))?;
        let duration = parse_duration(duration)?;
        stages.push(Stage {
            vus,
            duration_ms: u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
        });
    }
    if stages.is_empty() {
        return Err("Add at least one stage, like 10:30s".to_owned());
    }
    Ok(stages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_take_units_and_default_to_seconds() {
        let secs = |text| parse_duration(text).unwrap();
        assert_eq!(secs("30s"), Duration::from_secs(30));
        assert_eq!(secs("1m"), Duration::from_secs(60));
        assert_eq!(secs("500ms"), Duration::from_millis(500));
        assert_eq!(secs("2h"), Duration::from_secs(7_200));
        assert_eq!(secs(" 45 "), Duration::from_secs(45));
        assert_eq!(secs("1.5s"), Duration::from_millis(1_500));
        for bad in ["", "s", "abc", "-5s", "1e99s", "nan", "10x"] {
            assert!(parse_duration(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn stages_read_as_users_and_duration_pairs() {
        let stages = parse_stages("10:30s, 50:1m").unwrap();
        assert_eq!(
            stages,
            [
                Stage {
                    vus: 10,
                    duration_ms: 30_000
                },
                Stage {
                    vus: 50,
                    duration_ms: 60_000
                },
            ]
        );
        for bad in ["", "10", "x:30s", "10:", ":5s"] {
            assert!(parse_stages(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse_stages("10:30s,,").unwrap().len(), 1);
    }
}
