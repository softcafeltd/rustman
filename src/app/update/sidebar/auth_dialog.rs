use std::str::FromStr;

use iced::Task;
use rustman_core::store::Change;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::app::request_ops::token_call;
use crate::domain::group::Group;
use crate::domain::model::AuthKind;
use crate::domain::oauth2::OAuth2Grant;
use crate::domain::request::{ApiKeyLocation, AuthType};
use crate::message::{AuthDialogMsg, Message, SidebarMsg};
use crate::state::sidebar::{AuthDialog, AuthTarget};
use crate::state::tabs::TokenFetch;

pub(super) fn handle(state: &mut AppState, msg: AuthDialogMsg) -> Task<Message> {
    match msg {
        AuthDialogMsg::Opened(target) => open(state, target),
        AuthDialogMsg::Saved => save(state),
        AuthDialogMsg::Closed => state.sidebar.auth_dialog = None,
        AuthDialogMsg::FetchToken => return fetch_token(state),
        AuthDialogMsg::TokenFetched { generation, result } => {
            token_fetched(state, generation, result)
        }
        edit => edit_draft(state, edit),
    }
    Task::none()
}

fn open(state: &mut AppState, target: AuthTarget) {
    state.sidebar.context_menu = None;
    let draft = match &target {
        AuthTarget::Collection(id) => state.collections.iter().find(|c| &c.id == id).map(|c| {
            let mut auth = c.auth.clone();
            if auth.active == AuthKind::Inherit {
                auth.active = AuthKind::None;
            }
            auth
        }),
        AuthTarget::Group(id) => state
            .groups
            .iter()
            .find(|g| &g.id == id)
            .map(|g| g.auth.clone()),
    };
    let Some(draft) = draft else {
        return;
    };
    state.sidebar.auth_dialog = Some(AuthDialog {
        target,
        draft,
        token_fetch: TokenFetch::Idle,
        generation: 0,
    });
}

fn edit_draft(state: &mut AppState, msg: AuthDialogMsg) {
    let Some(dialog) = state.sidebar.auth_dialog.as_mut() else {
        return;
    };
    let draft = &mut dialog.draft;
    match msg {
        AuthDialogMsg::TypeChanged(id) => {
            let kind = AuthKind::from(AuthType::from_str(&id).unwrap_or(AuthType::None));
            let collection_cannot_inherit =
                matches!(dialog.target, AuthTarget::Collection(_)) && kind == AuthKind::Inherit;
            if !collection_cannot_inherit {
                draft.active = kind;
            }
        }
        AuthDialogMsg::Edited(field, text) => *draft.text_mut(field) = text,
        AuthDialogMsg::ApiKeyLocationChanged(id) => {
            draft.api_key.location =
                ApiKeyLocation::from_str(&id).unwrap_or(ApiKeyLocation::Header);
        }
        AuthDialogMsg::GrantChanged(id) => draft.oauth2.grant = OAuth2Grant::from_id(&id),
        AuthDialogMsg::Opened(_)
        | AuthDialogMsg::FetchToken
        | AuthDialogMsg::TokenFetched { .. }
        | AuthDialogMsg::Saved
        | AuthDialogMsg::Closed => {}
    }
}

fn collection_of_group<'a>(groups: &'a [Group], id: &str) -> Option<&'a str> {
    let mut current = groups.iter().find(|g| g.id == id)?;
    for _ in 0..=groups.len() {
        if current.parent_is_collection {
            return Some(current.parent_id.as_str());
        }
        current = groups.iter().find(|g| g.id == current.parent_id)?;
    }
    None
}

fn fetch_token(state: &mut AppState) -> Task<Message> {
    let Some(dialog) = state.sidebar.auth_dialog.as_ref() else {
        return Task::none();
    };
    let oauth2 = dialog.draft.oauth2.clone();
    let collection_id = match &dialog.target {
        AuthTarget::Collection(id) => Some(id.as_str()),
        AuthTarget::Group(id) => collection_of_group(&state.groups, id),
    };
    let collection_variables = collection_id
        .and_then(|id| state.collections.iter().find(|c| c.id == id))
        .map_or(&[][..], |c| c.variables.as_slice());
    let env = crate::domain::environment::layered(collection_variables, state.active_env());
    let call = match token_call(state, &oauth2, env.as_ref()) {
        Ok(call) => call,
        Err(error) => {
            if let Some(dialog) = state.sidebar.auth_dialog.as_mut() {
                dialog.token_fetch = TokenFetch::Failed(error);
            }
            return Task::none();
        }
    };
    let Some(dialog) = state.sidebar.auth_dialog.as_mut() else {
        return Task::none();
    };
    dialog.generation = dialog.generation.wrapping_add(1);
    dialog.token_fetch = TokenFetch::Fetching;
    let generation = dialog.generation;
    call.run(CancellationToken::new(), move |result| {
        Message::Sidebar(SidebarMsg::AuthDialog(AuthDialogMsg::TokenFetched {
            generation,
            result,
        }))
    })
}

fn token_fetched(state: &mut AppState, generation: u64, result: Result<String, String>) {
    let Some(dialog) = state.sidebar.auth_dialog.as_mut() else {
        return;
    };
    if dialog.generation != generation {
        return;
    }
    match result {
        Ok(token) => {
            dialog.draft.oauth2.access_token = token;
            dialog.token_fetch = TokenFetch::Done;
        }
        Err(error) => dialog.token_fetch = TokenFetch::Failed(error),
    }
}

fn save(state: &mut AppState) {
    let Some(dialog) = state.sidebar.auth_dialog.take() else {
        return;
    };
    match dialog.target {
        AuthTarget::Collection(id) => {
            let Some(collection) = state.collections.iter_mut().find(|c| c.id == id) else {
                return;
            };
            collection.auth = dialog.draft;
            let changed = collection.clone();
            state.write(vec![Change::PutCollection(changed)]);
        }
        AuthTarget::Group(id) => {
            let Some(group) = state.groups.iter_mut().find(|g| g.id == id) else {
                return;
            };
            group.auth = dialog.draft.clone();
            state.write(vec![Change::SetGroupAuth {
                id,
                auth: dialog.draft,
            }]);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::group::Group;
    use crate::domain::model::{AuthField, AuthKind};
    use crate::message::{AuthDialogMsg, Message, SidebarMsg};
    use crate::state::sidebar::AuthTarget;

    fn send(state: &mut crate::app::AppState, msg: AuthDialogMsg) {
        let _ = crate::app::update::update(state, Message::Sidebar(SidebarMsg::AuthDialog(msg)));
    }

    fn state_with_tree() -> (
        crate::app::AppState,
        crate::test_support::TempDir,
        String,
        String,
    ) {
        let dir = crate::test_support::TempDir::new("auth-dialog");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("API".into());
        let collection_id = collection.id.clone();
        state.collections.push(collection);
        let group = Group::new(collection_id.clone(), true, "Admin".into(), 0);
        let group_id = group.id.clone();
        state.groups.push(group);
        (state, dir, collection_id, group_id)
    }

    #[test]
    fn a_collection_keeps_the_auth_typed_into_the_dialog() {
        let (mut state, _dir, collection_id, _) = state_with_tree();
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        send(&mut state, AuthDialogMsg::TypeChanged("bearer".into()));
        send(
            &mut state,
            AuthDialogMsg::Edited(AuthField::BearerToken, "{{token}}".into()),
        );
        send(&mut state, AuthDialogMsg::Saved);

        assert!(state.sidebar.auth_dialog.is_none());
        assert_eq!(state.collections[0].auth.active, AuthKind::Bearer);
        assert_eq!(state.collections[0].auth.bearer.token, "{{token}}");
    }

    #[test]
    fn a_collection_cannot_inherit_but_a_folder_can() {
        let (mut state, _dir, collection_id, group_id) = state_with_tree();
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        send(&mut state, AuthDialogMsg::TypeChanged("inherit".into()));
        assert_eq!(
            state.sidebar.auth_dialog.as_ref().unwrap().draft.active,
            AuthKind::None
        );

        send(&mut state, AuthDialogMsg::Closed);
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Group(group_id)),
        );
        assert_eq!(
            state.sidebar.auth_dialog.as_ref().unwrap().draft.active,
            AuthKind::Inherit
        );
        send(&mut state, AuthDialogMsg::TypeChanged("basic".into()));
        send(&mut state, AuthDialogMsg::TypeChanged("inherit".into()));
        assert_eq!(
            state.sidebar.auth_dialog.as_ref().unwrap().draft.active,
            AuthKind::Inherit
        );
    }

    #[test]
    fn a_folder_saves_its_auth_and_closing_discards_edits() {
        let (mut state, _dir, _, group_id) = state_with_tree();
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Group(group_id.clone())),
        );
        send(&mut state, AuthDialogMsg::TypeChanged("basic".into()));
        send(
            &mut state,
            AuthDialogMsg::Edited(AuthField::BasicUser, "ada".into()),
        );
        send(&mut state, AuthDialogMsg::Closed);
        assert!(state.groups[0].auth.is_inheriting());

        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Group(group_id)),
        );
        send(&mut state, AuthDialogMsg::TypeChanged("basic".into()));
        send(
            &mut state,
            AuthDialogMsg::Edited(AuthField::BasicUser, "ada".into()),
        );
        send(&mut state, AuthDialogMsg::Saved);
        assert_eq!(state.groups[0].auth.active, AuthKind::Basic);
        assert_eq!(state.groups[0].auth.basic.user, "ada");
    }

    #[test]
    fn only_the_latest_token_answer_lands() {
        let (mut state, _dir, collection_id, _) = state_with_tree();
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        state.sidebar.auth_dialog.as_mut().unwrap().generation = 2;
        send(
            &mut state,
            AuthDialogMsg::TokenFetched {
                generation: 1,
                result: Ok("stale".into()),
            },
        );
        assert_eq!(
            state
                .sidebar
                .auth_dialog
                .as_ref()
                .unwrap()
                .draft
                .oauth2
                .access_token,
            ""
        );
        send(
            &mut state,
            AuthDialogMsg::TokenFetched {
                generation: 2,
                result: Ok("fresh".into()),
            },
        );
        assert_eq!(
            state
                .sidebar
                .auth_dialog
                .as_ref()
                .unwrap()
                .draft
                .oauth2
                .access_token,
            "fresh"
        );
        send(
            &mut state,
            AuthDialogMsg::TokenFetched {
                generation: 2,
                result: Err("boom".into()),
            },
        );
        assert_eq!(
            state.sidebar.auth_dialog.as_ref().unwrap().token_fetch,
            crate::state::tabs::TokenFetch::Failed("boom".into())
        );
    }

    #[test]
    fn the_open_dialog_builds_its_view_for_every_type() {
        let (mut state, _dir, collection_id, _) = state_with_tree();
        send(
            &mut state,
            AuthDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        for id in ["none", "bearer", "basic", "apikey", "jwt-user", "oauth2"] {
            send(&mut state, AuthDialogMsg::TypeChanged(id.into()));
            assert!(state.modal_open());
            std::hint::black_box(crate::ui::layout::view(&state));
        }
    }
}
