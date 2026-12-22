use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::request::HttpMethod;
use super::variable::{Variable, VariableKind};

/// A named set of `{{variable}}` values.
///
/// `variables` holds the enabled values, the only ones that resolve; a
/// variable switched off moves to `disabled` with its value, so every lookup
/// treats it as absent. When a name is in both, the enabled value wins.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppEnvironment {
    pub id: String,
    pub name: String,
    pub variables: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub disabled: HashMap<String, String>,
    /// Names whose values are masked in the UI and left out of shared exports.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub secret: BTreeSet<String>,
    pub is_active: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The hosts this environment's secrets may be sent to, as typed (see
    /// [`is_allowed_host`](crate::leaks::is_allowed_host)). Empty allows any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub allowed_hosts: String,
}

impl AppEnvironment {
    pub fn needs_confirmation_for(&self, method: &HttpMethod) -> bool {
        self.protected && !method.is_read_only()
    }

    /// The stored value of `name`, enabled or not.
    pub fn value_of(&self, name: &str) -> Option<&String> {
        self.variables.get(name).or_else(|| self.disabled.get(name))
    }

    pub fn is_enabled(&self, name: &str) -> bool {
        self.variables.contains_key(name) || !self.disabled.contains_key(name)
    }

    /// Moves `name` between the enabled and the disabled values, keeping its
    /// value.
    pub fn set_enabled(&mut self, name: &str, enabled: bool) {
        let (from, to) = if enabled {
            (&mut self.disabled, &mut self.variables)
        } else {
            (&mut self.variables, &mut self.disabled)
        };
        if let Some(value) = from.remove(name) {
            to.insert(name.to_owned(), value);
        }
    }

    /// Stores `value` under `name`, where the name already lives; a new name
    /// is enabled.
    pub fn put(&mut self, name: &str, value: String) {
        if !self.variables.contains_key(name)
            && let Some(slot) = self.disabled.get_mut(name)
        {
            *slot = value;
            return;
        }
        self.variables.insert(name.to_owned(), value);
    }

    pub fn remove(&mut self, name: &str) {
        self.variables.remove(name);
        self.disabled.remove(name);
        self.secret.remove(name);
    }

    /// Every stored name and value, enabled first when a name is in both.
    pub fn all_values(&self) -> impl Iterator<Item = (&String, &String)> {
        self.variables.iter().chain(
            self.disabled
                .iter()
                .filter(|(k, _)| !self.variables.contains_key(*k)),
        )
    }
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
            ..AppEnvironment::default()
        });
    };
    variables.extend(environment.variables.clone());
    Some(AppEnvironment {
        variables,
        ..environment.clone()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Environment(String),
    Collection,
    Globals,
    Dynamic,
    Undefined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub value: Option<String>,
    pub scope: Scope,
    pub secret: bool,
}

pub fn lookup(
    globals: &[Variable],
    collection_variables: &[Variable],
    environment: Option<&AppEnvironment>,
    name: &str,
) -> Lookup {
    if let Some(environment) = environment
        && let Some(value) = environment.variables.get(name)
    {
        return Lookup {
            value: Some(value.clone()),
            scope: Scope::Environment(environment.name.clone()),
            secret: environment.secret.contains(name),
        };
    }
    let enabled = |rows: &[Variable]| {
        rows.iter()
            .find(|row| row.enabled && row.key.trim() == name)
            .map(|row| {
                (
                    row.effective_value().to_owned(),
                    row.kind == VariableKind::Secret,
                )
            })
    };
    if let Some((value, secret)) = enabled(collection_variables) {
        return Lookup {
            value: Some(value),
            scope: Scope::Collection,
            secret,
        };
    }
    if let Some((value, secret)) = enabled(globals) {
        return Lookup {
            value: Some(value),
            scope: Scope::Globals,
            secret,
        };
    }
    if crate::dynamic::is_dynamic(name) {
        return Lookup {
            value: None,
            scope: Scope::Dynamic,
            secret: false,
        };
    }
    Lookup {
        value: None,
        scope: Scope::Undefined,
        secret: false,
    }
}

pub fn set_current_value(variables: &mut Vec<Variable>, name: &str, value: &str) {
    set_current_value_as(variables, name, value, VariableKind::Default);
}

pub fn set_current_value_as(
    variables: &mut Vec<Variable>,
    name: &str,
    value: &str,
    new_kind: VariableKind,
) {
    match variables.iter_mut().find(|row| row.key.trim() == name) {
        Some(row) => {
            row.current = Some(value.to_owned());
            row.enabled = true;
        }
        None => variables.push(Variable {
            key: name.to_owned(),
            current: Some(value.to_owned()),
            kind: new_kind,
            ..Variable::new_empty()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_protected_environment_asks_before_methods_that_change_data() {
        let open = environment(&[]);
        let protected = AppEnvironment {
            protected: true,
            ..environment(&[])
        };
        let asked: Vec<&str> = HttpMethod::all()
            .iter()
            .filter(|method| protected.needs_confirmation_for(method))
            .map(HttpMethod::as_str)
            .collect();
        assert_eq!(asked, ["POST", "PUT", "PATCH", "DELETE"]);
        assert!(
            !HttpMethod::all()
                .iter()
                .any(|method| open.needs_confirmation_for(method))
        );
    }

    #[test]
    fn lookup_names_the_scope_a_value_comes_from_in_precedence_order() {
        let env = environment(&[("a", "env")]);
        let globals = [
            row("a", "g", true),
            row("b", "g", true),
            row("c", "g", true),
            row("off", "x", false),
        ];
        let collection = [row("b", "col", true)];
        let found = |name| lookup(&globals, &collection, Some(&env), name);
        assert_eq!(
            found("a"),
            Lookup {
                value: Some("env".into()),
                scope: Scope::Environment("env".into()),
                secret: false
            }
        );
        assert_eq!(
            found("b"),
            Lookup {
                value: Some("col".into()),
                scope: Scope::Collection,
                secret: false
            }
        );
        assert_eq!(
            found("c"),
            Lookup {
                value: Some("g".into()),
                scope: Scope::Globals,
                secret: false
            }
        );
        assert_eq!(found("off").scope, Scope::Undefined);
        assert_eq!(found("$guid").scope, Scope::Dynamic);
        assert_eq!(lookup(&globals, &[], None, "b").scope, Scope::Globals);
    }

    #[test]
    fn lookup_reports_a_secret_row_and_a_new_row_takes_the_given_kind() {
        let mut globals = vec![Variable {
            kind: VariableKind::Secret,
            ..row("key", "v", true)
        }];
        assert!(lookup(&globals, &[], None, "key").secret);
        set_current_value_as(&mut globals, "fresh", "1", VariableKind::Secret);
        set_current_value_as(&mut globals, "key", "2", VariableKind::Default);
        assert_eq!(globals[1].kind, VariableKind::Secret);
        assert_eq!(
            globals[0].kind,
            VariableKind::Secret,
            "an existing row keeps its kind"
        );
    }

    #[test]
    fn setting_a_current_value_updates_or_adds_the_row() {
        let mut rows = vec![row("keep", "initial", false)];
        set_current_value(&mut rows, "keep", "mine");
        set_current_value(&mut rows, "fresh", "new");
        assert_eq!(
            (
                rows[0].value.as_str(),
                rows[0].effective_value(),
                rows[0].enabled
            ),
            ("initial", "mine", true)
        );
        assert_eq!(
            (rows[1].key.as_str(), rows[1].effective_value()),
            ("fresh", "new")
        );
    }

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
            ..AppEnvironment::default()
        }
    }

    #[test]
    fn a_disabled_variable_resolves_as_absent_and_keeps_its_value() {
        let mut env = environment(&[("token", "env"), ("base", "b")]);
        env.secret.insert("base".into());
        env.set_enabled("token", false);
        let collection = [row("token", "col", true)];
        assert_eq!(
            lookup(&[], &collection, Some(&env), "token").scope,
            Scope::Collection
        );
        assert_eq!(
            layered(&collection, Some(&env)).unwrap().variables["token"],
            "col"
        );
        assert_eq!(
            lookup(&[], &[], Some(&env), "token").scope,
            Scope::Undefined
        );
        assert!(lookup(&[], &[], Some(&env), "base").secret);
        assert_eq!(env.value_of("token").map(String::as_str), Some("env"));
        assert!(!env.is_enabled("token"));
        env.put("token", "new".into());
        assert!(
            !env.is_enabled("token"),
            "editing a value keeps it switched off"
        );
        env.set_enabled("token", true);
        assert_eq!(env.variables["token"], "new");
        assert!(env.disabled.is_empty());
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
            &[
                row("base", "https://collection.test", true),
                row("only_collection", "2", true),
            ],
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
        let globals = [
            row("a", "global", true),
            row("b", "global", true),
            row("c", "global", true),
            row("off", "x", false),
        ];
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
