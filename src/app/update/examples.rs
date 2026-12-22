use iced::Task;
use rustman_core::example::{BodyMatch, SavedExample, push_example};

use crate::app::AppState;
use crate::message::{CompareSource, ExampleMockField, Message, ResponseMsg, ResponseTab};
use crate::state::comparison::{Comparison, compute};
use crate::state::tabs::RequestTabState;

const CURRENT: &str = "Current response";

pub(super) fn save(state: &mut AppState) {
    let tab = state.tabs.active_tab_mut();
    let Some(response) = tab.response.as_ref().filter(|r| r.error.is_none()) else {
        return;
    };
    let name = format!("{} {}", response.status, response.status_text)
        .trim()
        .to_owned();
    let saved = SavedExample::from_response(response, &name, rustman_core::time::now_millis())
        .and_then(|example| push_example(&mut tab.examples, example));
    state.status_message = Some(match saved {
        Ok(()) => {
            tab.modified = true;
            format!("Saved example \"{name}\". Save the request to keep it.")
        }
        Err(error) => format!("Example not saved: {error}"),
    });
}

/// Applies what was typed; `false` when it can't be a value of `field`.
pub(super) fn edit_mock(example: &mut SavedExample, field: ExampleMockField, text: String) -> bool {
    if field == ExampleMockField::Status {
        let status = text.parse::<u16>().ok().filter(|status| *status < 600);
        if status.is_none() && !text.is_empty() {
            return false;
        }
        example.mock.status = status;
        return true;
    }
    let mut when = example.mock.when.take().unwrap_or_default();
    if field == ExampleMockField::BodyPath {
        when.path = text;
    } else {
        when.equals = text;
    }
    example.mock.when = (when != BodyMatch::default()).then_some(when);
    true
}

pub(super) fn open(state: &mut AppState, id: &str) -> Task<Message> {
    let Some(example) = state.tabs.active_tab().examples.iter().find(|e| e.id == id) else {
        return Task::none();
    };
    let response = example.to_response();
    super::app_msg::show_response(state, response)
}

pub(super) fn compare(state: &mut AppState, source: CompareSource) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    let Some(current) = comparable_body(tab) else {
        state.status_message = Some("Only a complete text response can be compared.".to_owned());
        return Task::none();
    };
    let earlier = match source {
        CompareSource::Previous => tab
            .previous_response
            .as_ref()
            .map(|r| ("Previous response".to_owned(), r.body.clone())),
        CompareSource::Example(id) => tab
            .examples
            .iter()
            .find(|e| e.id == id)
            .map(|e| (format!("Example: {}", e.name), e.body.clone())),
    };
    let Some((label, body)) = earlier else {
        state.status_message = Some("There is nothing earlier to compare with.".to_owned());
        return Task::none();
    };
    tab.comparison = Some(Comparison::new(label, body, CURRENT.to_owned(), current));
    tab.active_response_tab = ResponseTab::Diff;
    run(tab)
}

pub(super) fn toggle_normalised(state: &mut AppState) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    if let Some(comparison) = tab.comparison.as_mut() {
        comparison.normalised = !comparison.normalised;
    }
    run(tab)
}

pub(super) fn close_comparison(tab: &mut RequestTabState) {
    tab.comparison = None;
    if tab.active_response_tab == ResponseTab::Diff {
        tab.active_response_tab = ResponseTab::Body;
    }
}

fn comparable_body(tab: &RequestTabState) -> Option<String> {
    tab.response
        .as_ref()
        .filter(|r| r.error.is_none() && !r.is_binary && !r.body_stored)
        .map(|r| r.body.clone())
}

pub(super) fn run(tab: &mut RequestTabState) -> Task<Message> {
    let Some(comparison) = tab.comparison.as_mut() else {
        return Task::none();
    };
    let generation = comparison.next_generation();
    let (left, right, normalised) = comparison.inputs();
    let tab_id = tab.id.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || compute(&left, &right, normalised))
                .await
                .unwrap_or_else(|_| Err("The comparison was interrupted.".to_owned()))
        },
        move |result| {
            Message::Response(ResponseMsg::CompareDone {
                tab_id: tab_id.clone(),
                generation,
                result,
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mock_fields_of_an_example_are_kept_only_when_filled_in() {
        let mut example = SavedExample::from_parts("a", 200, "OK", &[], "", 0).unwrap();
        let mut edit = |field, text: &str| edit_mock(&mut example, field, text.to_owned());
        assert!(edit(ExampleMockField::BodyPath, "$.type"));
        assert!(edit(ExampleMockField::BodyValue, "admin"));
        assert!(edit(ExampleMockField::Status, "503"));
        assert!(!edit(ExampleMockField::Status, "503x"));
        assert!(!edit(ExampleMockField::Status, "999"));
        assert_eq!(example.mock.status, Some(503));
        assert_eq!(example.mock.when.as_ref().unwrap().path, "$.type");
        for field in [
            ExampleMockField::BodyPath,
            ExampleMockField::BodyValue,
            ExampleMockField::Status,
        ] {
            assert!(edit_mock(&mut example, field, String::new()));
        }
        assert!(example.mock.is_default());
    }
    use crate::message::RequestMsg;
    use crate::test_support::{TempDir, complete};

    fn response(body: &str) -> crate::domain::response::HttpResponse {
        crate::domain::response::HttpResponse {
            status: 200,
            status_text: "OK".into(),
            body: body.into(),
            body_size: body.len(),
            ..Default::default()
        }
    }

    fn state_with_response(body: &str) -> (AppState, TempDir) {
        let dir = TempDir::new("examples");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state
            .tabs
            .active_tab_mut()
            .set_response(response(body), 30_000);
        (state, dir)
    }

    fn update(state: &mut AppState, message: Message) {
        let task = crate::app::update::update(state, message);
        complete(state, task);
    }

    fn diff_of(state: &AppState) -> rustman_core::diff::Diff {
        state
            .tabs
            .active_tab()
            .comparison
            .as_ref()
            .unwrap()
            .result
            .clone()
            .unwrap()
            .unwrap()
    }

    #[test]
    fn saving_keeps_the_response_without_cookies_and_marks_the_tab_modified() {
        let dir = TempDir::new("examples");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut live = response(r#"{"token":"abc"}"#);
        live.headers.insert("Set-Cookie".into(), "sid=1".into());
        live.headers
            .insert("Content-Type".into(), "application/json".into());
        state.tabs.active_tab_mut().set_response(live, 30_000);
        update(&mut state, Message::Response(ResponseMsg::SaveExample));
        let tab = state.tabs.active_tab();
        assert!(tab.modified);
        assert_eq!(tab.examples.len(), 1);
        let stored = serde_json::to_string(&tab.examples).unwrap();
        assert!(
            !stored.contains("sid=1") && !stored.contains("abc"),
            "{stored}"
        );
        assert_eq!(tab.examples[0].name, "200 OK");
    }

    #[test]
    fn the_twenty_first_example_is_refused_with_a_message() {
        let (mut state, _dir) = state_with_response("{}");
        for _ in 0..21 {
            update(&mut state, Message::Response(ResponseMsg::SaveExample));
        }
        assert_eq!(state.tabs.active_tab().examples.len(), 20);
        assert!(
            state
                .status_message
                .as_deref()
                .unwrap()
                .contains("at most 20")
        );
    }

    #[test]
    fn rename_and_delete_change_the_examples_of_the_tab() {
        let (mut state, _dir) = state_with_response("{}");
        update(&mut state, Message::Response(ResponseMsg::SaveExample));
        let id = state.tabs.active_tab().examples[0].id.clone();
        update(
            &mut state,
            Message::Request(RequestMsg::ExampleRename {
                id: id.clone(),
                name: "Happy".into(),
            }),
        );
        assert_eq!(state.tabs.active_tab().examples[0].name, "Happy");
        update(&mut state, Message::Request(RequestMsg::ExampleDelete(id)));
        assert!(state.tabs.active_tab().examples.is_empty());
    }

    #[test]
    fn a_changed_answer_shows_exactly_the_changed_lines_against_an_example() {
        let (mut state, _dir) = state_with_response("{\n  \"a\": 1,\n  \"b\": 2\n}");
        update(&mut state, Message::Response(ResponseMsg::SaveExample));
        let id = state.tabs.active_tab().examples[0].id.clone();
        state
            .tabs
            .active_tab_mut()
            .set_response(response("{\n  \"a\": 1,\n  \"b\": 3\n}"), 30_000);
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareStart(CompareSource::Example(id))),
        );
        assert_eq!(
            state.tabs.active_tab().active_response_tab,
            ResponseTab::Diff
        );
        let diff = diff_of(&state);
        assert_eq!((diff.added, diff.removed), (1, 1));
        let inserted = diff
            .lines
            .iter()
            .find(|l| l.change == rustman_core::diff::Change::Insert)
            .unwrap();
        assert_eq!(inserted.text, "  \"b\": 3");
    }

    #[test]
    fn key_order_only_differs_until_the_json_toggle_is_on() {
        let (mut state, _dir) = state_with_response(r#"{"a":1,"b":2}"#);
        state
            .tabs
            .active_tab_mut()
            .set_response(response(r#"{"b":2,"a":1}"#), 30_000);
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareStart(CompareSource::Previous)),
        );
        assert!(!diff_of(&state).is_identical());
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareToggleNormalised),
        );
        assert!(diff_of(&state).is_identical());
    }

    #[test]
    fn a_stale_result_is_dropped_and_closing_leaves_the_diff_tab() {
        let (mut state, _dir) = state_with_response("a");
        state
            .tabs
            .active_tab_mut()
            .set_response(response("b"), 30_000);
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareStart(CompareSource::Previous)),
        );
        let tab_id = state.tabs.active_tab().id.clone();
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareDone {
                tab_id,
                generation: 99,
                result: Err("stale".into()),
            }),
        );
        assert!(diff_of(&state).added == 1);
        update(&mut state, Message::Response(ResponseMsg::CompareClose));
        let tab = state.tabs.active_tab();
        assert!(tab.comparison.is_none());
        assert_eq!(tab.active_response_tab, ResponseTab::Body);
    }

    #[test]
    fn with_nothing_earlier_there_is_no_comparison() {
        let (mut state, _dir) = state_with_response("a");
        update(
            &mut state,
            Message::Response(ResponseMsg::CompareStart(CompareSource::Previous)),
        );
        assert!(state.tabs.active_tab().comparison.is_none());
    }

    #[test]
    fn opening_an_example_shows_it_as_the_response_and_keeps_the_live_one_to_compare() {
        let (mut state, _dir) = state_with_response("saved");
        update(&mut state, Message::Response(ResponseMsg::SaveExample));
        let id = state.tabs.active_tab().examples[0].id.clone();
        state
            .tabs
            .active_tab_mut()
            .set_response(response("live"), 30_000);
        update(&mut state, Message::Request(RequestMsg::ExampleOpen(id)));
        let tab = state.tabs.active_tab();
        assert_eq!(tab.response.as_ref().unwrap().body, "saved");
        assert_eq!(tab.previous_response.as_ref().unwrap().body, "live");
    }
}
