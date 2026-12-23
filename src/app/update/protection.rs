use iced::Task;
use rustman_core::time::now_millis;

use super::request;
use crate::app::AppState;
use crate::message::{Message, ProtectionMsg};

pub(super) fn handle(state: &mut AppState, msg: ProtectionMsg) -> Task<Message> {
    match msg {
        ProtectionMsg::Confirmed => return confirm(state),
        ProtectionMsg::Cancelled => state.protection.pending = None,
        ProtectionMsg::SnoozeToggled => {
            if let Some(pending) = &mut state.protection.pending {
                pending.snooze = !pending.snooze;
            }
        }
        ProtectionMsg::AskAgain(env_id) => state.protection.ask_again(&env_id),
    }
    Task::none()
}

fn confirm(state: &mut AppState) -> Task<Message> {
    let Some(confirmed) = state.protection.confirm(now_millis()) else {
        return Task::none();
    };
    let Some(index) = state
        .tabs
        .tabs
        .iter()
        .position(|tab| tab.id == confirmed.tab_id)
    else {
        return Task::none();
    };
    if index != state.tabs.active {
        state.tabs.switch_to(index);
    }
    request::ask_or_send(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::environment::AppEnvironment;
    use crate::domain::request::HttpMethod;
    use crate::message::RequestMsg;
    use crate::test_support::{TempDir, complete};

    const CLOSED_PORT_URL: &str = "http://127.0.0.1:1/orders";

    fn app(method: HttpMethod) -> (AppState, TempDir) {
        let dir = TempDir::new("protection");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "prod".into(),
            name: "production".into(),
            is_active: true,
            protected: true,
            ..AppEnvironment::default()
        }];
        let tab = state.tabs.active_tab_mut();
        tab.url = CLOSED_PORT_URL.into();
        tab.method = method;
        (state, dir)
    }

    fn send(state: &mut AppState, msg: Message) {
        let task = crate::app::update::update(state, msg);
        complete(state, task);
    }

    fn press_send(state: &mut AppState) {
        state.tabs.active_tab_mut().response = None;
        send(state, Message::Request(RequestMsg::Send));
    }

    fn went_out(state: &AppState) -> bool {
        state.tabs.active_tab().response.is_some()
    }

    #[test]
    fn a_post_waits_for_the_answer_and_a_cancel_sends_nothing() {
        let (mut state, _dir) = app(HttpMethod::Post);
        press_send(&mut state);
        assert!(!went_out(&state) && !state.tabs.active_tab().is_loading);
        assert!(state.modal_open());
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, Message::Protection(ProtectionMsg::Cancelled));
        assert!(!went_out(&state) && !state.modal_open());

        press_send(&mut state);
        send(&mut state, Message::Protection(ProtectionMsg::Confirmed));
        assert!(went_out(&state));

        press_send(&mut state);
        assert!(!went_out(&state), "the next send asks again");
    }

    #[test]
    fn a_get_and_an_unprotected_environment_send_at_once() {
        let (mut state, _dir) = app(HttpMethod::Get);
        press_send(&mut state);
        assert!(went_out(&state));

        let (mut state, _dir) = app(HttpMethod::Delete);
        state.environments[0].protected = false;
        press_send(&mut state);
        assert!(went_out(&state));
    }

    #[test]
    fn a_snooze_sends_without_asking_until_asked_again() {
        let (mut state, _dir) = app(HttpMethod::Post);
        press_send(&mut state);
        send(
            &mut state,
            Message::Protection(ProtectionMsg::SnoozeToggled),
        );
        send(&mut state, Message::Protection(ProtectionMsg::Confirmed));
        press_send(&mut state);
        assert!(went_out(&state));
        std::hint::black_box(crate::ui::layout::view(&state));

        send(
            &mut state,
            Message::Protection(ProtectionMsg::AskAgain("prod".into())),
        );
        press_send(&mut state);
        assert!(!went_out(&state));
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn a_script_that_turns_a_get_into_a_post_is_stopped_until_confirmed() {
        use crate::state::tabs::make_code_editor;

        let (mut state, _dir) = app(HttpMethod::Get);
        state.global_pre_request_editor = make_code_editor("pm.request.method = 'POST';", "js");
        press_send(&mut state);
        let error = |state: &AppState| {
            state
                .tabs
                .active_tab()
                .response
                .as_ref()
                .and_then(|response| response.error.clone())
                .unwrap_or_default()
        };
        assert!(error(&state).starts_with("Not sent"), "{}", error(&state));
        let pending = state.protection.pending.as_ref().unwrap();
        assert_eq!(pending.method, HttpMethod::Post);

        send(&mut state, Message::Protection(ProtectionMsg::Confirmed));
        assert!(!error(&state).is_empty() && !error(&state).starts_with("Not sent"));
        assert!(state.protection.pending.is_none());
    }
}
