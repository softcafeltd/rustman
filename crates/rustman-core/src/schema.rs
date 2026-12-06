use jsonschema::Validator;
use serde_json::Value;

const MAX_ERRORS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    pub path: String,
    pub message: String,
}

impl SchemaError {
    fn at_root(message: String) -> Self {
        Self {
            path: String::new(),
            message,
        }
    }
}

pub fn compile(schema: &Value) -> Result<Validator, SchemaError> {
    jsonschema::validator_for(schema)
        .map_err(|e| SchemaError::at_root(format!("the schema is not usable: {e}")))
}

pub fn validate(schema: &Value, instance: &Value) -> Vec<SchemaError> {
    match compile(schema) {
        Ok(validator) => validate_with(&validator, instance),
        Err(error) => vec![error],
    }
}

pub fn validate_with(validator: &Validator, instance: &Value) -> Vec<SchemaError> {
    validator
        .iter_errors(instance)
        .take(MAX_ERRORS)
        .map(|error| SchemaError {
            path: error.instance_path().to_string(),
            message: error.to_string(),
        })
        .collect()
}

pub fn parse_and_validate(schema_text: &str, body: &str) -> Vec<SchemaError> {
    let schema = match serde_json::from_str::<Value>(schema_text) {
        Ok(schema) => schema,
        Err(e) => return vec![SchemaError::at_root(format!("the schema is not JSON: {e}"))],
    };
    match serde_json::from_str::<Value>(body) {
        Ok(instance) => validate(&schema, &instance),
        Err(_) => vec![SchemaError::at_root(
            "the response body is not JSON".to_owned(),
        )],
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_valid_instance_has_no_errors() {
        let schema = json!({"type": "object", "required": ["id"], "properties": {"id": {"type": "integer"}}});
        assert!(validate(&schema, &json!({"id": 7})).is_empty());
    }

    #[test]
    fn errors_carry_the_json_pointer_of_the_failing_value() {
        let schema = json!({"type": "object", "required": ["id"], "properties": {"tags": {"type": "array", "items": {"type": "string"}}}});
        let errors = validate(&schema, &json!({"tags": ["a", 2]}));
        let paths: Vec<&str> = errors.iter().map(|e| e.path.as_str()).collect();
        assert!(paths.contains(&"/tags/1"), "{errors:?}");
        assert!(
            paths.contains(&""),
            "required is reported at the root: {errors:?}"
        );
    }

    #[test]
    fn local_refs_and_defs_resolve() {
        let schema = json!({
            "$defs": {"id": {"type": "integer", "minimum": 1}},
            "properties": {"id": {"$ref": "#/$defs/id"}}
        });
        assert!(validate(&schema, &json!({"id": 3})).is_empty());
        assert_eq!(validate(&schema, &json!({"id": 0}))[0].path, "/id");
    }

    #[test]
    fn a_remote_ref_is_one_error_and_never_fetched() {
        let schema = json!({"$ref": "http://127.0.0.1:1/schema.json"});
        let errors = validate(&schema, &json!({}));
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].message.contains("not usable"), "{errors:?}");
    }

    #[test]
    fn a_file_ref_is_an_error_too() {
        let errors = validate(&json!({"$ref": "file:///etc/passwd"}), &json!(1));
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn a_broken_schema_is_an_error_not_a_panic() {
        let errors = validate(&json!({"type": 5}), &json!(1));
        assert_eq!(errors.len(), 1);
        assert!(validate(&json!(true), &json!(1)).is_empty());
        assert!(!validate(&json!(false), &json!(1)).is_empty());
    }

    #[test]
    fn errors_are_capped() {
        let schema = json!({"items": {"type": "string"}});
        let instance = Value::Array((0..500).map(|i| json!(i)).collect());
        assert_eq!(validate(&schema, &instance).len(), MAX_ERRORS);
    }

    #[test]
    fn text_forms_report_bad_json_on_either_side() {
        assert!(
            parse_and_validate("{", "{}")[0]
                .message
                .contains("schema is not JSON")
        );
        assert!(
            parse_and_validate("{}", "nope")[0]
                .message
                .contains("body is not JSON")
        );
        assert!(parse_and_validate(r#"{"type":"object"}"#, "{}").is_empty());
    }
}
