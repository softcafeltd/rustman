use std::time::Duration;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::load::{
    LoadSetup, LoadSummary, Profile, SecondStats, StoredLoadRun, Threshold, parse_duration,
    parse_stages,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProfileKind {
    #[default]
    Constant,
    Ramp,
    Rate,
}

impl ProfileKind {
    pub const ALL: [Self; 3] = [Self::Constant, Self::Ramp, Self::Rate];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadForm {
    pub kind: ProfileKind,
    pub vus: String,
    pub duration: String,
    pub stages: String,
    pub rps: String,
    pub max_vus: String,
    pub think: String,
    pub scripts: bool,
    pub env_id: Option<String>,
    pub acknowledged_env: Option<String>,
    pub thresholds: String,
}

impl Default for LoadForm {
    fn default() -> Self {
        Self {
            kind: ProfileKind::Constant,
            vus: "10".to_owned(),
            duration: "30s".to_owned(),
            stages: "10:15s, 50:30s, 0:15s".to_owned(),
            rps: "50".to_owned(),
            max_vus: "100".to_owned(),
            think: "0".to_owned(),
            scripts: false,
            env_id: None,
            acknowledged_env: None,
            thresholds: "p95<500ms, error_rate<1%".to_owned(),
        }
    }
}

fn whole(text: &str, what: &str) -> Result<u32, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("{what} must be a whole number, not {text:?}"))
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl LoadForm {
    pub fn profile(&self) -> Result<Profile, String> {
        let profile = match self.kind {
            ProfileKind::Constant => Profile::Constant {
                vus: whole(&self.vus, "Users")?,
                duration_ms: millis(parse_duration(&self.duration)?),
            },
            ProfileKind::Ramp => Profile::Ramp {
                stages: parse_stages(&self.stages)?,
            },
            ProfileKind::Rate => Profile::Rate {
                rps: whole(&self.rps, "Requests per second")?,
                duration_ms: millis(parse_duration(&self.duration)?),
                max_vus: whole(&self.max_vus, "Most users")?,
            },
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn think_time(&self) -> Result<Duration, String> {
        let text = self.think.trim();
        if text.is_empty() {
            return Ok(Duration::ZERO);
        }
        match text.parse::<u64>() {
            Ok(ms) => Ok(Duration::from_millis(ms)),
            Err(_) => parse_duration(text),
        }
    }

    pub fn threshold_list(&self) -> Result<Vec<Threshold>, String> {
        self.thresholds
            .split([',', '\n'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(Threshold::parse)
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadPhase {
    Ready,
    Running,
    Finished,
}

#[derive(Debug)]
pub struct LoadState {
    pub collection_id: String,
    pub title: String,
    pub requests: Vec<SavedRequest>,
    pub form: LoadForm,
    pub phase: LoadPhase,
    pub generation: u64,
    pub cancel: Option<CancellationToken>,
    pub started_at: i64,
    pub setup: Option<LoadSetup>,
    pub series: Vec<SecondStats>,
    pub summary: Option<LoadSummary>,
    pub error: Option<String>,
    pub past_runs: Vec<StoredLoadRun>,
    pub compare: Option<StoredLoadRun>,
}

impl LoadState {
    pub fn is_running(&self) -> bool {
        self.phase == LoadPhase::Running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_form_is_a_valid_plan() {
        let form = LoadForm::default();
        assert!(matches!(
            form.profile(),
            Ok(Profile::Constant {
                vus: 10,
                duration_ms: 30_000
            })
        ));
        assert_eq!(form.threshold_list().unwrap().len(), 2);
        assert_eq!(form.think_time().unwrap(), Duration::ZERO);
    }

    #[test]
    fn every_profile_reads_its_own_fields() {
        let ramp = LoadForm {
            kind: ProfileKind::Ramp,
            ..LoadForm::default()
        };
        assert_eq!(ramp.profile().unwrap().duration(), Duration::from_secs(60));
        let rate = LoadForm {
            kind: ProfileKind::Rate,
            ..LoadForm::default()
        };
        assert!(matches!(
            rate.profile(),
            Ok(Profile::Rate {
                rps: 50,
                max_vus: 100,
                ..
            })
        ));
    }

    #[test]
    fn bad_fields_say_which_one_and_limits_apply() {
        let bad_users = LoadForm {
            vus: "ten".into(),
            ..LoadForm::default()
        };
        assert!(bad_users.profile().unwrap_err().contains("Users"));
        let too_many = LoadForm {
            vus: "5000".into(),
            ..LoadForm::default()
        };
        assert!(too_many.profile().unwrap_err().contains("2000"));
        let bad_duration = LoadForm {
            duration: "soon".into(),
            ..LoadForm::default()
        };
        assert!(bad_duration.profile().is_err());
        let bad_threshold = LoadForm {
            thresholds: "p95 fast".into(),
            ..LoadForm::default()
        };
        assert!(bad_threshold.threshold_list().is_err());
        let blank = LoadForm {
            thresholds: " , ".into(),
            ..LoadForm::default()
        };
        assert!(blank.threshold_list().unwrap().is_empty());
    }

    #[test]
    fn think_time_takes_plain_milliseconds_or_a_unit() {
        let think = |text: &str| {
            LoadForm {
                think: text.into(),
                ..LoadForm::default()
            }
            .think_time()
        };
        assert_eq!(think("250").unwrap(), Duration::from_millis(250));
        assert_eq!(think("2s").unwrap(), Duration::from_secs(2));
        assert_eq!(think("").unwrap(), Duration::ZERO);
        assert!(think("later").is_err());
    }
}
