use std::collections::HashMap;

use crate::domain::environment::AppEnvironment;
use crate::domain::request::HttpMethod;

pub const SNOOZE_MINUTES: i64 = 10;
const SNOOZE_MS: i64 = SNOOZE_MINUTES * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSend {
    pub tab_id: String,
    pub env_id: String,
    pub env_name: String,
    pub method: HttpMethod,
    pub snooze: bool,
}

#[derive(Debug, Default)]
pub struct Protection {
    pub pending: Option<PendingSend>,
    snoozed_until: HashMap<String, i64>,
    confirmed_env_by_tab: HashMap<String, String>,
}

impl Protection {
    pub fn question_for(
        &self,
        env: Option<&AppEnvironment>,
        tab_id: &str,
        method: &HttpMethod,
        now_ms: i64,
    ) -> Option<PendingSend> {
        let env = env.filter(|env| env.needs_confirmation_for(method))?;
        let confirmed = self.confirmed_env_by_tab.get(tab_id) == Some(&env.id);
        if confirmed || self.snoozed_until(&env.id, now_ms).is_some() {
            return None;
        }
        Some(PendingSend {
            tab_id: tab_id.to_owned(),
            env_id: env.id.clone(),
            env_name: env.name.clone(),
            method: method.clone(),
            snooze: false,
        })
    }

    pub fn confirm(&mut self, now_ms: i64) -> Option<PendingSend> {
        let pending = self.pending.take()?;
        self.confirmed_env_by_tab
            .insert(pending.tab_id.clone(), pending.env_id.clone());
        if pending.snooze {
            self.snoozed_until
                .insert(pending.env_id.clone(), now_ms + SNOOZE_MS);
        }
        Some(pending)
    }

    pub fn forget_confirmation(&mut self, tab_id: &str) {
        self.confirmed_env_by_tab.remove(tab_id);
    }

    pub fn ask_again(&mut self, env_id: &str) {
        self.snoozed_until.remove(env_id);
    }

    pub fn snoozed_until(&self, env_id: &str, now_ms: i64) -> Option<i64> {
        self.snoozed_until
            .get(env_id)
            .copied()
            .filter(|until| (now_ms..=now_ms + SNOOZE_MS).contains(until))
    }
}

pub fn is_unacknowledged(env: &AppEnvironment, acknowledged_env: Option<&str>) -> bool {
    env.protected && acknowledged_env != Some(env.id.as_str())
}

pub fn acknowledgement_label(env_name: &str) -> String {
    format!("I understand this targets {env_name}")
}

pub fn acknowledgement_needed(env_name: &str) -> String {
    format!(
        "{env_name} is protected. Tick “{}” first",
        acknowledgement_label(env_name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn production() -> AppEnvironment {
        AppEnvironment {
            id: "prod".into(),
            name: "production".into(),
            protected: true,
            ..AppEnvironment::default()
        }
    }

    fn asks(protection: &Protection, tab_id: &str, now_ms: i64) -> bool {
        protection
            .question_for(Some(&production()), tab_id, &HttpMethod::Post, now_ms)
            .is_some()
    }

    #[test]
    fn a_confirmation_covers_one_tab_until_it_is_forgotten() {
        let mut protection = Protection::default();
        protection.pending =
            protection.question_for(Some(&production()), "a", &HttpMethod::Post, 0);
        assert!(protection.confirm(0).is_some());
        assert!(!asks(&protection, "a", 0));
        assert!(asks(&protection, "b", 0));
        protection.forget_confirmation("a");
        assert!(asks(&protection, "a", 0));
    }

    #[test]
    fn a_snooze_covers_every_tab_for_ten_minutes_or_until_asked_again() {
        let mut protection = Protection::default();
        let question = protection.question_for(Some(&production()), "a", &HttpMethod::Post, 0);
        protection.pending = question.map(|pending| PendingSend {
            snooze: true,
            ..pending
        });
        let start = 1_000_000;
        protection.confirm(start);
        assert!(!asks(&protection, "b", start + SNOOZE_MS));
        assert!(asks(&protection, "b", start + SNOOZE_MS + 1));
        assert!(
            asks(&protection, "b", start - 1),
            "a clock set back does not lengthen the snooze"
        );
        protection.ask_again("prod");
        assert!(asks(&protection, "b", start));
    }
}
