//! A collection variable: Postman's variable, with its type and its initial
//! and current values.

use serde::{Deserialize, Serialize};

/// Whether a variable's value is masked and kept out of shared files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VariableKind {
    #[default]
    Default,
    Secret,
}

impl VariableKind {
    /// The kind a Postman `type` names. Every type but `secret` is plain text.
    pub fn from_postman(postman_type: &str) -> Self {
        if postman_type == "secret" {
            Self::Secret
        } else {
            Self::Default
        }
    }

    /// The `type` Postman writes for this kind.
    pub fn postman_type(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Secret => "secret",
        }
    }
}

/// A variable of a collection, usable in every request of it as `{{key}}`.
///
/// `value` is the initial value: what a shared file and a Postman export
/// carry. `current` is this machine's own value, which wins when set, and is
/// never written to a shared file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    pub id: String,
    pub key: String,
    pub value: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "is_default_kind")]
    pub kind: VariableKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_default_kind(kind: &VariableKind) -> bool {
    *kind == VariableKind::Default
}

impl Variable {
    /// An enabled, empty, plain variable with a fresh id.
    pub fn new_empty() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            key: String::new(),
            value: String::new(),
            enabled: true,
            description: String::new(),
            kind: VariableKind::Default,
            current: None,
        }
    }

    /// The value requests resolve with: the current value when there is one,
    /// else the initial one.
    pub fn effective_value(&self) -> &str {
        self.current.as_deref().unwrap_or(&self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(value: &str, current: Option<&str>) -> Variable {
        Variable {
            key: "k".into(),
            value: value.into(),
            current: current.map(str::to_owned),
            ..Variable::new_empty()
        }
    }

    #[test]
    fn the_current_value_wins_even_when_empty() {
        assert_eq!(variable("initial", None).effective_value(), "initial");
        assert_eq!(variable("initial", Some("mine")).effective_value(), "mine");
        assert_eq!(variable("initial", Some("")).effective_value(), "");
    }

    #[test]
    fn a_plain_variable_with_no_current_value_serializes_like_a_row() {
        let json = serde_json::to_value(variable("v", None)).unwrap();
        let mut keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["enabled", "id", "key", "value"]);
    }

    #[test]
    fn rows_saved_before_types_existed_still_load() {
        let old = r#"{"id":"1","key":"a","value":"b","enabled":false}"#;
        let loaded: Variable = serde_json::from_str(old).unwrap();
        assert_eq!(loaded.kind, VariableKind::Default);
        assert_eq!(loaded.current, None);
        assert!(!loaded.enabled);
    }

    #[test]
    fn only_secret_is_secret() {
        assert_eq!(VariableKind::from_postman("secret"), VariableKind::Secret);
        for other in ["default", "any", "string", ""] {
            assert_eq!(VariableKind::from_postman(other), VariableKind::Default);
        }
    }
}
