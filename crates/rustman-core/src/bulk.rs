use crate::domain::collection::SavedRequest;
use crate::domain::request::{AuthType, KeyValue};
use crate::store::Change;

fn is_header(row: &KeyValue, name: &str) -> bool {
    row.key.trim().eq_ignore_ascii_case(name.trim())
}

fn changed(requests: &[&SavedRequest], edit: impl Fn(&mut SavedRequest) -> bool) -> Vec<Change> {
    requests
        .iter()
        .filter_map(|request| {
            let mut edited = (*request).clone();
            edit(&mut edited).then(|| Change::PutRequest(Box::new(edited)))
        })
        .collect()
}

pub fn set_header(requests: &[&SavedRequest], name: &str, value: &str) -> Vec<Change> {
    let name = name.trim();
    if name.is_empty() {
        return Vec::new();
    }
    changed(requests, |request| {
        let mut touched = false;
        let mut found = false;
        for row in request
            .headers
            .iter_mut()
            .filter(|row| is_header(row, name))
        {
            found = true;
            if row.value != value || !row.enabled {
                value.clone_into(&mut row.value);
                row.enabled = true;
                touched = true;
            }
        }
        if !found {
            let mut row = KeyValue::new_empty();
            name.clone_into(&mut row.key);
            value.clone_into(&mut row.value);
            let blank = request.headers.iter().position(KeyValue::is_blank);
            match blank {
                Some(index) => request.headers[index] = row,
                None => request.headers.push(row),
            }
            touched = true;
        }
        touched
    })
}

pub fn remove_header(requests: &[&SavedRequest], name: &str) -> Vec<Change> {
    let name = name.trim();
    if name.is_empty() {
        return Vec::new();
    }
    changed(requests, |request| {
        let before = request.headers.len();
        request.headers.retain(|row| !is_header(row, name));
        request.headers.len() != before
    })
}

pub fn inherit_auth(requests: &[&SavedRequest]) -> Vec<Change> {
    changed(requests, |request| {
        let differs = request.auth_type != AuthType::Inherit;
        request.auth_type = AuthType::Inherit;
        differs
    })
}

pub fn duplicates(requests: &[&SavedRequest]) -> Vec<SavedRequest> {
    requests
        .iter()
        .map(|request| {
            let mut copy = request.duplicate_in(
                request.collection_id.clone(),
                format!("{} copy", request.name),
            );
            copy.group_id.clone_from(&request.group_id);
            copy.sort_order = request.sort_order + 1;
            copy
        })
        .collect()
}
