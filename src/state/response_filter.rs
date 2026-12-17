use iced_code_editor::CodeEditor;
use rustman_core::json_path::{FilterError, Filtered};

use crate::state::tabs::{RequestTabState, make_code_editor};

pub enum FilterStatus {
    Idle,
    Running,
    Matches { count: usize, truncated: bool },
    NoMatch,
    BadPath(String),
    NotJson,
}

pub struct ResponseFilter {
    pub query: String,
    pub generation: u64,
    pub status: FilterStatus,
    pub only_path: Option<String>,
    pub only_value: Option<String>,
    pub editor: CodeEditor,
    pub has_result: bool,
}

impl ResponseFilter {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            generation: 0,
            status: FilterStatus::Idle,
            only_path: None,
            only_value: None,
            editor: make_code_editor("", "json"),
            has_result: false,
        }
    }

    pub fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    pub fn clear_result(&mut self) {
        self.has_result = false;
        self.only_path = None;
        self.only_value = None;
        self.editor = make_code_editor("", "json");
    }

    pub fn apply(&mut self, result: Result<Filtered, FilterError>) {
        match result {
            Ok(found) if found.count == 0 => {
                self.clear_result();
                self.status = FilterStatus::NoMatch;
            }
            Ok(found) => {
                self.editor = make_code_editor(&found.text, "json");
                self.has_result = true;
                self.only_path = found.only_path;
                self.only_value = found.only_value;
                self.status = FilterStatus::Matches {
                    count: found.count,
                    truncated: found.truncated,
                };
            }
            Err(FilterError::NotJson) => {
                self.clear_result();
                self.status = FilterStatus::NotJson;
            }
            Err(FilterError::BadPath(error)) => {
                self.status = FilterStatus::BadPath(error.to_string());
            }
        }
    }

    pub fn status_text(&self) -> String {
        match &self.status {
            FilterStatus::Idle => String::new(),
            FilterStatus::Running => "Filtering…".to_owned(),
            FilterStatus::Matches { count, truncated } => {
                let noun = if *count == 1 { "match" } else { "matches" };
                if *truncated {
                    format!("{count} {noun}, more not shown")
                } else {
                    format!("{count} {noun}")
                }
            }
            FilterStatus::NoMatch => "No match".to_owned(),
            FilterStatus::BadPath(error) => error.clone(),
            FilterStatus::NotJson => "Not JSON".to_owned(),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(
            self.status,
            FilterStatus::BadPath(_) | FilterStatus::NotJson
        )
    }
}

impl RequestTabState {
    pub fn filter_unavailable(&self) -> Option<&'static str> {
        let response = self.response.as_ref()?;
        if response.is_binary || response.body_stored {
            return Some("Only a complete text response can be filtered.");
        }
        if !self.viewer_full_is_json {
            return Some("Only a JSON response can be filtered.");
        }
        None
    }
}

impl Default for ResponseFilter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use rustman_core::json_path::filter_body;

    use super::*;

    #[test]
    fn a_match_fills_the_editor_and_a_bad_path_keeps_it() {
        let mut filter = ResponseFilter::new();
        filter.apply(filter_body("{\"a\":[1,2]}", "$.a[*]"));
        assert!(filter.has_result);
        assert_eq!(filter.status_text(), "2 matches");
        assert_eq!(filter.only_path, None);
        filter.apply(filter_body("{\"a\":[1,2]}", "$.a[1]"));
        assert_eq!(filter.only_path.as_deref(), Some("$.a[1]"));
        assert_eq!(filter.status_text(), "1 match");
        let before = filter.editor.content();
        filter.apply(filter_body("{\"a\":1}", "$."));
        assert!(filter.is_error());
        assert!(filter.has_result);
        assert_eq!(filter.editor.content(), before);
    }

    #[test]
    fn no_match_and_not_json_clear_the_result() {
        let mut filter = ResponseFilter::new();
        filter.apply(filter_body("{\"a\":1}", "$.a"));
        filter.apply(filter_body("{\"a\":1}", "$.b"));
        assert!(!filter.has_result);
        assert_eq!(filter.status_text(), "No match");
        filter.apply(filter_body("nope", "$.b"));
        assert_eq!(filter.status_text(), "Not JSON");
        assert!(filter.is_error());
    }

    #[test]
    fn generations_only_grow() {
        let mut filter = ResponseFilter::new();
        assert_eq!(filter.next_generation(), 1);
        assert_eq!(filter.next_generation(), 2);
    }
}
