//! The collections tree flattened into the rows on screen, and a cheap
//! fingerprint of everything those rows are built from.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use rustman_core::flow::Flow;

use crate::app::AppState;
use crate::app::tree::NodeKind;
use crate::domain::collection::SavedRequest;
use crate::domain::group::Group;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    Collection {
        expanded: bool,
        has_spec: bool,
    },
    Folder {
        expanded: bool,
    },
    Request {
        collection_id: String,
        /// The method, or the badge of a protocol without methods.
        method: &'static str,
    },
    Flow,
    /// Stands in for the children of an open collection or folder that has none.
    Empty {
        parent_is_collection: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The node's id; for [`RowKind::Empty`], the open parent's.
    pub id: String,
    pub name: String,
    pub depth: usize,
    pub kind: RowKind,
}

impl Row {
    pub fn node_kind(&self) -> Option<NodeKind> {
        match self.kind {
            RowKind::Collection { .. } => Some(NodeKind::Collection),
            RowKind::Folder { .. } => Some(NodeKind::Group),
            RowKind::Request { .. } => Some(NodeKind::Request),
            RowKind::Flow | RowKind::Empty { .. } => None,
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(
            self.kind,
            RowKind::Collection { expanded: true, .. } | RowKind::Folder { expanded: true }
        )
    }
}

/// Every visible row, top to bottom: each collection, then (when open) its
/// folders, requests and flows in their saved order. While the panel's
/// filter holds text, only the requests whose name or URL contains it and
/// the flows whose name does show, under their collections and folders, all open.
pub fn rows(state: &AppState) -> Vec<Row> {
    let mut index = Index::new(state);
    index.matches = Matches::find(state, &state.sidebar.tree_filter);
    let mut out = Vec::new();
    for collection in &state.collections {
        let expanded = match &index.matches {
            Some(matches) if !matches.collections.contains(collection.id.as_str()) => continue,
            Some(_) => true,
            None => state.sidebar.expanded.contains(&collection.id),
        };
        out.push(Row {
            id: collection.id.clone(),
            name: collection.name.clone(),
            depth: 0,
            kind: RowKind::Collection {
                expanded,
                has_spec: state.spec_of(&collection.id).is_some(),
            },
        });
        if expanded {
            index.push_children(state, &mut out, &collection.id, true, 1);
        }
    }
    out
}

struct Index<'a> {
    folders: HashMap<(&'a str, bool), Vec<&'a Group>>,
    grouped: HashMap<&'a str, Vec<&'a SavedRequest>>,
    matches: Option<Matches<'a>>,
}

/// What a filter keeps: the matching requests and flows and every folder and
/// collection above one.
struct Matches<'a> {
    requests: HashSet<&'a str>,
    flows: HashSet<&'a str>,
    folders: HashSet<&'a str>,
    collections: HashSet<&'a str>,
}

impl<'a> Matches<'a> {
    /// `None` for a blank filter, which keeps everything.
    fn find(state: &'a AppState, filter: &str) -> Option<Self> {
        let needle = filter.trim().to_lowercase();
        if needle.is_empty() {
            return None;
        }
        let groups: HashMap<&str, &Group> =
            state.groups.iter().map(|g| (g.id.as_str(), g)).collect();
        let mut matches = Matches {
            requests: HashSet::new(),
            flows: HashSet::new(),
            folders: HashSet::new(),
            collections: HashSet::new(),
        };
        for request in state.requests.values().flatten() {
            if !(request.name.to_lowercase().contains(&needle)
                || request.url.to_lowercase().contains(&needle))
            {
                continue;
            }
            matches.requests.insert(request.id.as_str());
            matches.collections.insert(request.collection_id.as_str());
            let mut next = request.group_id.as_deref();
            // Bounded: a corrupt parent cycle must not hang the UI thread.
            for _ in 0..=groups.len() {
                let Some(group) = next.and_then(|id| groups.get(id)) else {
                    break;
                };
                if !matches.folders.insert(group.id.as_str()) {
                    break;
                }
                next = (!group.parent_is_collection).then_some(group.parent_id.as_str());
            }
        }
        for flow in &state.flows {
            if flow.name.to_lowercase().contains(&needle) {
                matches.flows.insert(flow.id.as_str());
                matches.collections.insert(flow.collection_id.as_str());
            }
        }
        Some(matches)
    }
}

impl<'a> Index<'a> {
    fn new(state: &'a AppState) -> Self {
        let mut folders: HashMap<(&str, bool), Vec<&Group>> = HashMap::new();
        for group in &state.groups {
            folders
                .entry((group.parent_id.as_str(), group.parent_is_collection))
                .or_default()
                .push(group);
        }
        for siblings in folders.values_mut() {
            siblings.sort_by_key(|g| g.sort_order);
        }
        let mut grouped: HashMap<&str, Vec<&SavedRequest>> = HashMap::new();
        for request in state.requests.values().flatten() {
            if let Some(group_id) = request.group_id.as_deref() {
                grouped.entry(group_id).or_default().push(request);
            }
        }
        for siblings in grouped.values_mut() {
            siblings.sort_by_key(|r| r.sort_order);
        }
        Index {
            folders,
            grouped,
            matches: None,
        }
    }

    fn push_children(
        &self,
        state: &AppState,
        out: &mut Vec<Row>,
        parent: &str,
        parent_is_collection: bool,
        depth: usize,
    ) {
        let mut folders: Vec<&Group> = self
            .folders
            .get(&(parent, parent_is_collection))
            .cloned()
            .unwrap_or_default();
        let mut requests: Vec<&SavedRequest> = if parent_is_collection {
            let mut root: Vec<&SavedRequest> = state
                .requests
                .get(parent)
                .into_iter()
                .flatten()
                .filter(|r| r.group_id.is_none())
                .collect();
            root.sort_by_key(|r| r.sort_order);
            root
        } else {
            self.grouped.get(parent).cloned().unwrap_or_default()
        };
        let mut flows: Vec<&Flow> = state
            .flows
            .iter()
            .filter(|flow| parent_is_collection && flow.collection_id == parent)
            .collect();
        if let Some(matches) = &self.matches {
            flows.retain(|flow| matches.flows.contains(flow.id.as_str()));
            folders.retain(|g| matches.folders.contains(g.id.as_str()));
            requests.retain(|r| matches.requests.contains(r.id.as_str()));
        }
        let is_empty = folders.is_empty() && requests.is_empty() && flows.is_empty();
        if is_empty && self.matches.is_none() {
            out.push(Row {
                id: parent.to_owned(),
                name: String::new(),
                depth,
                kind: RowKind::Empty {
                    parent_is_collection,
                },
            });
            return;
        }
        for folder in folders {
            let expanded = self.matches.is_some() || state.sidebar.expanded.contains(&folder.id);
            out.push(Row {
                id: folder.id.clone(),
                name: folder.name.clone(),
                depth,
                kind: RowKind::Folder { expanded },
            });
            if expanded {
                self.push_children(state, out, &folder.id, false, depth + 1);
            }
        }
        out.extend(requests.into_iter().map(|request| Row {
            id: request.id.clone(),
            name: request.name.clone(),
            depth,
            kind: RowKind::Request {
                collection_id: request.collection_id.clone(),
                method: request.method_label(),
            },
        }));
        out.extend(flows.into_iter().map(|flow| Row {
            id: flow.id.clone(),
            name: flow.name.clone(),
            depth,
            kind: RowKind::Flow,
        }));
    }
}

/// A hash of every input to [`rows`]. Comparing it is how the view knows
/// the tree is unchanged, whichever code path mutated the workspace.
pub fn fingerprint(state: &AppState) -> u64 {
    let mut h = FxHasher::default();
    for c in &state.collections {
        (&c.id, &c.name).hash(&mut h);
    }
    for g in &state.groups {
        (
            &g.id,
            &g.parent_id,
            g.parent_is_collection,
            g.sort_order,
            &g.name,
        )
            .hash(&mut h);
    }
    for (collection_id, requests) in &state.requests {
        collection_id.hash(&mut h);
        for r in requests {
            (&r.id, &r.group_id, r.sort_order, &r.name, r.method_label()).hash(&mut h);
        }
    }
    for flow in &state.flows {
        (&flow.id, &flow.collection_id, &flow.name).hash(&mut h);
    }
    let expanded = state
        .sidebar
        .expanded
        .iter()
        .map(|id| {
            let mut one = FxHasher::default();
            id.hash(&mut one);
            one.finish()
        })
        .fold(0, u64::wrapping_add);
    expanded.hash(&mut h);
    let filter = state.sidebar.tree_filter.trim();
    filter.hash(&mut h);
    if !filter.is_empty() {
        for request in state.requests.values().flatten() {
            request.url.hash(&mut h);
        }
    }
    h.finish()
}

/// The multiply-rotate hash rustc uses internally: much faster than SipHash
/// on the short strings hashed here, and collision resistance against
/// adversarial input is irrelevant for a cache key.
#[derive(Default)]
struct FxHasher(u64);

impl FxHasher {
    const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::SEED);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.add(u64::from_le_bytes(chunk.try_into().expect("8-byte chunk")));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}
