use rustman_core::bulk;
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::request::{AuthType, KeyValue};
use rustman_core::store::Change;

fn request(name: &str) -> SavedRequest {
    SavedRequest::new_in("c".into(), name.into())
}

fn put(change: &Change) -> &SavedRequest {
    match change {
        Change::PutRequest(request) => request,
        other => panic!("unexpected {other:?}"),
    }
}

fn header(key: &str, value: &str, enabled: bool) -> KeyValue {
    let mut row = KeyValue::new_empty();
    row.key = key.into();
    row.value = value.into();
    row.enabled = enabled;
    row
}

#[test]
fn set_header_adds_updates_and_enables_case_insensitively() {
    let plain = request("a");
    let mut existing = request("b");
    existing.headers = vec![header("x-trace", "old", false)];
    let mut same = request("c");
    same.headers = vec![header("X-Trace", "new", true)];
    let changes = bulk::set_header(&[&plain, &existing, &same], "X-Trace", "new");
    assert_eq!(changes.len(), 2);
    assert_eq!(put(&changes[0]).headers[0].key, "X-Trace");
    assert_eq!(put(&changes[0]).headers[0].value, "new");
    assert_eq!(put(&changes[1]).headers[0].value, "new");
    assert!(put(&changes[1]).headers[0].enabled);
}

#[test]
fn set_header_ignores_a_blank_name() {
    assert!(bulk::set_header(&[&request("a")], "  ", "v").is_empty());
}

#[test]
fn remove_header_only_touches_requests_that_have_it() {
    let plain = request("a");
    let mut tagged = request("b");
    tagged.headers = vec![header("X-Trace", "1", true), header("Accept", "*/*", true)];
    let changes = bulk::remove_header(&[&plain, &tagged], "x-trace");
    assert_eq!(changes.len(), 1);
    assert_eq!(put(&changes[0]).headers.len(), 1);
    assert_eq!(put(&changes[0]).headers[0].key, "Accept");
}

#[test]
fn inherit_auth_skips_requests_already_inheriting() {
    let mut basic = request("a");
    basic.auth_type = AuthType::Basic;
    let mut inheriting = request("b");
    inheriting.auth_type = AuthType::Inherit;
    let changes = bulk::inherit_auth(&[&basic, &inheriting]);
    assert_eq!(changes.len(), 1);
    assert_eq!(put(&changes[0]).auth_type, AuthType::Inherit);
}

#[test]
fn duplicates_get_new_ids_and_stay_in_their_folder() {
    let mut a = request("a");
    a.group_id = Some("g".into());
    let copies = bulk::duplicates(&[&a]);
    assert_ne!(copies[0].id, a.id);
    assert_eq!(copies[0].group_id.as_deref(), Some("g"));
    assert_eq!(copies[0].name, "a copy");
}
