use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// What a collection file held that Rustman has no field for, kept so the
/// collection can be exported again without losing it. Entries for
/// requests and folders are keyed by their ids and written back only while
/// that request or folder still exists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Passthrough {
    /// Unknown fields of the collection's `info` block.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub info: Map<String, Value>,
    /// Unknown top-level fields of the collection.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub root: Map<String, Value>,
    /// Unknown fields of folders and requests, by id. A request's unknown
    /// `request` fields sit under the key `request`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, Map<String, Value>>,
}

impl Passthrough {
    pub fn is_empty(&self) -> bool {
        self.info.is_empty() && self.root.is_empty() && self.items.is_empty()
    }

    /// The entry kept for the request or folder `id`.
    pub fn item(&self, id: &str) -> Option<&Map<String, Value>> {
        self.items.get(id)
    }

    /// Gives each copy in `renames` (original id to copy id) its own entry,
    /// leaving the originals'. For a copy that stays beside its original.
    pub fn copy_entries(&mut self, renames: &HashMap<String, String>) {
        for (old, new) in renames {
            if let Some(entry) = self.items.get(old).cloned() {
                self.items.insert(new.clone(), entry);
            }
        }
    }

    /// Moves entries to new ids after a copy gave its requests and folders
    /// fresh ones. Entries for ids not in `renames` stay as they are.
    pub fn rekey(&mut self, renames: &HashMap<String, String>) {
        for (old, new) in renames {
            if let Some(entry) = self.items.remove(old) {
                self.items.insert(new.clone(), entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn entry(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    #[test]
    fn an_empty_passthrough_writes_nothing() {
        assert!(Passthrough::default().is_empty());
        assert_eq!(
            serde_json::to_string(&Passthrough::default()).unwrap(),
            "{}"
        );
    }

    #[test]
    fn entries_follow_their_ids_to_new_ones() {
        let mut passthrough = Passthrough::default();
        passthrough
            .items
            .insert("old".into(), entry(json!({"event": []})));
        passthrough
            .items
            .insert("kept".into(), entry(json!({"description": "d"})));
        passthrough.rekey(&HashMap::from([("old".to_owned(), "new".to_owned())]));
        assert!(passthrough.item("old").is_none());
        assert!(passthrough.item("new").is_some());
        assert!(passthrough.item("kept").is_some());
    }

    #[test]
    fn copied_entries_leave_the_originals_in_place() {
        let mut passthrough = Passthrough::default();
        passthrough
            .items
            .insert("old".into(), entry(json!({"event": []})));
        passthrough.copy_entries(&HashMap::from([
            ("old".to_owned(), "new".to_owned()),
            ("gone".to_owned(), "x".to_owned()),
        ]));
        assert_eq!(passthrough.item("old"), passthrough.item("new"));
        assert!(passthrough.item("old").is_some() && passthrough.item("x").is_none());
    }

    #[test]
    fn it_round_trips_through_json() {
        let mut passthrough = Passthrough::default();
        passthrough
            .root
            .insert("event".into(), json!([{"listen": "test"}]));
        passthrough
            .items
            .insert("r".into(), entry(json!({"request": {"description": "x"}})));
        let back: Passthrough =
            serde_json::from_str(&serde_json::to_string(&passthrough).unwrap()).unwrap();
        assert_eq!(back, passthrough);
    }
}
