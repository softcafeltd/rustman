use std::time::Duration;

use serde_json::{Map, Number, Value};
use similar::{ChangeTag, TextDiffConfig};

pub const MAX_DIFF_BYTES: usize = 2_000_000;
const DIFF_BUDGET: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub change: Change,
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Diff {
    pub lines: Vec<DiffLine>,
    pub added: usize,
    pub removed: usize,
}

impl Diff {
    pub fn is_identical(&self) -> bool {
        self.added == 0 && self.removed == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiffError {
    #[error("a body over {} MB is too large to compare", MAX_DIFF_BYTES / 1_000_000)]
    TooLarge,
}

pub fn diff_lines(left: &str, right: &str) -> Result<Diff, DiffError> {
    if left.len() > MAX_DIFF_BYTES || right.len() > MAX_DIFF_BYTES {
        return Err(DiffError::TooLarge);
    }
    let left = left.replace("\r\n", "\n");
    let right = right.replace("\r\n", "\n");
    let diff = TextDiffConfig::default()
        .timeout(DIFF_BUDGET)
        .diff_lines(&left, &right);
    let mut out = Diff::default();
    for change in diff.iter_all_changes() {
        let kind = match change.tag() {
            ChangeTag::Equal => Change::Equal,
            ChangeTag::Delete => {
                out.removed += 1;
                Change::Delete
            }
            ChangeTag::Insert => {
                out.added += 1;
                Change::Insert
            }
        };
        out.lines.push(DiffLine {
            change: kind,
            left: change.old_index().map(|i| i + 1),
            right: change.new_index().map(|i| i + 1),
            text: change.value().trim_end_matches('\n').to_owned(),
        });
    }
    Ok(out)
}

pub fn normalise_json(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    serde_json::to_string_pretty(&canonical(value)).ok()
}

fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, field)| (key, canonical(field)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        Value::Number(number) => Value::Number(whole_float_as_integer(number)),
        other => other,
    }
}

fn whole_float_as_integer(number: Number) -> Number {
    match number.as_f64() {
        Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 =>
        {
            #[allow(clippy::cast_possible_truncation)]
            Number::from(float as i64)
        }
        _ => number,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(diff: &Diff) -> Vec<(Change, &str)> {
        diff.lines
            .iter()
            .map(|l| (l.change, l.text.as_str()))
            .collect()
    }

    #[test]
    fn identical_text_has_no_changes() {
        let diff = diff_lines("a\nb\n", "a\nb\n").unwrap();
        assert!(diff.is_identical());
        assert_eq!(diff.lines.len(), 2);
    }

    #[test]
    fn empty_against_empty_is_identical_and_empty() {
        let diff = diff_lines("", "").unwrap();
        assert!(diff.is_identical() && diff.lines.is_empty());
    }

    #[test]
    fn an_added_and_a_removed_line_are_counted_with_their_numbers() {
        let diff = diff_lines("a\nb\nc\n", "a\nc\nd\n").unwrap();
        assert_eq!((diff.added, diff.removed), (1, 1));
        assert_eq!(
            changes(&diff),
            vec![
                (Change::Equal, "a"),
                (Change::Delete, "b"),
                (Change::Equal, "c"),
                (Change::Insert, "d"),
            ]
        );
        let removed = diff
            .lines
            .iter()
            .find(|l| l.change == Change::Delete)
            .unwrap();
        assert_eq!((removed.left, removed.right), (Some(2), None));
        let added = diff
            .lines
            .iter()
            .find(|l| l.change == Change::Insert)
            .unwrap();
        assert_eq!((added.left, added.right), (None, Some(3)));
    }

    #[test]
    fn a_moved_block_shows_as_a_delete_and_an_insert() {
        let diff = diff_lines("a\nb\nc\nd\n", "c\nd\na\nb\n").unwrap();
        assert_eq!(diff.added, diff.removed);
        assert!(!diff.is_identical());
    }

    #[test]
    fn crlf_and_lf_are_the_same_text() {
        assert!(diff_lines("a\r\nb\r\n", "a\nb\n").unwrap().is_identical());
    }

    #[test]
    fn a_missing_final_newline_is_not_a_changed_line_of_text() {
        let diff = diff_lines("a\nb", "a\nb\n").unwrap();
        assert_eq!(diff.lines.iter().filter(|l| l.text == "b").count(), 2);
    }

    #[test]
    fn input_over_the_cap_is_refused() {
        let huge = "x".repeat(MAX_DIFF_BYTES + 1);
        assert_eq!(diff_lines(&huge, "x"), Err(DiffError::TooLarge));
        assert_eq!(diff_lines("x", &huge), Err(DiffError::TooLarge));
    }

    #[test]
    fn many_lines_diff_within_the_budget() {
        let left: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        let right: String = (0..20_000)
            .map(|i| {
                if i % 1000 == 0 {
                    format!("changed {i}\n")
                } else {
                    format!("line {i}\n")
                }
            })
            .collect();
        let diff = diff_lines(&left, &right).unwrap();
        assert_eq!((diff.added, diff.removed), (20, 20));
    }

    #[test]
    fn key_order_and_whitespace_do_not_survive_normalising() {
        let a = normalise_json(r#"{"b":1,"a":{"y":[1,2],"x":null}}"#).unwrap();
        let b = normalise_json("{\n \"a\": {\"x\": null, \"y\": [1, 2]},\n \"b\": 1\n}").unwrap();
        assert_eq!(a, b);
        assert!(diff_lines(&a, &b).unwrap().is_identical());
    }

    #[test]
    fn array_order_is_kept() {
        assert_ne!(normalise_json("[1,2]"), normalise_json("[2,1]"));
    }

    #[test]
    fn number_forms_of_the_same_value_match() {
        assert_eq!(normalise_json("[1.0]"), normalise_json("[1]"));
        assert_ne!(normalise_json("[1.5]"), normalise_json("[1]"));
    }

    #[test]
    fn text_that_is_not_json_is_not_normalised() {
        assert_eq!(normalise_json("<html>"), None);
        assert_eq!(normalise_json(""), None);
    }
}
