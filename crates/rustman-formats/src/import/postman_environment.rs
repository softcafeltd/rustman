//! Postman environment files (`*.postman_environment.json`): import and export.

use std::collections::HashMap;

use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::variable::{Variable, VariableKind};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct EnvironmentFile {
    #[serde(default)]
    name: String,
    values: Vec<EnvironmentValue>,
    #[serde(rename = "_postman_variable_scope", default)]
    scope: String,
}

#[derive(Deserialize)]
struct EnvironmentValue {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: Value,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(rename = "type", default)]
    kind: String,
}

fn enabled_by_default() -> bool {
    true
}

/// An environment and what it couldn't carry over.
#[derive(Debug, Clone)]
pub struct ImportedEnvironment {
    pub environment: AppEnvironment,
    pub warnings: Vec<String>,
}

/// Whether `text` is a Postman environment (or globals) file rather than a
/// collection: a JSON object with a `values` list and no `item` list.
pub fn looks_like_environment(text: &str) -> bool {
    let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    object.get("values").is_some_and(Value::is_array)
        && !object.contains_key("item")
        && !object.contains_key("info")
}

/// Whether `text` is a Postman globals export: an environment-shaped file
/// whose `_postman_variable_scope` is `globals`.
pub fn looks_like_globals(text: &str) -> bool {
    looks_like_environment(text)
        && serde_json::from_str::<EnvironmentFile>(text).is_ok_and(|file| file.scope == "globals")
}

/// Global variables and what couldn't carry over.
#[derive(Debug, Clone)]
pub struct ImportedGlobals {
    pub variables: Vec<Variable>,
    pub warnings: Vec<String>,
}

/// The variables of a Postman globals file. Unlike an environment, a global
/// keeps its disabled flag and its secret type, since globals are
/// [`Variable`]s; a repeated key keeps its first value.
pub fn import_globals(text: &str) -> Result<ImportedGlobals, String> {
    let file: EnvironmentFile =
        serde_json::from_str(text).map_err(|e| format!("Invalid Postman globals file: {e}"))?;
    let mut variables: Vec<Variable> = Vec::new();
    let mut repeated = 0_usize;
    for entry in file.values {
        let key = entry.key.trim().to_owned();
        if key.is_empty() {
            continue;
        }
        if variables.iter().any(|v| v.key == key) {
            repeated += 1;
            continue;
        }
        variables.push(Variable {
            key,
            value: match entry.value {
                Value::Null => String::new(),
                Value::String(text) => text,
                other => other.to_string(),
            },
            enabled: entry.enabled,
            kind: if entry.kind == "secret" { VariableKind::Secret } else { VariableKind::Default },
            ..Variable::new_empty()
        });
    }
    let warnings = (repeated > 0)
        .then(|| format!("{repeated} repeated global variable(s) were left out"))
        .into_iter()
        .collect();
    Ok(ImportedGlobals { variables, warnings })
}

/// The environment `text` describes, inactive and under a new id. A disabled
/// value is left out, since an environment here has no off switch for one,
/// and a repeated key keeps its first value.
pub fn import(text: &str) -> Result<ImportedEnvironment, String> {
    let file: EnvironmentFile =
        serde_json::from_str(text).map_err(|e| format!("Invalid Postman environment: {e}"))?;
    let mut variables = HashMap::new();
    let mut disabled = 0_usize;
    let mut secrets = 0_usize;
    for entry in file.values {
        let key = entry.key.trim().to_owned();
        if key.is_empty() {
            continue;
        }
        if !entry.enabled {
            disabled += 1;
            continue;
        }
        secrets += usize::from(entry.kind == "secret");
        let value = match entry.value {
            Value::Null => String::new(),
            Value::String(text) => text,
            other => other.to_string(),
        };
        variables.entry(key).or_insert(value);
    }
    let name = if file.name.trim().is_empty() {
        "Imported environment".to_owned()
    } else {
        file.name
    };
    let warnings = [
        (disabled > 0).then(|| format!("\"{name}\": {disabled} disabled variable(s) were left out")),
        (secrets > 0).then(|| format!("\"{name}\": {secrets} secret variable(s) were imported as plain values")),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(ImportedEnvironment {
        environment: AppEnvironment {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            variables,
            is_active: false,
        },
        warnings,
    })
}

/// `environment` as a Postman environment file, variables in name order.
pub fn export(environment: &AppEnvironment) -> String {
    let mut keys: Vec<&String> = environment.variables.keys().collect();
    keys.sort();
    let values: Vec<Value> = keys
        .into_iter()
        .map(|key| {
            json!({
                "key": key,
                "value": environment.variables[key],
                "type": "default",
                "enabled": true,
            })
        })
        .collect();
    let file = json!({
        "id": environment.id,
        "name": environment.name,
        "values": values,
        "_postman_variable_scope": "environment",
    });
    serde_json::to_string_pretty(&file).expect("a JSON value always serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{
        "id": "e1", "name": "Staging",
        "values": [
            {"key": "base_url", "value": "https://staging.example.com", "type": "default", "enabled": true},
            {"key": "retries", "value": 3, "enabled": true},
            {"key": "old", "value": "x", "enabled": false},
            {"key": "base_url", "value": "https://dup.example.com", "enabled": true},
            {"key": "  ", "value": "blank key"}
        ],
        "_postman_variable_scope": "environment"
    }"#;

    #[test]
    fn a_file_is_told_apart_from_a_collection() {
        assert!(looks_like_environment(FILE));
        assert!(!looks_like_environment(r#"{"info": {"name": "c"}, "item": []}"#));
        assert!(!looks_like_environment(r#"{"values": 5}"#));
        assert!(!looks_like_environment("not json"));
    }

    #[test]
    fn values_import_as_text_and_disabled_ones_are_reported() {
        let imported = import(FILE).unwrap();
        let env = &imported.environment;
        assert_eq!(env.name, "Staging");
        assert!(!env.is_active);
        assert_ne!(env.id, "e1", "the id is new, so importing twice never overwrites");
        assert_eq!(env.variables["base_url"], "https://staging.example.com", "the first of a repeated key wins");
        assert_eq!(env.variables["retries"], "3");
        assert!(!env.variables.contains_key("old"));
        assert_eq!(env.variables.len(), 2);
        assert_eq!(imported.warnings, ["\"Staging\": 1 disabled variable(s) were left out"]);
    }

    #[test]
    fn secret_values_are_imported_as_plain_text_and_reported() {
        let imported = import(
            r#"{"name": "Prod", "values": [{"key": "token", "value": "s3cret", "type": "secret", "enabled": true}]}"#,
        )
        .unwrap();
        assert_eq!(imported.environment.variables["token"], "s3cret");
        assert_eq!(imported.warnings, ["\"Prod\": 1 secret variable(s) were imported as plain values"]);
    }

    #[test]
    fn an_export_imports_back_and_lists_names_in_order() {
        let original = import(FILE).unwrap().environment;
        let text = export(&original);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        let keys: Vec<&str> = parsed["values"].as_array().unwrap().iter().map(|v| v["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["base_url", "retries"]);
        assert_eq!(parsed["_postman_variable_scope"], "environment");

        let back = import(&text).unwrap().environment;
        assert_eq!(back.name, original.name);
        assert_eq!(back.variables, original.variables);
    }

    #[test]
    fn a_globals_file_is_told_apart_and_keeps_disabled_and_secret_values() {
        let text = r#"{
            "id": "g", "name": "My Workspace Globals", "_postman_variable_scope": "globals",
            "values": [
                {"key": "tenant", "value": "acme", "enabled": true},
                {"key": "token", "value": "s3cret", "type": "secret", "enabled": true},
                {"key": "old", "value": 1, "enabled": false},
                {"key": "tenant", "value": "again", "enabled": true}
            ]
        }"#;
        assert!(looks_like_globals(text));
        assert!(!looks_like_globals(FILE));
        let imported = import_globals(text).unwrap();
        let rows: Vec<(&str, &str, bool, VariableKind)> = imported
            .variables
            .iter()
            .map(|v| (v.key.as_str(), v.value.as_str(), v.enabled, v.kind))
            .collect();
        assert_eq!(
            rows,
            [
                ("tenant", "acme", true, VariableKind::Default),
                ("token", "s3cret", true, VariableKind::Secret),
                ("old", "1", false, VariableKind::Default),
            ]
        );
        assert_eq!(imported.warnings, ["1 repeated global variable(s) were left out"]);
    }

    #[test]
    fn a_nameless_file_still_imports() {
        let imported = import(r#"{"values": []}"#).unwrap();
        assert_eq!(imported.environment.name, "Imported environment");
    }

    #[test]
    fn broken_files_say_why() {
        assert!(import(r#"{"name": "x"}"#).unwrap_err().starts_with("Invalid Postman environment"));
    }
}
