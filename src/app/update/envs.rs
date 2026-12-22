use iced::Task;
use rustman_core::compare::response_text;
use rustman_core::domain::environment::{AppEnvironment, layered_with_globals};
use rustman_core::domain::response::HttpResponse;
use rustman_core::run::Runner;
use rustman_core::store::Change;

use super::examples;
use crate::app::AppState;
use crate::app::request_ops::send_options;
use crate::message::{EnvMsg, Message, ResponseTab};
use crate::services::http::ReqwestTransport;
use crate::state::comparison::Comparison;
use crate::state::env_tools::EnvCompare;
use crate::state::protection::acknowledgement_needed;

pub(super) fn handle(state: &mut AppState, msg: EnvMsg) -> Task<Message> {
    match msg {
        EnvMsg::CompareOpened => open_compare(state),
        EnvMsg::CompareOpenedFor(request_id) => {
            state.sidebar.context_menu = None;
            if let Some(request) = state
                .requests
                .values()
                .flatten()
                .find(|request| request.id == request_id)
            {
                state.tabs.open_request(request);
            }
            open_compare(state);
        }
        EnvMsg::CompareClosed => state.env_compare = None,
        EnvMsg::LeftChosen(id) => choose(state, |compare| compare.left = Some(id)),
        EnvMsg::RightChosen(id) => choose(state, |compare| compare.right = Some(id)),
        EnvMsg::CompareAcknowledged => {
            if let Some(compare) = &mut state.env_compare {
                compare.acknowledged = !compare.acknowledged;
                compare.error = None;
            }
        }
        EnvMsg::CompareRun => return run_compare(state),
        EnvMsg::CompareDone {
            tab_id,
            left,
            right,
        } => return show_comparison(state, &tab_id, left, right),
        EnvMsg::MatrixOpened => state.env_matrix = true,
        EnvMsg::MatrixClosed => state.env_matrix = false,
        EnvMsg::CellEdited {
            env_id,
            name,
            value,
        } => edit_cell(state, &env_id, &name, value),
    }
    Task::none()
}

fn open_compare(state: &mut AppState) {
    if state.environments.len() < 2 {
        state.status_message = Some("Create two environments to compare them".to_owned());
        return;
    }
    let ids: Vec<String> = state.environments.iter().map(|e| e.id.clone()).collect();
    let active = state.active_env().map(|e| e.id.clone());
    state.env_compare = Some(EnvCompare::starting_with(active.as_deref(), &ids));
}

fn choose(state: &mut AppState, change: impl FnOnce(&mut EnvCompare)) {
    if let Some(compare) = &mut state.env_compare {
        change(compare);
        compare.error = None;
        compare.acknowledged = false;
    }
}

fn layered_for(
    state: &AppState,
    collection_id: Option<&str>,
    env_id: &str,
) -> Option<AppEnvironment> {
    let environment = state.environments.iter().find(|e| e.id == env_id)?;
    let collection_variables = collection_id
        .and_then(|id| state.collections.iter().find(|c| c.id == id))
        .map_or(&[][..], |c| c.variables.as_slice());
    layered_with_globals(&state.globals, collection_variables, Some(environment))
}

fn run_compare(state: &mut AppState) -> Task<Message> {
    let Some(compare) = state.env_compare.as_ref() else {
        return Task::none();
    };
    let Some((left_id, right_id)) = compare.pair() else {
        set_error(state, "Pick two different environments");
        return Task::none();
    };
    let (left_id, right_id) = (left_id.to_owned(), right_id.to_owned());
    let tab = state.tabs.active_tab();
    let collection_id = tab
        .saved_as
        .as_ref()
        .map(|(collection, _)| collection.clone());
    let model = state.with_inherited_auth(tab, tab.to_request());
    let tab_id = tab.id.clone();
    let (Some(left_env), Some(right_env)) = (
        layered_for(state, collection_id.as_deref(), &left_id),
        layered_for(state, collection_id.as_deref(), &right_id),
    ) else {
        set_error(state, "An environment is gone");
        return Task::none();
    };
    if let Some(env) = [&left_env, &right_env]
        .into_iter()
        .find(|env| env.needs_confirmation_for(&model.method))
        && !state.env_compare.as_ref().is_some_and(|c| c.acknowledged)
    {
        set_error(state, &acknowledgement_needed(&env.name));
        return Task::none();
    }
    let client = match state.http() {
        Ok(client) => client.clone(),
        Err(e) => {
            set_error(state, &format!("Couldn't set up the HTTP client: {e}"));
            return Task::none();
        }
    };
    let runner = Runner::new(
        ReqwestTransport::new(client),
        send_options(state.timeout_for(model.timeout_ms), model.retry),
    );
    let labels = (left_env.name.clone(), right_env.name.clone());
    state.env_compare = None;
    state.status_message = Some(format!("Sending in {} and {}…", labels.0, labels.1));
    Task::perform(
        async move {
            let left = runner.execute(model.resolve(Some(&left_env))).await;
            let right = runner.execute(model.resolve(Some(&right_env))).await;
            (
                response_text(&HttpResponse::from(left)),
                response_text(&HttpResponse::from(right)),
            )
        },
        move |(left, right)| {
            Message::Env(EnvMsg::CompareDone {
                tab_id: tab_id.clone(),
                left: (labels.0.clone(), left),
                right: (labels.1.clone(), right),
            })
        },
    )
}

fn set_error(state: &mut AppState, message: &str) {
    if let Some(compare) = &mut state.env_compare {
        compare.error = Some(message.to_owned());
    }
}

fn show_comparison(
    state: &mut AppState,
    tab_id: &str,
    left: (String, String),
    right: (String, String),
) -> Task<Message> {
    state.status_message = None;
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    tab.comparison = Some(Comparison::new(left.0, left.1, right.0, right.1));
    tab.active_response_tab = ResponseTab::Diff;
    examples::run(tab)
}

fn edit_cell(state: &mut AppState, env_id: &str, name: &str, value: String) {
    let Some(environment) = state.environments.iter_mut().find(|e| e.id == env_id) else {
        return;
    };
    environment.put(name, value);
    let change = Change::PutEnvironment(environment.clone());
    state.sidebar.sync_env_rows(&state.environments);
    state.write(vec![change]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn env(id: &str, host: &str) -> AppEnvironment {
        let mut environment = AppEnvironment {
            id: id.into(),
            name: id.into(),
            ..AppEnvironment::default()
        };
        environment.put("host", host.into());
        environment
    }

    fn app() -> (AppState, TempDir) {
        let dir = TempDir::new("envs");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        for environment in [env("dev", "localhost"), env("prod", "example.com")] {
            state.write(vec![Change::PutEnvironment(environment.clone())]);
            state.environments.push(environment);
        }
        (state, dir)
    }

    #[test]
    fn a_matrix_edit_changes_only_its_environment_and_the_store() {
        let (mut state, _dir) = app();
        let _ = handle(
            &mut state,
            EnvMsg::CellEdited {
                env_id: "prod".into(),
                name: "host".into(),
                value: "api.example.com".into(),
            },
        );
        let value_in = |id: &str| {
            state
                .environments
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.value_of("host").cloned())
        };
        assert_eq!(value_in("dev").as_deref(), Some("localhost"));
        assert_eq!(value_in("prod").as_deref(), Some("api.example.com"));
        let stored = crate::services::storage::get_environments(&state.db()).unwrap();
        let prod = stored.iter().find(|e| e.id == "prod").unwrap();
        assert_eq!(
            prod.value_of("host").map(String::as_str),
            Some("api.example.com")
        );
    }

    #[test]
    fn compare_needs_two_different_environments() {
        let (mut state, _dir) = app();
        let _ = handle(&mut state, EnvMsg::CompareOpened);
        let compare = state.env_compare.clone().unwrap();
        assert!(compare.pair().is_some());
        let same = compare.left.clone().unwrap();
        let _ = handle(&mut state, EnvMsg::RightChosen(same));
        let _ = handle(&mut state, EnvMsg::CompareRun);
        assert_eq!(
            state.env_compare.as_ref().unwrap().error.as_deref(),
            Some("Pick two different environments")
        );
    }

    #[test]
    fn comparing_a_post_with_a_protected_environment_needs_the_tick() {
        let (mut state, _dir) = app();
        state.environments[1].protected = true;
        let tab = state.tabs.active_tab_mut();
        tab.url = "http://127.0.0.1:1/orders".into();
        tab.method = crate::domain::request::HttpMethod::Post;
        let _ = handle(&mut state, EnvMsg::CompareOpened);
        let _ = handle(&mut state, EnvMsg::CompareRun);
        assert!(state.env_compare.as_ref().unwrap().error.is_some());
        std::hint::black_box(crate::ui::layout::view(&state));

        let _ = handle(&mut state, EnvMsg::CompareAcknowledged);
        let _ = handle(&mut state, EnvMsg::CompareRun);
        assert!(
            state.env_compare.is_none(),
            "the dialog closes and it sends"
        );
    }

    #[test]
    fn compare_with_fewer_than_two_environments_says_so() {
        let dir = TempDir::new("envs-one");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let _ = handle(&mut state, EnvMsg::CompareOpened);
        assert!(state.env_compare.is_none());
        assert!(state.status_message.is_some());
    }

    #[test]
    fn a_finished_comparison_opens_the_diff_on_that_tab() {
        let (mut state, _dir) = app();
        let tab_id = state.tabs.active_tab().id.clone();
        let _ = handle(
            &mut state,
            EnvMsg::CompareDone {
                tab_id,
                left: ("dev".into(), "HTTP 200 OK\n\none\n".into()),
                right: ("prod".into(), "HTTP 200 OK\n\ntwo\n".into()),
            },
        );
        let tab = state.tabs.active_tab();
        assert_eq!(tab.active_response_tab, ResponseTab::Diff);
        let comparison = tab.comparison.as_ref().unwrap();
        assert_eq!(
            (
                comparison.left_label.as_str(),
                comparison.right_label.as_str()
            ),
            ("dev", "prod")
        );
    }
}
