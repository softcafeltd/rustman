use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::AppEnvironment;
use crate::domain::group::Group;

use super::metrics::{LoadSummary, SecondStats};
use super::threshold::Threshold;

pub const MAX_VUS: u32 = 2_000;
pub const MAX_DURATION: Duration = Duration::from_secs(3_600);
pub const MAX_STAGES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub vus: u32,
    pub duration_ms: u64,
}

impl Stage {
    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.duration_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Profile {
    Constant {
        vus: u32,
        duration_ms: u64,
    },
    Ramp {
        stages: Vec<Stage>,
    },
    Rate {
        rps: u32,
        duration_ms: u64,
        max_vus: u32,
    },
}

impl Profile {
    pub fn duration(&self) -> Duration {
        match self {
            Self::Constant { duration_ms, .. } | Self::Rate { duration_ms, .. } => {
                Duration::from_millis(*duration_ms)
            }
            Self::Ramp { stages } => stages.iter().map(Stage::duration).sum(),
        }
    }

    pub fn peak_vus(&self) -> u32 {
        match self {
            Self::Constant { vus, .. } => *vus,
            Self::Ramp { stages } => stages.iter().map(|s| s.vus).max().unwrap_or(0),
            Self::Rate { max_vus, .. } => *max_vus,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let duration = self.duration();
        if duration.is_zero() {
            return Err("The run needs a duration longer than zero".to_owned());
        }
        if duration > MAX_DURATION {
            return Err("A load run can last at most 1 hour".to_owned());
        }
        if self.peak_vus() == 0 {
            return Err("The run needs at least 1 virtual user".to_owned());
        }
        if self.peak_vus() > MAX_VUS {
            return Err(format!(
                "A load run can use at most {MAX_VUS} virtual users"
            ));
        }
        match self {
            Self::Ramp { stages } if stages.len() > MAX_STAGES => {
                Err(format!("A ramp can have at most {MAX_STAGES} stages"))
            }
            Self::Ramp { stages } if stages.iter().any(|s| s.duration_ms == 0) => {
                Err("Every stage needs a duration longer than zero".to_owned())
            }
            Self::Rate { rps: 0, .. } => {
                Err("The rate needs at least 1 request per second".to_owned())
            }
            _ => Ok(()),
        }
    }

    pub fn target_vus(&self, elapsed: Duration) -> u32 {
        match self {
            Self::Constant { vus, .. } => *vus,
            Self::Rate { max_vus, .. } => *max_vus,
            Self::Ramp { stages } => ramp_vus(stages, elapsed),
        }
    }
}

fn ramp_vus(stages: &[Stage], elapsed: Duration) -> u32 {
    let mut from = 0_u64;
    let mut start = Duration::ZERO;
    for stage in stages {
        let end = start + stage.duration();
        let to = u64::from(stage.vus);
        if elapsed < end {
            let into = u64::try_from((elapsed - start).as_millis()).unwrap_or(u64::MAX);
            let span = stage.duration_ms.max(1);
            let level = if to >= from {
                from + (to - from) * into / span
            } else {
                from - (from - to) * into / span
            };
            return u32::try_from(level).unwrap_or(u32::MAX);
        }
        from = to;
        start = end;
    }
    u32::try_from(from).unwrap_or(u32::MAX)
}

#[derive(Debug, Clone)]
pub struct LoadPlan {
    pub collection: Collection,
    pub groups: Vec<Group>,
    pub requests: Vec<SavedRequest>,
    pub profile: Profile,
    pub think_time: Duration,
    pub scripts: bool,
    pub env: AppEnvironment,
    pub thresholds: Vec<Threshold>,
}

impl LoadPlan {
    pub fn validate(&self) -> Result<(), String> {
        if self.requests.is_empty() {
            return Err("There is no request to run".to_owned());
        }
        self.profile.validate()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadEvent {
    Tick(SecondStats),
    Done(LoadSummary),
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> Profile {
        Profile::Ramp {
            stages: vec![
                Stage {
                    vus: 10,
                    duration_ms: 10_000,
                },
                Stage {
                    vus: 10,
                    duration_ms: 20_000,
                },
                Stage {
                    vus: 0,
                    duration_ms: 10_000,
                },
            ],
        }
    }

    #[test]
    fn a_ramp_climbs_holds_and_falls() {
        let profile = ramp();
        let at = |s| profile.target_vus(Duration::from_secs(s));
        assert_eq!((at(0), at(5), at(10), at(20), at(30)), (0, 5, 10, 10, 10));
        assert_eq!((at(35), at(40), at(99)), (5, 0, 0));
        assert_eq!(profile.duration(), Duration::from_secs(40));
        assert_eq!(profile.peak_vus(), 10);
    }

    #[test]
    fn constant_and_rate_profiles_hold_their_users() {
        let constant = Profile::Constant {
            vus: 7,
            duration_ms: 1_000,
        };
        let rate = Profile::Rate {
            rps: 50,
            duration_ms: 1_000,
            max_vus: 20,
        };
        assert_eq!(constant.target_vus(Duration::from_millis(999)), 7);
        assert_eq!(rate.target_vus(Duration::ZERO), 20);
    }

    #[test]
    fn limits_and_nonsense_are_refused_with_a_reason() {
        let bad = [
            Profile::Constant {
                vus: 0,
                duration_ms: 1_000,
            },
            Profile::Constant {
                vus: 1,
                duration_ms: 0,
            },
            Profile::Constant {
                vus: MAX_VUS + 1,
                duration_ms: 1_000,
            },
            Profile::Constant {
                vus: 1,
                duration_ms: 3_600_001,
            },
            Profile::Rate {
                rps: 0,
                duration_ms: 1_000,
                max_vus: 1,
            },
            Profile::Ramp {
                stages: vec![Stage {
                    vus: 1,
                    duration_ms: 0,
                }],
            },
        ];
        for profile in bad {
            assert!(profile.validate().is_err(), "{profile:?}");
        }
        assert!(ramp().validate().is_ok());
    }
}
