use serde_json::Value;

use crate::domain::collection::Collection;
use crate::domain::group::Group;
use crate::domain::variable::Variable;
use crate::script::{ChainScript, ScriptChain};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    PreRequest,
    Test,
}

impl Listen {
    pub fn event_name(self) -> &'static str {
        match self {
            Self::PreRequest => "prerequest",
            Self::Test => "test",
        }
    }

    fn phrase(self) -> &'static str {
        match self {
            Self::PreRequest => "pre-request",
            Self::Test => "test",
        }
    }
}

pub fn event_script(events: &Value, listen: Listen) -> Option<String> {
    let text = events
        .as_array()?
        .iter()
        .filter(|event| event.get("listen").and_then(Value::as_str) == Some(listen.event_name()))
        .filter(|event| event.get("disabled").and_then(Value::as_bool) != Some(true))
        .filter_map(|event| script_source(event.get("script")?))
        .collect::<Vec<_>>()
        .join("\n");
    (!text.trim().is_empty()).then_some(text)
}

fn script_source(script: &Value) -> Option<String> {
    match script.get("exec")? {
        Value::String(text) => Some(text.clone()),
        Value::Array(lines) => Some(
            lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

pub fn events_json(pre_request: &str, test: &str) -> Vec<Value> {
    [(Listen::PreRequest, pre_request), (Listen::Test, test)]
        .into_iter()
        .filter(|(_, source)| !source.trim().is_empty())
        .map(|(listen, source)| {
            serde_json::json!({
                "listen": listen.event_name(),
                "script": {
                    "type": "text/javascript",
                    "exec": source.split('\n').collect::<Vec<_>>(),
                },
            })
        })
        .collect()
}

fn events_of<'a>(collection: &'a Collection, group_id: Option<&str>) -> Option<&'a Value> {
    match group_id {
        None => collection.passthrough.root.get("event"),
        Some(id) => collection.passthrough.item(id)?.get("event"),
    }
}

pub fn read_scripts(collection: &Collection, group_id: Option<&str>) -> (String, String) {
    let events = events_of(collection, group_id);
    let read = |listen| {
        events
            .and_then(|events| event_script(events, listen))
            .unwrap_or_default()
    };
    (read(Listen::PreRequest), read(Listen::Test))
}

pub fn write_scripts(
    collection: &mut Collection,
    group_id: Option<&str>,
    pre_request: &str,
    test: &str,
) {
    let mut events: Vec<Value> = events_of(collection, group_id)
        .and_then(Value::as_array)
        .map(|existing| {
            existing
                .iter()
                .filter(|event| {
                    let listen = event.get("listen").and_then(Value::as_str);
                    let disabled = event.get("disabled").and_then(Value::as_bool) == Some(true);
                    disabled || !matches!(listen, Some("prerequest" | "test"))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    events.extend(events_json(pre_request, test));
    let entry = match group_id {
        None => &mut collection.passthrough.root,
        Some(id) => collection
            .passthrough
            .items
            .entry(id.to_owned())
            .or_default(),
    };
    if events.is_empty() {
        entry.remove("event");
    } else {
        entry.insert("event".to_owned(), Value::Array(events));
    }
    if let Some(id) = group_id
        && collection
            .passthrough
            .items
            .get(id)
            .is_some_and(serde_json::Map::is_empty)
    {
        collection.passthrough.items.remove(id);
    }
}

pub fn build_chain(
    global: &str,
    collection: &Collection,
    groups: &[Group],
    group_id: Option<&str>,
    listen: Listen,
) -> ScriptChain {
    let phrase = listen.phrase();
    let mut scripts = vec![ChainScript {
        label: format!("Global {phrase} script"),
        source: global.to_owned(),
    }];
    if let Some(source) = collection
        .passthrough
        .root
        .get("event")
        .and_then(|events| event_script(events, listen))
    {
        scripts.push(ChainScript {
            label: format!("Collection {phrase} script"),
            source,
        });
    }
    let mut folders = Vec::new();
    let mut next = group_id;
    for _ in 0..=groups.len() {
        let Some(group) = next.and_then(|id| groups.iter().find(|g| g.id == id)) else {
            break;
        };
        folders.push(group);
        next = (!group.parent_is_collection).then_some(group.parent_id.as_str());
    }
    for group in folders.into_iter().rev() {
        if let Some(source) = collection
            .passthrough
            .item(&group.id)
            .and_then(|entry| entry.get("event"))
            .and_then(|events| event_script(events, listen))
        {
            scripts.push(ChainScript {
                label: format!("Folder \"{}\" {phrase} script", group.name),
                source,
            });
        }
    }
    let mut secrets = crate::leaks::KnownSecrets::default();
    secrets.add_variables(&collection.variables);
    ScriptChain {
        secrets,
        scripts,
        collection_vars: variable_pairs(&collection.variables),
        globals: Vec::new(),
        iteration: None,
        fetch: crate::script::FetchHandle::default(),
        contract: crate::contract::ContractHandle::default(),
    }
}

/// The enabled, named `variables` as the scripts see them: each with its
/// current value when set, else its initial one.
pub fn variable_pairs(variables: &[Variable]) -> Vec<(String, String)> {
    variables
        .iter()
        .filter(|v| v.enabled && !v.key.is_empty())
        .map(|v| (v.key.clone(), v.effective_value().to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::domain::variable::Variable;

    fn events(listen: &str, lines: &[&str]) -> Value {
        json!([{ "listen": listen, "script": { "type": "text/javascript", "exec": lines } }])
    }

    #[test]
    fn a_scripts_lines_join_and_other_listeners_and_disabled_events_are_skipped() {
        let value = json!([
            { "listen": "test", "script": { "exec": ["a();", "b();"] } },
            { "listen": "test", "disabled": true, "script": { "exec": ["off();"] } },
            { "listen": "prerequest", "script": { "exec": "single();" } },
            { "listen": "test", "script": { "exec": ["c();"] } },
        ]);
        assert_eq!(
            event_script(&value, Listen::Test).as_deref(),
            Some("a();\nb();\nc();")
        );
        assert_eq!(
            event_script(&value, Listen::PreRequest).as_deref(),
            Some("single();")
        );
        assert_eq!(
            event_script(
                &json!([{ "listen": "test", "script": { "exec": ["  "] } }]),
                Listen::Test
            ),
            None
        );
        assert_eq!(event_script(&json!("nope"), Listen::Test), None);
    }

    #[test]
    fn events_round_trip_through_lines() {
        let built = Value::Array(events_json("pm.a();\npm.b();", ""));
        assert_eq!(built.as_array().unwrap().len(), 1);
        assert_eq!(
            event_script(&built, Listen::PreRequest).as_deref(),
            Some("pm.a();\npm.b();")
        );
    }

    #[test]
    fn the_chain_runs_global_then_collection_then_folders_outermost_first() {
        let mut collection = Collection::new("c".into());
        collection.id = "c".into();
        collection
            .passthrough
            .root
            .insert("event".into(), events("prerequest", &["root();"]));
        let outer = Group::new("c".into(), true, "Outer".into(), 0);
        let inner = Group::new(outer.id.clone(), false, "Inner".into(), 0);
        let quiet = Group::new(outer.id.clone(), false, "Quiet".into(), 1);
        for (group, line) in [(&outer, "outer();"), (&inner, "inner();")] {
            collection.passthrough.items.insert(
                group.id.clone(),
                [("event".to_owned(), events("prerequest", &[line]))]
                    .into_iter()
                    .collect(),
            );
        }
        collection.variables = vec![
            Variable {
                key: "a".into(),
                value: "initial".into(),
                current: Some("mine".into()),
                ..Variable::new_empty()
            },
            Variable {
                key: "off".into(),
                enabled: false,
                ..Variable::new_empty()
            },
        ];
        let groups = [outer.clone(), inner.clone(), quiet.clone()];

        let chain = build_chain(
            "global();",
            &collection,
            &groups,
            Some(&inner.id),
            Listen::PreRequest,
        );
        let labels: Vec<&str> = chain.scripts.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Global pre-request script",
                "Collection pre-request script",
                "Folder \"Outer\" pre-request script",
                "Folder \"Inner\" pre-request script",
            ]
        );
        assert_eq!(chain.collection_vars, [("a".to_owned(), "mine".to_owned())]);

        let in_quiet = build_chain(
            "",
            &collection,
            &groups,
            Some(&quiet.id),
            Listen::PreRequest,
        );
        assert_eq!(
            in_quiet.scripts.len(),
            3,
            "the sibling folder's script is not in the chain"
        );
        let tests = build_chain("", &collection, &groups, Some(&inner.id), Listen::Test);
        assert_eq!(
            tests.scripts.len(),
            1,
            "no test events: only the global slot"
        );
    }

    #[test]
    fn written_scripts_read_back_and_keep_other_events() {
        let mut collection = Collection::new("c".into());
        collection.passthrough.root.insert(
            "event".into(),
            json!([
                { "listen": "test", "script": { "exec": ["old();"] } },
                { "listen": "test", "disabled": true, "script": { "exec": ["off();"] } },
                { "listen": "other", "script": { "exec": ["x();"] } },
            ]),
        );
        write_scripts(
            &mut collection,
            None,
            "pre();",
            "next();
more();",
        );
        assert_eq!(
            read_scripts(&collection, None),
            (
                "pre();".to_owned(),
                "next();
more();"
                    .to_owned()
            )
        );
        let events = collection.passthrough.root["event"].as_array().unwrap();
        assert_eq!(events.len(), 4, "disabled and unknown events stay");

        write_scripts(&mut collection, None, "", "");
        assert_eq!(
            read_scripts(&collection, None),
            (String::new(), String::new())
        );
        assert_eq!(
            collection.passthrough.root["event"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn a_folder_with_no_scripts_leaves_no_entry() {
        let mut collection = Collection::new("c".into());
        write_scripts(&mut collection, Some("f"), "a();", "");
        assert_eq!(read_scripts(&collection, Some("f")).0, "a();");
        write_scripts(&mut collection, Some("f"), "", "");
        assert!(collection.passthrough.item("f").is_none());
    }
}
