use iced::Task;
use rustman_core::domain::environment::{Scope, lookup, set_current_value_as};
use rustman_core::domain::variable::VariableKind;
use rustman_core::store::Change;

use crate::app::AppState;
use crate::message::{Message, SidebarMsg, SidebarPanel, VarCardMsg, VariablesDialogMsg};
use crate::state::var_card::{VarCard, VarTarget};

pub(super) fn handle(state: &mut AppState, msg: VarCardMsg) -> Task<Message> {
    match msg {
        VarCardMsg::Opened { field, name } => {
            open(state, field, name);
            Task::none()
        }
        VarCardMsg::Closed => {
            state.var_card = None;
            Task::none()
        }
        VarCardMsg::DraftChanged(draft) => {
            if let Some(card) = state.var_card.as_mut() {
                card.draft = draft;
            }
            Task::none()
        }
        VarCardMsg::TargetChosen(target) => {
            if let Some(card) = state.var_card.as_mut()
                && card.targets.contains(&target)
            {
                card.target = Some(target);
                card.secret &= card.can_choose_secret();
            }
            Task::none()
        }
        VarCardMsg::SecretToggled => {
            if let Some(card) = state.var_card.as_mut()
                && card.can_choose_secret()
            {
                card.secret = !card.secret;
                card.revealed = false;
            }
            Task::none()
        }
        VarCardMsg::RevealToggled => {
            if let Some(card) = state.var_card.as_mut() {
                card.revealed = !card.revealed;
            }
            Task::none()
        }
        VarCardMsg::Saved => {
            save(state);
            Task::none()
        }
        VarCardMsg::EditAll => edit_all(state),
    }
}

fn collection_id(state: &AppState) -> Option<String> {
    let tab = state.tabs.active_tab();
    tab.saved_as
        .as_ref()
        .map(|(collection_id, _)| collection_id.clone())
        .filter(|id| state.collections.iter().any(|c| &c.id == id))
}

fn open(state: &mut AppState, field: String, name: String) {
    let collection = collection_id(state);
    let collection_vars = collection
        .as_deref()
        .and_then(|id| state.collections.iter().find(|c| c.id == id))
        .map_or(&[][..], |c| c.variables.as_slice());
    let found = lookup(&state.globals, collection_vars, state.active_env(), &name);
    let mut targets = Vec::new();
    if found.scope == Scope::Undefined {
        if state.active_env().is_some() {
            targets.push(VarTarget::Environment);
        }
        if collection.is_some() {
            targets.push(VarTarget::Collection);
        }
        targets.push(VarTarget::Globals);
    }
    state.var_card = Some(VarCard {
        tab_id: state.tabs.active_tab().id.clone(),
        field,
        name,
        draft: found.value.clone().unwrap_or_default(),
        value: found.value,
        scope: found.scope,
        target: targets.first().copied(),
        targets,
        secret: found.secret,
        revealed: false,
    });
}

fn target_of(card: &VarCard) -> Option<VarTarget> {
    match &card.scope {
        Scope::Environment(_) => Some(VarTarget::Environment),
        Scope::Collection => Some(VarTarget::Collection),
        Scope::Globals => Some(VarTarget::Globals),
        Scope::Undefined => card.target,
        Scope::Dynamic => None,
    }
}

fn save(state: &mut AppState) {
    let Some(card) = state.var_card.take() else {
        return;
    };
    let Some(target) = target_of(&card) else {
        return;
    };
    let value = card.draft;
    let new_kind = if card.secret {
        VariableKind::Secret
    } else {
        VariableKind::Default
    };
    match target {
        VarTarget::Environment => {
            if let Some(env) = state.environments.iter_mut().find(|e| e.is_active) {
                env.disabled.remove(&card.name);
                if card.secret {
                    env.secret.insert(card.name.clone());
                }
                env.variables.insert(card.name, value);
                let changed = env.clone();
                state.write(vec![Change::PutEnvironment(changed)]);
            }
        }
        VarTarget::Collection => {
            let id = collection_id(state);
            if let Some(collection) = state
                .collections
                .iter_mut()
                .find(|c| Some(&c.id) == id.as_ref())
            {
                set_current_value_as(&mut collection.variables, &card.name, &value, new_kind);
                let changed = collection.clone();
                state.write(vec![Change::PutCollection(changed)]);
            }
        }
        VarTarget::Globals => {
            set_current_value_as(&mut state.globals, &card.name, &value, new_kind);
            state.write(vec![Change::PutGlobals(state.globals.clone())]);
        }
    }
}

fn edit_all(state: &mut AppState) -> Task<Message> {
    let Some(card) = state.var_card.take() else {
        return Task::none();
    };
    let sidebar = match target_of(&card) {
        Some(VarTarget::Environment) => SidebarMsg::PanelSelected(SidebarPanel::Environments),
        Some(VarTarget::Collection) => match collection_id(state) {
            Some(id) => SidebarMsg::VariablesDialog(VariablesDialogMsg::Opened(id)),
            None => return Task::none(),
        },
        Some(VarTarget::Globals) => SidebarMsg::VariablesDialog(VariablesDialogMsg::GlobalsOpened),
        None => return Task::none(),
    };
    Task::done(Message::Sidebar(sidebar))
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::Collection;
    use rustman_core::domain::environment::AppEnvironment;
    use rustman_core::domain::variable::Variable;

    use super::*;
    use crate::test_support::{TempDir, complete};

    fn send(state: &mut AppState, msg: VarCardMsg) {
        let task = crate::app::update::update(state, Message::VarCard(msg));
        complete(state, task);
    }

    fn state() -> (AppState, TempDir) {
        let dir = TempDir::new("var-card");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let env = AppEnvironment {
            id: "env".into(),
            name: "Local".into(),
            variables: [("base".to_owned(), "http://a.test".to_owned())].into(),
            is_active: true,
            ..Default::default()
        };
        crate::services::storage::save_environment(&state.db(), &env).unwrap();
        state.environments = vec![env];
        let mut collection = Collection::new("Shop".into());
        collection.variables = vec![Variable {
            key: "token".into(),
            value: "shared".into(),
            ..Variable::new_empty()
        }];
        crate::services::storage::create_collection(&state.db(), &collection).unwrap();
        state.tabs.active_tab_mut().saved_as = Some((collection.id.clone(), "r1".into()));
        state.collections.push(collection);
        state.globals = vec![Variable {
            key: "region".into(),
            value: "eu".into(),
            ..Variable::new_empty()
        }];
        state
            .tabs
            .active_tab_mut()
            .set_url("{{base}}/{{token}}/{{region}}/{{$guid}}/{{missing}}".into());
        (state, dir)
    }

    fn open(state: &mut AppState, name: &str) {
        send(
            state,
            VarCardMsg::Opened {
                field: "url".into(),
                name: name.into(),
            },
        );
    }

    fn edit(state: &mut AppState, name: &str, value: &str) {
        open(state, name);
        send(state, VarCardMsg::DraftChanged(value.into()));
        send(state, VarCardMsg::Saved);
        assert!(state.var_card.is_none(), "saving closes the card");
    }

    #[test]
    fn the_card_shows_the_value_and_where_it_comes_from() {
        let (mut state, _dir) = state();
        open(&mut state, "base");
        let card = state.var_card.clone().unwrap();
        assert_eq!(
            (card.value.as_deref(), card.scope.clone()),
            (Some("http://a.test"), Scope::Environment("Local".into()))
        );
        assert!(card.targets.is_empty() && card.editable() && !card.edited());
        open(&mut state, "token");
        assert_eq!(state.var_card.as_ref().unwrap().scope, Scope::Collection);
        open(&mut state, "region");
        assert_eq!(state.var_card.as_ref().unwrap().scope, Scope::Globals);
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, VarCardMsg::Closed);
        assert!(state.var_card.is_none());
    }

    #[test]
    fn edits_land_in_the_scope_the_value_comes_from_and_are_saved() {
        let (mut state, _dir) = state();
        edit(&mut state, "base", "http://b.test");
        edit(&mut state, "token", "mine");
        edit(&mut state, "region", "us");
        assert_eq!(state.environments[0].variables["base"], "http://b.test");
        let token = &state.collections[0].variables[0];
        assert_eq!(
            (token.value.as_str(), token.effective_value()),
            ("shared", "mine"),
            "the shared value is kept"
        );
        assert_eq!(state.globals[0].effective_value(), "us");
        let db = state.db();
        let saved = crate::services::storage::get_environments(&db).unwrap();
        assert_eq!(saved[0].variables["base"], "http://b.test");
        let saved = crate::services::storage::get_collections(&db).unwrap();
        assert_eq!(saved[0].variables[0].effective_value(), "mine");
        assert_eq!(
            state.effective_env().unwrap().variables["base"],
            "http://b.test",
            "the next send resolves with the new value"
        );
    }

    #[test]
    fn an_undefined_name_is_added_to_the_chosen_scope() {
        let (mut state, _dir) = state();
        open(&mut state, "missing");
        let card = state.var_card.clone().unwrap();
        assert_eq!(card.scope, Scope::Undefined);
        assert_eq!(
            card.targets,
            [
                VarTarget::Environment,
                VarTarget::Collection,
                VarTarget::Globals
            ]
        );
        assert_eq!(card.target, Some(VarTarget::Environment));
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, VarCardMsg::TargetChosen(VarTarget::Globals));
        send(&mut state, VarCardMsg::DraftChanged("42".into()));
        send(&mut state, VarCardMsg::Saved);
        assert!(
            state
                .globals
                .iter()
                .any(|v| v.key == "missing" && v.effective_value() == "42")
        );
        assert!(!state.environments[0].variables.contains_key("missing"));
    }

    #[test]
    fn a_secret_can_be_created_in_any_scope() {
        let (mut state, _dir) = state();
        open(&mut state, "missing");
        send(&mut state, VarCardMsg::SecretToggled);
        send(&mut state, VarCardMsg::DraftChanged("s3cret".into()));
        send(&mut state, VarCardMsg::Saved);
        assert!(
            state.environments[0].secret.contains("missing"),
            "an environment keeps the secret flag"
        );
        assert_eq!(state.environments[0].variables["missing"], "s3cret");
        open(&mut state, "other");
        send(&mut state, VarCardMsg::TargetChosen(VarTarget::Globals));
        send(&mut state, VarCardMsg::SecretToggled);
        assert!(state.var_card.as_ref().unwrap().masked());
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, VarCardMsg::RevealToggled);
        assert!(!state.var_card.as_ref().unwrap().masked());
        send(&mut state, VarCardMsg::DraftChanged("hunter2".into()));
        send(&mut state, VarCardMsg::Saved);
        let row = state.globals.iter().find(|v| v.key == "other").unwrap();
        assert_eq!(
            (row.kind, row.effective_value()),
            (VariableKind::Secret, "hunter2")
        );
        assert!(row.value.is_empty(), "the shared initial value stays empty");
        open(&mut state, "other");
        let card = state.var_card.clone().unwrap();
        assert!(
            card.secret && card.masked(),
            "an existing secret opens masked"
        );
    }

    #[test]
    fn every_pane_builds_with_its_card_open() {
        use crate::domain::request::BodyType;
        use crate::message::RequestTab;
        let (mut state, _dir) = state();
        let panes = [
            (RequestTab::Params, BodyType::None, "param:x"),
            (RequestTab::Headers, BodyType::None, "header_key:x"),
            (RequestTab::Body, BodyType::Json, "body"),
            (RequestTab::Body, BodyType::GraphQL, "graphql_query"),
            (RequestTab::Body, BodyType::GraphQL, "graphql_variables"),
            (RequestTab::Body, BodyType::Multipart, "form_value:x"),
            (RequestTab::Body, BodyType::UrlEncoded, "form_value:x"),
            (RequestTab::Body, BodyType::Xml, "body"),
            (RequestTab::Body, BodyType::Binary, "body"),
            (RequestTab::Auth, BodyType::None, "auth:Token"),
        ];
        for (request_tab, body_type, field) in panes {
            let tab = state.tabs.active_tab_mut();
            tab.active_request_tab = request_tab;
            tab.body_type = body_type;
            send(
                &mut state,
                VarCardMsg::Opened {
                    field: field.into(),
                    name: "missing".into(),
                },
            );
            std::hint::black_box(crate::ui::layout::view(&state));
        }
    }

    #[test]
    fn built_in_names_are_read_only() {
        let (mut state, _dir) = state();
        open(&mut state, "$guid");
        let card = state.var_card.clone().unwrap();
        assert_eq!(card.scope, Scope::Dynamic);
        assert!(!card.editable());
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, VarCardMsg::DraftChanged("x".into()));
        send(&mut state, VarCardMsg::Saved);
        assert!(state.globals.iter().all(|v| v.key != "$guid"));
        assert!(!state.environments[0].variables.contains_key("$guid"));
    }

    #[test]
    fn edit_all_opens_the_editor_of_that_scope() {
        let (mut state, _dir) = state();
        open(&mut state, "region");
        send(&mut state, VarCardMsg::EditAll);
        assert!(state.var_card.is_none());
        assert!(state.sidebar.variables_dialog.is_some());
    }
}
