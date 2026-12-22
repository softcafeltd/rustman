use crate::flow::Flow;
use serde::{Deserialize, Serialize};

use super::collection::{Collection, SavedRequest};
use super::model::{AuthKind, AuthSettings};

/// A folder inside a collection. Groups nest to any depth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    /// The enclosing collection's id, or the parent group's id when nested.
    pub parent_id: String,
    /// Which kind of id `parent_id` is: both are UUIDs, so it can't be told
    /// from the id alone.
    pub parent_is_collection: bool,
    pub name: String,
    /// Manual order among siblings; lower sorts first.
    pub sort_order: i64,
    /// The auth requests and folders inside that inherit it send. A new
    /// folder inherits from what encloses it.
    #[serde(
        default = "AuthSettings::inheriting",
        skip_serializing_if = "AuthSettings::is_inheriting"
    )]
    pub auth: AuthSettings,
}

impl Group {
    /// A new group under `parent_id` with a fresh id.
    pub fn new(
        parent_id: String,
        parent_is_collection: bool,
        name: String,
        sort_order: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            parent_id,
            parent_is_collection,
            name,
            sort_order,
            auth: AuthSettings::inheriting(),
        }
    }
}

/// A group together with everything nested inside it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedGroup {
    pub id: String,
    pub parent_id: String,
    pub parent_is_collection: bool,
    pub name: String,
    pub sort_order: i64,
    #[serde(
        default = "AuthSettings::inheriting",
        skip_serializing_if = "AuthSettings::is_inheriting"
    )]
    pub auth: AuthSettings,
    pub requests: Vec<SavedRequest>,
    pub groups: Vec<ImportedGroup>,
}

impl From<&ImportedGroup> for Group {
    /// The group alone, without its contents.
    fn from(g: &ImportedGroup) -> Self {
        Self {
            id: g.id.clone(),
            parent_id: g.parent_id.clone(),
            parent_is_collection: g.parent_is_collection,
            name: g.name.clone(),
            sort_order: g.sort_order,
            auth: g.auth.clone(),
        }
    }
}

/// The auth a request directly under `group_id` (or under the collection
/// itself when `None`) inherits: the nearest enclosing folder's that doesn't
/// inherit in turn, else the collection's. A collection can't inherit, so its
/// own `Inherit` sends nothing.
pub fn inherited_auth(
    collection: &Collection,
    groups: &[Group],
    group_id: Option<&str>,
) -> AuthSettings {
    let mut next = group_id;
    for _ in 0..=groups.len() {
        let Some(group) = next.and_then(|id| groups.iter().find(|g| g.id == id)) else {
            break;
        };
        if group.auth.active != AuthKind::Inherit {
            return group.auth.clone();
        }
        next = (!group.parent_is_collection).then_some(group.parent_id.as_str());
    }
    match collection.auth.active {
        AuthKind::Inherit => AuthSettings::default(),
        _ => collection.auth.clone(),
    }
}

/// A collection together with its whole tree, as imported, exported or
/// synced through git.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedCollection {
    pub collection: Collection,
    pub requests: Vec<SavedRequest>,
    pub groups: Vec<ImportedGroup>,
    pub flows: Vec<Flow>,
}

impl ImportedCollection {
    /// `collection` as a tree, from flat `groups` (of any collection) and the
    /// collection's own `requests`, each level in manual order.
    pub fn from_parts(collection: Collection, groups: &[Group], requests: &[SavedRequest]) -> Self {
        Self {
            requests: direct_requests(requests, &collection.id, true),
            groups: subtree(groups, requests, &collection.id, true),
            flows: Vec::new(),
            collection,
        }
    }

    /// Every group in this collection, depth-first (parents before children).
    pub fn all_groups(&self) -> Vec<&ImportedGroup> {
        fn walk<'a>(g: &'a ImportedGroup, out: &mut Vec<&'a ImportedGroup>) {
            out.push(g);
            for child in &g.groups {
                walk(child, out);
            }
        }
        let mut out = Vec::new();
        for g in &self.groups {
            walk(g, &mut out);
        }
        out
    }

    /// Every request in this collection, depth-first.
    pub fn all_requests(&self) -> Vec<&SavedRequest> {
        fn walk<'a>(g: &'a ImportedGroup, out: &mut Vec<&'a SavedRequest>) {
            out.extend(&g.requests);
            for child in &g.groups {
                walk(child, out);
            }
        }
        let mut out: Vec<&SavedRequest> = self.requests.iter().collect();
        for g in &self.groups {
            walk(g, &mut out);
        }
        out
    }
}

/// The groups directly under a parent, each with its own subtree.
fn subtree(
    groups: &[Group],
    requests: &[SavedRequest],
    parent_id: &str,
    parent_is_collection: bool,
) -> Vec<ImportedGroup> {
    let mut children: Vec<&Group> = groups
        .iter()
        .filter(|g| g.parent_id == parent_id && g.parent_is_collection == parent_is_collection)
        .collect();
    children.sort_by_key(|g| g.sort_order);
    children
        .into_iter()
        .map(|g| ImportedGroup {
            id: g.id.clone(),
            parent_id: g.parent_id.clone(),
            parent_is_collection: g.parent_is_collection,
            name: g.name.clone(),
            sort_order: g.sort_order,
            auth: g.auth.clone(),
            requests: direct_requests(requests, &g.id, false),
            groups: subtree(groups, requests, &g.id, false),
        })
        .collect()
}

fn direct_requests(
    requests: &[SavedRequest],
    parent_id: &str,
    parent_is_collection: bool,
) -> Vec<SavedRequest> {
    let mut out: Vec<&SavedRequest> = requests
        .iter()
        .filter(|r| match &r.group_id {
            None => parent_is_collection,
            Some(group) => !parent_is_collection && group == parent_id,
        })
        .collect();
    out.sort_by_key(|r| r.sort_order);
    out.into_iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, parent: &str, parent_is_collection: bool, order: i64) -> Group {
        Group {
            id: id.into(),
            parent_id: parent.into(),
            parent_is_collection,
            name: id.into(),
            sort_order: order,
            auth: AuthSettings::inheriting(),
        }
    }

    fn bearer(token: &str) -> AuthSettings {
        let mut auth = AuthSettings {
            active: AuthKind::Bearer,
            ..AuthSettings::default()
        };
        auth.bearer.token = token.into();
        auth
    }

    #[test]
    fn a_request_inherits_the_nearest_folder_that_sets_auth() {
        let mut collection = Collection::new("c".into());
        collection.id = "c".into();
        collection.auth = bearer("collection");
        let mut outer = group("outer", "c", true, 0);
        let mut inner = group("inner", "outer", false, 0);
        let deepest = group("deepest", "inner", false, 0);

        let groups = [outer.clone(), inner.clone(), deepest.clone()];
        assert_eq!(
            inherited_auth(&collection, &groups, Some("deepest")),
            bearer("collection")
        );
        assert_eq!(
            inherited_auth(&collection, &groups, None),
            bearer("collection")
        );

        inner.auth = bearer("inner");
        let groups = [outer.clone(), inner.clone(), deepest.clone()];
        assert_eq!(
            inherited_auth(&collection, &groups, Some("deepest")),
            bearer("inner")
        );
        assert_eq!(
            inherited_auth(&collection, &groups, Some("outer")),
            bearer("collection")
        );

        outer.auth = AuthSettings::default();
        let groups = [outer, inner, deepest];
        assert_eq!(
            inherited_auth(&collection, &groups, Some("outer")),
            AuthSettings::default()
        );
    }

    #[test]
    fn inheriting_ends_at_the_collection_and_survives_a_cycle() {
        let mut collection = Collection::new("c".into());
        collection.auth = AuthSettings::inheriting();
        let groups = [group("a", "b", false, 0), group("b", "a", false, 0)];
        assert_eq!(
            inherited_auth(&collection, &groups, Some("a")),
            AuthSettings::default()
        );
        assert_eq!(
            inherited_auth(&collection, &groups, Some("gone")),
            AuthSettings::default()
        );
    }

    #[test]
    fn a_folder_that_inherits_is_not_written_and_reads_back_as_inheriting() {
        let inheriting = group("a", "c", true, 0);
        let json = serde_json::to_string(&inheriting).unwrap();
        assert!(!json.contains("auth"), "{json}");
        let back: Group = serde_json::from_str(&json).unwrap();
        assert!(back.auth.is_inheriting());

        let mut set = group("b", "c", true, 0);
        set.auth = bearer("t");
        let back: Group = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(back.auth, bearer("t"));
    }

    fn request(id: &str, group: Option<&str>, order: i64) -> SavedRequest {
        let mut request = SavedRequest::new_in("c".into(), id.into());
        request.id = id.into();
        request.group_id = group.map(Into::into);
        request.sort_order = order;
        request
    }

    #[test]
    fn a_tree_is_built_from_flat_parts_in_manual_order() {
        let groups = [
            group("b", "c", true, 2),
            group("a", "c", true, 1),
            group("a1", "a", false, 0),
            group("elsewhere", "other", true, 0),
        ];
        let requests = [
            request("r2", None, 2),
            request("r1", None, 1),
            request("in-a1", Some("a1"), 0),
            request("in-b", Some("b"), 0),
        ];

        let collection = Collection {
            baseline_rules: Default::default(),
            id: "c".into(),
            name: "c".into(),
            created_at: 0,
            variables: Vec::new(),
            auth: AuthSettings::default(),
            passthrough: Default::default(),
        };
        let tree = ImportedCollection::from_parts(collection, &groups, &requests);

        let top: Vec<_> = tree.groups.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(top, ["a", "b"]);
        assert_eq!(tree.groups[0].groups[0].requests[0].id, "in-a1");
        let order: Vec<_> = tree.all_requests().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(order, ["r1", "r2", "in-a1", "in-b"]);
    }
}
