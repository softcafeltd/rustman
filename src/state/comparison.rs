use rustman_core::diff::{Diff, diff_lines, normalise_json};

pub struct Comparison {
    pub left_label: String,
    pub right_label: String,
    pub left: String,
    pub right: String,
    pub normalised: bool,
    pub generation: u64,
    pub result: Option<Result<Diff, String>>,
}

impl Comparison {
    pub fn new(left_label: String, left: String, right_label: String, right: String) -> Self {
        Self {
            left_label,
            right_label,
            left,
            right,
            normalised: false,
            generation: 0,
            result: None,
        }
    }

    pub fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.result = None;
        self.generation
    }

    pub fn inputs(&self) -> (String, String, bool) {
        (self.left.clone(), self.right.clone(), self.normalised)
    }

    pub fn summary(&self) -> String {
        match &self.result {
            None => "Comparing…".to_owned(),
            Some(Err(error)) => error.clone(),
            Some(Ok(diff)) if diff.is_identical() => "No differences".to_owned(),
            Some(Ok(diff)) => format!("{} added, {} removed", diff.added, diff.removed),
        }
    }
}

pub fn compute(left: &str, right: &str, normalised: bool) -> Result<Diff, String> {
    let shown = |text: &str| {
        if normalised {
            normalise_json(text).unwrap_or_else(|| text.to_owned())
        } else {
            text.to_owned()
        }
    };
    diff_lines(&shown(left), &shown(right)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_order_only_differs_until_normalised() {
        let left = r#"{"a":1,"b":2}"#;
        let right = r#"{"b":2,"a":1}"#;
        assert!(!compute(left, right, false).unwrap().is_identical());
        assert!(compute(left, right, true).unwrap().is_identical());
    }

    #[test]
    fn a_new_generation_clears_the_result() {
        let mut c = Comparison::new("a".into(), "x".into(), "b".into(), "y".into());
        c.result = Some(compute("x", "y", false));
        assert_eq!(c.summary(), "1 added, 1 removed");
        assert_eq!(c.next_generation(), 1);
        assert_eq!(c.summary(), "Comparing…");
    }

    #[test]
    fn non_json_text_is_compared_as_it_is_even_when_normalising() {
        assert!(!compute("one", "two", true).unwrap().is_identical());
    }
}
