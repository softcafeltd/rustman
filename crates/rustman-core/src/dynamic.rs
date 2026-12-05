//! Postman's built-in `{{$name}}` variables, generated locally.

use crate::time::now_millis;

/// The value of the dynamic variable `name`, or `None` when it isn't one.
/// Every call makes a new value, as in Postman.
pub fn resolve(name: &str) -> Option<String> {
    resolve_with(name, now_millis(), uuid::Uuid::new_v4())
}

/// The built-in `{{$name}}` variables, as offered for completion.
pub const DYNAMIC_NAMES: &[&str] = &[
    "$guid",
    "$randomUUID",
    "$timestamp",
    "$isoTimestamp",
    "$randomInt",
];

pub fn is_dynamic(name: &str) -> bool {
    resolve_with(name, 0, uuid::Uuid::nil()).is_some()
}

fn resolve_with(name: &str, now_millis: i64, random: uuid::Uuid) -> Option<String> {
    match name {
        "$guid" | "$randomUUID" => Some(random.to_string()),
        "$timestamp" => Some(now_millis.div_euclid(1000).to_string()),
        "$isoTimestamp" => Some(iso_timestamp(now_millis)),
        "$randomInt" => Some((random.as_u128() % 1001).to_string()),
        _ => None,
    }
}

fn iso_timestamp(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let milli = millis.rem_euclid(1000);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let in_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{milli:03}Z",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    )
}

pub(crate) fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_iso_timestamp_matches_known_instants() {
        assert_eq!(iso_timestamp(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_timestamp(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso_timestamp(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso_timestamp(-1), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn timestamp_is_whole_seconds() {
        assert_eq!(
            resolve_with("$timestamp", 1_700_000_000_999, uuid::Uuid::nil()).unwrap(),
            "1700000000"
        );
    }

    #[test]
    fn random_int_stays_in_postmans_range() {
        for _ in 0..200 {
            let value: u32 = resolve("$randomInt").unwrap().parse().unwrap();
            assert!(value <= 1000);
        }
    }

    #[test]
    fn guids_are_fresh_and_valid() {
        let a = resolve("$guid").unwrap();
        let b = resolve("$randomUUID").unwrap();
        assert_ne!(a, b);
        assert!(uuid::Uuid::parse_str(&a).is_ok());
    }

    #[test]
    fn unknown_names_are_left_alone() {
        assert_eq!(resolve("$nope"), None);
        assert_eq!(resolve("guid"), None);
    }
}
