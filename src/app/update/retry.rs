use rustman_core::retry::{Backoff, MAX_RETRIES, MAX_WAIT, Retry};

use crate::message::RetryEdit;

/// Applies `edit` to a request's retry setting; whether anything changed.
pub(super) fn edit(retry: &mut Option<Retry>, edit: RetryEdit) -> bool {
    let before = *retry;
    match edit {
        RetryEdit::Enabled(true) => {
            retry.get_or_insert_with(Retry::default);
        }
        RetryEdit::Enabled(false) => *retry = None,
        other => {
            let Some(setting) = retry.as_mut() else {
                return false;
            };
            apply(setting, other);
        }
    }
    *retry != before
}

fn apply(setting: &mut Retry, edit: RetryEdit) {
    match edit {
        RetryEdit::Enabled(_) => {}
        RetryEdit::Count(text) => {
            if let Some(count) = digits(&text) {
                setting.count =
                    u8::try_from(count.min(u64::from(MAX_RETRIES))).unwrap_or(MAX_RETRIES);
            }
        }
        RetryEdit::DelayMs(text) => {
            if let Some(delay) = digits(&text) {
                let longest = u64::try_from(MAX_WAIT.as_millis()).unwrap_or(u64::MAX);
                setting.delay_ms = delay.min(longest);
            }
        }
        RetryEdit::Exponential(on) => {
            setting.backoff = if on {
                Backoff::Exponential
            } else {
                Backoff::Fixed
            };
        }
        RetryEdit::Network(on) => setting.on.network = on,
        RetryEdit::ServerErrors(on) => setting.on.status_5xx = on,
        RetryEdit::RateLimits(on) => setting.on.status_429 = on,
    }
}

/// The number `text` holds, or `None` for anything but digits. Empty is 0, so
/// a field can be cleared before typing.
fn digits(text: &str) -> Option<u64> {
    if !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(
        text.parse()
            .unwrap_or(if text.is_empty() { 0 } else { u64::MAX }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> Option<Retry> {
        let mut retry = None;
        assert!(edit(&mut retry, RetryEdit::Enabled(true)));
        retry
    }

    #[test]
    fn switching_it_on_gives_the_defaults_and_off_removes_it() {
        let mut retry = enabled();
        assert_eq!(retry, Some(Retry::default()));
        assert!(!edit(&mut retry, RetryEdit::Enabled(true)), "already on");
        assert!(edit(&mut retry, RetryEdit::Enabled(false)));
        assert_eq!(retry, None);
        assert!(!edit(&mut retry, RetryEdit::Enabled(false)));
    }

    #[test]
    fn edits_to_a_setting_that_is_off_change_nothing() {
        let mut retry = None;
        assert!(!edit(&mut retry, RetryEdit::Count("5".into())));
        assert_eq!(retry, None);
    }

    #[test]
    fn the_count_and_delay_take_digits_and_stay_within_their_limits() {
        let mut retry = enabled();
        assert!(edit(&mut retry, RetryEdit::Count("7".into())));
        assert_eq!(retry.unwrap().count, 7);
        assert!(edit(&mut retry, RetryEdit::Count("99".into())));
        assert_eq!(retry.unwrap().count, MAX_RETRIES);
        assert!(!edit(&mut retry, RetryEdit::Count("x".into())));
        assert!(edit(&mut retry, RetryEdit::DelayMs("1500".into())));
        assert_eq!(retry.unwrap().delay_ms, 1500);
        assert!(edit(
            &mut retry,
            RetryEdit::DelayMs("99999999999999999999999".into())
        ));
        assert_eq!(retry.unwrap().delay_ms, 60_000);
        assert!(edit(&mut retry, RetryEdit::DelayMs(String::new())));
        assert_eq!(retry.unwrap().delay_ms, 0);
    }

    #[test]
    fn the_backoff_and_each_trigger_switch_on_their_own() {
        let mut retry = enabled();
        assert!(edit(&mut retry, RetryEdit::Exponential(false)));
        assert_eq!(retry.unwrap().backoff, Backoff::Fixed);
        assert!(edit(&mut retry, RetryEdit::Network(false)));
        assert!(edit(&mut retry, RetryEdit::ServerErrors(false)));
        assert!(edit(&mut retry, RetryEdit::RateLimits(false)));
        let on = retry.unwrap().on;
        assert!(!on.network && !on.status_5xx && !on.status_429);
    }
}
