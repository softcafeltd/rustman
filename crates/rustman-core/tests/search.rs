use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::group::Group;
use rustman_core::domain::request::KeyValue;
use rustman_core::search::{
    Field, Haystack, Part, Query, SearchError, Slot, Target, find as find_in, replace as replace_in,
};
use rustman_core::store::{Change, Workspace};

fn row(key: &str, value: &str) -> KeyValue {
    KeyValue {
        id: key.to_owned(),
        key: key.to_owned(),
        value: value.to_owned(),
        enabled: true,
        description: String::new(),
    }
}

fn workspace() -> Workspace {
    let first = Collection::new("Shop".into());
    let second = Collection::new("Billing".into());
    let folder = Group::new(first.id.clone(), true, "Staging checkout".into(), 0);
    let mut a = SavedRequest::new_in(first.id.clone(), "List orders".into());
    a.url = "https://staging.example.com/orders".into();
    a.headers = vec![
        row("Authorization", "Bearer staging-secret"),
        row("X-Env", "staging"),
    ];
    a.bearer_token = "staging-token".into();
    a.test_script = "pm.test('x', () => {});\nconsole.log('staging');".into();
    let mut b = SavedRequest::new_in_group(second.id.clone(), None, "Invoice".into(), 0);
    b.url = "https://staging.example.com/invoices".into();
    Workspace {
        collections: vec![first, second],
        groups: vec![folder],
        requests: vec![a, b],
        ..Workspace::default()
    }
}

fn find(ws: &Workspace, query: &Query) -> Result<Vec<rustman_core::search::Hit>, SearchError> {
    let requests: Vec<&SavedRequest> = ws.requests.iter().collect();
    find_in(
        &Haystack::new(&ws.collections, &ws.groups, &requests),
        query,
    )
}

fn replace(
    ws: &Workspace,
    query: &Query,
    replacement: &str,
    selected: &[Slot],
) -> Result<Vec<Change>, SearchError> {
    let requests: Vec<&SavedRequest> = ws.requests.iter().collect();
    replace_in(
        &Haystack::new(&ws.collections, &ws.groups, &requests),
        query,
        replacement,
        selected,
    )
}

fn literal(pattern: &str) -> Query {
    Query {
        pattern: pattern.into(),
        ..Query::default()
    }
}

#[test]
fn finds_in_urls_scripts_names_and_rows_across_collections() {
    let hits = find(&workspace(), &literal("staging")).unwrap();
    let fields: Vec<_> = hits.iter().map(|hit| hit.slot.field).collect();
    assert!(fields.contains(&Field::Url));
    assert!(fields.contains(&Field::TestScript));
    assert!(fields.contains(&Field::Header(1, Part::Value)));
    assert!(
        hits.iter()
            .any(|hit| matches!(hit.slot.target, Target::Group(_)))
    );
    let script = hits
        .iter()
        .find(|hit| hit.slot.field == Field::TestScript)
        .unwrap();
    assert_eq!(script.line, 2);
    assert_eq!(&script.snippet[script.range.clone()], "staging");
}

#[test]
fn secrets_are_never_matched() {
    let hits = find(&workspace(), &literal("secret")).unwrap();
    assert!(hits.is_empty());
    let hits = find(&workspace(), &literal("staging-token")).unwrap();
    assert!(hits.is_empty());
}

#[test]
fn scope_limits_to_one_collection() {
    let ws = workspace();
    let query = Query {
        collection_id: Some(ws.collections[1].id.clone()),
        ..literal("staging")
    };
    let hits = find(&ws, &query).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].slot.field, Field::Url);
}

#[test]
fn case_and_whole_word_options_apply() {
    let ws = workspace();
    let sensitive = Query {
        case_sensitive: true,
        ..literal("Staging")
    };
    let hits = find(&ws, &sensitive).unwrap();
    assert_eq!(hits.len(), 1);
    let whole = Query {
        whole_word: true,
        ..literal("order")
    };
    assert!(find(&ws, &whole).unwrap().is_empty());
}

#[test]
fn bad_patterns_are_errors_not_panics() {
    let ws = workspace();
    assert_eq!(find(&ws, &literal("")), Err(SearchError::EmptyPattern));
    let regex = |pattern: &str| Query {
        pattern: pattern.into(),
        regex: true,
        ..Query::default()
    };
    assert!(matches!(
        find(&ws, &regex("(")),
        Err(SearchError::Pattern(_))
    ));
    assert_eq!(find(&ws, &regex("a*")), Err(SearchError::MatchesEmpty));
    assert!(matches!(
        find(&ws, &regex("(a{1000}){1000}")),
        Err(SearchError::Pattern(_))
    ));
}

#[test]
fn replace_rewrites_only_the_selected_slots() {
    let ws = workspace();
    let hits = find(&ws, &literal("staging.example.com")).unwrap();
    let selected: Vec<Slot> = hits.into_iter().map(|hit| hit.slot).collect();
    let changes = replace(
        &ws,
        &literal("staging.example.com"),
        "api.example.com",
        &selected,
    )
    .unwrap();
    assert_eq!(changes.len(), 2);
    let urls: Vec<&str> = changes
        .iter()
        .map(|change| match change {
            Change::PutRequest(request) => request.url.as_str(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        urls,
        [
            "https://api.example.com/orders",
            "https://api.example.com/invoices"
        ]
    );
    let Change::PutRequest(first) = &changes[0] else {
        unreachable!()
    };
    assert_eq!(first.test_script, ws.requests[0].test_script);
    assert_eq!(first.headers[0].value, "Bearer staging-secret");
}

#[test]
fn regex_replacement_expands_groups_and_literal_does_not() {
    let ws = workspace();
    let slot = Slot {
        target: Target::Request(ws.requests[1].id.clone()),
        field: Field::Url,
    };
    let regex = Query {
        pattern: r"/(\w+)$".into(),
        regex: true,
        ..Query::default()
    };
    let changes = replace(&ws, &regex, "/v2/$1", std::slice::from_ref(&slot)).unwrap();
    let Change::PutRequest(edited) = &changes[0] else {
        unreachable!()
    };
    assert_eq!(edited.url, "https://staging.example.com/v2/invoices");
    let changes = replace(&ws, &literal("invoices"), "$1", &[slot]).unwrap();
    let Change::PutRequest(edited) = &changes[0] else {
        unreachable!()
    };
    assert_eq!(edited.url, "https://staging.example.com/$1");
}

#[test]
fn renames_collections_and_folders_and_refuses_empty_names() {
    let ws = workspace();
    let group_slot = Slot {
        target: Target::Group(ws.groups[0].id.clone()),
        field: Field::Name,
    };
    let changes = replace(
        &ws,
        &literal("Staging"),
        "Live",
        std::slice::from_ref(&group_slot),
    )
    .unwrap();
    assert!(matches!(
        &changes[0],
        Change::RenameGroup { name, .. } if name == "Live checkout"
    ));
    let whole = Query {
        pattern: "Staging checkout".into(),
        ..Query::default()
    };
    assert!(matches!(
        replace(&ws, &whole, " ", &[group_slot]),
        Err(SearchError::EmptyName(_))
    ));
}

#[test]
fn a_credential_header_value_cannot_be_replaced_even_when_selected() {
    let ws = workspace();
    let slot = Slot {
        target: Target::Request(ws.requests[0].id.clone()),
        field: Field::Header(0, Part::Value),
    };
    let changes = replace(&ws, &literal("staging"), "live", &[slot]).unwrap();
    assert!(changes.is_empty());
}
