//! Credentials stay in the local database: collection files in git hold
//! them blanked by [`rustman_core::secrets`], and loading a file back must
//! never let those blanks replace the values kept locally.

use std::collections::HashMap;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::group::{Group, ImportedCollection, ImportedGroup};
use rustman_core::domain::model::AuthSettings;
use rustman_core::domain::request::KeyValue;
use rustman_core::domain::variable::{Variable, VariableKind};
use rustman_core::secrets::{is_secret_value, strip_secrets};

/// Fills the secrets an incoming (pulled, checked out or restored)
/// collection lacks from `local`, the same collection's requests as stored
/// now, and from `local_variables`, its variables as stored now: every
/// current value, and the initial value of a secret variable.
///
/// A blank incoming secret never replaces a local one. A non-blank one, from
/// a commit made before secrets were stripped, fills only a blank local
/// field; a changed `{{variable}}` reference follows git. Header and cookie rows are
/// matched by id and merged only where stripping would have blanked them,
/// so other edits to them still come from git.
pub fn keep_local_secrets(
    incoming: &mut ImportedCollection,
    local: &[SavedRequest],
    local_variables: &[Variable],
) {
    keep_local_variables(&mut incoming.collection.variables, local_variables);
    let local: HashMap<&str, &SavedRequest> = local.iter().map(|r| (r.id.as_str(), r)).collect();
    for_each_request(incoming, |theirs| {
        if let Some(mine) = local.get(theirs.id.as_str()) {
            merge(theirs, mine);
        }
    });
}

/// [`keep_local_secrets`] for the auth of the collection and of its folders,
/// from `local_collection` and `local_groups` as stored now.
pub fn keep_local_auth(
    incoming: &mut ImportedCollection,
    local_collection: &AuthSettings,
    local_groups: &[Group],
) {
    keep_auth(&mut incoming.collection.auth, local_collection);
    keep_group_auth(&mut incoming.groups, local_groups);
}

fn keep_group_auth(groups: &mut [ImportedGroup], local: &[Group]) {
    for group in groups {
        if let Some(mine) = local.iter().find(|g| g.id == group.id) {
            keep_auth(&mut group.auth, &mine.auth);
        }
        keep_group_auth(&mut group.groups, local);
    }
}

fn keep_auth(theirs: &mut AuthSettings, mine: &AuthSettings) {
    keep(&mut theirs.bearer.token, &mine.bearer.token);
    keep(&mut theirs.basic.pass, &mine.basic.pass);
    keep(&mut theirs.api_key.value, &mine.api_key.value);
    keep(&mut theirs.jwt.secret, &mine.jwt.secret);
    keep(&mut theirs.cookie.cookies, &mine.cookie.cookies);
    keep(&mut theirs.oauth2.access_token, &mine.oauth2.access_token);
    keep(&mut theirs.oauth2.client_secret, &mine.oauth2.client_secret);
    keep(&mut theirs.oauth2.password, &mine.oauth2.password);
    keep(&mut theirs.digest.pass, &mine.digest.pass);
    keep(&mut theirs.aws_sigv4.secret_key, &mine.aws_sigv4.secret_key);
    keep(
        &mut theirs.aws_sigv4.session_token,
        &mine.aws_sigv4.session_token,
    );
}

fn keep_local_variables(theirs: &mut [Variable], mine: &[Variable]) {
    for variable in theirs {
        let Some(local) = mine.iter().find(|m| m.id == variable.id) else {
            continue;
        };
        variable.current.clone_from(&local.current);
        if variable.kind == VariableKind::Secret {
            keep(&mut variable.value, &local.value);
        }
    }
}

fn merge(theirs: &mut SavedRequest, mine: &SavedRequest) {
    let mut stripped = mine.clone();
    strip_secrets(&mut stripped);
    keep(&mut theirs.bearer_token, &mine.bearer_token);
    keep(&mut theirs.basic_pass, &mine.basic_pass);
    keep(&mut theirs.api_key_value, &mine.api_key_value);
    keep(&mut theirs.jwt_secret, &mine.jwt_secret);
    keep(&mut theirs.cookie_string, &mine.cookie_string);
    keep(&mut theirs.oauth2.access_token, &mine.oauth2.access_token);
    keep(&mut theirs.oauth2.client_secret, &mine.oauth2.client_secret);
    keep(&mut theirs.oauth2.password, &mine.oauth2.password);
    keep(&mut theirs.digest.pass, &mine.digest.pass);
    keep(&mut theirs.aws_sigv4.secret_key, &mine.aws_sigv4.secret_key);
    keep(
        &mut theirs.aws_sigv4.session_token,
        &mine.aws_sigv4.session_token,
    );
    let mut options = mine.protocol_options.clone();
    for (theirs, mine) in theirs
        .protocol_options
        .credentials()
        .zip(options.credentials())
    {
        keep(theirs, mine);
    }
    keep_rows(&mut theirs.headers, &mine.headers, &stripped.headers);
    keep_rows(&mut theirs.cookies, &mine.cookies, &stripped.cookies);
}

/// The local value wins, unless both are `{{variable}}` references: then
/// git's choice of variable does. A real local secret is never replaced.
fn keep(theirs: &mut String, mine: &str) {
    let reference_from_git =
        !theirs.trim().is_empty() && !is_secret_value(theirs) && !is_secret_value(mine);
    if !mine.is_empty() && !reference_from_git {
        mine.clone_into(theirs);
    }
}

/// [`keep`] for the rows whose local value stripping blanks.
fn keep_rows(theirs: &mut [KeyValue], mine: &[KeyValue], stripped: &[KeyValue]) {
    for row in theirs {
        let local = mine.iter().zip(stripped).find(|(m, _)| m.id == row.id);
        if let Some((mine, stripped)) = local
            && stripped.value != mine.value
        {
            keep(&mut row.value, &mine.value);
        }
    }
}

fn for_each_request(collection: &mut ImportedCollection, mut f: impl FnMut(&mut SavedRequest)) {
    fn walk(group: &mut ImportedGroup, f: &mut impl FnMut(&mut SavedRequest)) {
        group.requests.iter_mut().for_each(&mut *f);
        for child in &mut group.groups {
            walk(child, f);
        }
    }
    collection.requests.iter_mut().for_each(&mut f);
    for group in &mut collection.groups {
        walk(group, &mut f);
    }
}
