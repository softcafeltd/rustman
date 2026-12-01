use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::variable::Variable;

/// A named set of `{{variable}}` values.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEnvironment {
    pub id: String,
    pub name: String,
    pub variables: HashMap<String, String>,
    pub is_active: bool,
}

/// The variables a request resolves against: the enabled collection
/// variables, overridden by the active environment's. When a name repeats, the
/// first enabled row is used, as in an environment. `None` when neither
/// defines anything to look up, so a request with no variables keeps
/// resolving exactly as it always did.
pub fn layered(
    collection_variables: &[Variable],
    environment: Option<&AppEnvironment>,
) -> Option<AppEnvironment> {
    layered_with_globals(&[], collection_variables, environment)
}

/// [`layered`] with the workspace's `globals` under the collection's
/// variables: environment over collection over globals.
pub fn layered_with_globals(
    globals: &[Variable],
    collection_variables: &[Variable],
    environment: Option<&AppEnvironment>,
) -> Option<AppEnvironment> {
    let mut variables: HashMap<String, String> = HashMap::new();
    for row in collection_variables
        .iter()
        .chain(globals)
        .filter(|row| row.enabled && !row.key.trim().is_empty())
    {
        variables
            .entry(row.key.trim().to_owned())
            .or_insert_with(|| row.effective_value().to_owned());
    }
    let Some(environment) = environment else {
        return (!variables.is_empty()).then(|| AppEnvironment {
            id: String::new(),
            name: String::new(),
            variables,
            is_active: false,
        });
    };
    variables.extend(environment.variables.clone());
    Some(AppEnvironment {
        variables,
        ..environment.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, value: &str, enabled: bool) -> Variable {
        Variable {
            id: key.to_owned(),
            key: key.to_owned(),
            value: value.to_owned(),
            enabled,
            ..Variable::new_empty()
        }
    }

    #[test]
    fn a_current_value_is_what_resolves() {
        let mut variable = row("token", "initial", true);
        variable.current = Some("mine".into());
        let layered = layered(&[variable], None).unwrap();
        assert_eq!(layered.variables["token"], "mine");
    }

    fn environment(pairs: &[(&str, &str)]) -> AppEnvironment {
        AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            is_active: true,
        }
    }

    #[test]
    fn nothing_defined_resolves_nothing() {
        assert!(layered(&[], None).is_none());
        assert!(layered(&[row("off", "x", false), row("  ", "y", true)], None).is_none());
    }

    #[test]
    fn collection_variables_resolve_without_an_environment() {
        let layered = layered(&[row("base", "https://a.test", true)], None).unwrap();
        assert_eq!(layered.variables["base"], "https://a.test");
    }

    #[test]
    fn the_environment_wins_over_the_collection() {
        let env = environment(&[("base", "https://env.test"), ("only_env", "1")]);
        let layered = layered(
            &[row("base", "https://collection.test", true), row("only_collection", "2", true)],
            Some(&env),
        )
        .unwrap();
        assert_eq!(layered.variables["base"], "https://env.test");
        assert_eq!(layered.variables["only_env"], "1");
        assert_eq!(layered.variables["only_collection"], "2");
        assert_eq!(layered.id, "env");
    }

    #[test]
    fn globals_sit_under_the_collection_and_the_environment() {
        let env = environment(&[("a", "env")]);
        let globals = [row("a", "global", true), row("b", "global", true), row("c", "global", true), row("off", "x", false)];
        let collection = [row("b", "collection", true)];
        let layered = layered_with_globals(&globals, &collection, Some(&env)).unwrap();
        assert_eq!(layered.variables["a"], "env");
        assert_eq!(layered.variables["b"], "collection");
        assert_eq!(layered.variables["c"], "global");
        assert!(!layered.variables.contains_key("off"));
        let only_globals = layered_with_globals(&globals, &[], None).unwrap();
        assert_eq!(only_globals.variables["a"], "global");
    }

    #[test]
    fn disabled_rows_are_not_used_and_keys_are_trimmed() {
        let layered = layered(&[row("off", "x", false), row(" padded ", "y", true)], None).unwrap();
        assert!(!layered.variables.contains_key("off"));
        assert_eq!(layered.variables["padded"], "y");
    }

    #[test]
    fn the_first_row_of_a_repeated_name_wins() {
        let layered = layered(&[row("a", "first", true), row("a", "second", true)], None).unwrap();
        assert_eq!(layered.variables["a"], "first");
    }

    #[test]
    fn an_environment_alone_comes_back_unchanged() {
        let env = environment(&[("a", "1")]);
        let layered = layered(&[], Some(&env)).unwrap();
        assert_eq!(layered.variables, env.variables);
    }
}
