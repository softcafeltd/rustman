use iced::Task;
use iced::widget::text_editor::{Action, Content, Edit, Motion};
use rustman_core::script_snippets::SNIPPETS;

use crate::app::AppState;
use crate::message::{HelpOrigin, Message, RequestMsg, ScriptHelpMsg};

pub(super) fn handle(state: &mut AppState, msg: ScriptHelpMsg) -> Task<Message> {
    match msg {
        ScriptHelpMsg::Opened(origin) => {
            state.sidebar.script_help = Some(origin);
            Task::none()
        }
        ScriptHelpMsg::Closed => {
            state.sidebar.script_help = None;
            Task::none()
        }
        ScriptHelpMsg::Insert {
            snippet,
            post_response,
        } => insert(state, snippet, post_response),
    }
}

fn appended(existing: &str, code: &str) -> String {
    if existing.trim().is_empty() {
        code.to_owned()
    } else {
        format!("{}\n\n{code}", existing.trim_end())
    }
}

fn append_to_content(content: &mut Content, code: &str) {
    let text = appended(&content.text(), code);
    *content = Content::with_text(&text);
    content.perform(Action::Move(Motion::DocumentEnd));
    content.perform(Action::Edit(Edit::Enter));
}

fn insert(state: &mut AppState, snippet: usize, post_response: bool) -> Task<Message> {
    let Some(snippet) = SNIPPETS.get(snippet) else {
        return Task::none();
    };
    let Some(origin) = state.sidebar.script_help.take() else {
        return Task::none();
    };
    match origin {
        HelpOrigin::ScriptsDialog => {
            if let Some(dialog) = state.sidebar.scripts_dialog.as_mut() {
                let content = if post_response {
                    &mut dialog.test
                } else {
                    &mut dialog.pre_request
                };
                append_to_content(content, snippet.code);
            }
            Task::none()
        }
        HelpOrigin::RequestTab => {
            let tab = state.tabs.active_tab_mut();
            tab.modified = true;
            if post_response {
                let text = appended(&tab.test_editor.content(), snippet.code);
                tab.test_editor
                    .reset(&text)
                    .map(|m| Message::Request(RequestMsg::TestScriptEdited(m)))
            } else {
                let text = appended(&tab.pre_request_editor.content(), snippet.code);
                tab.pre_request_editor
                    .reset(&text)
                    .map(|m| Message::Request(RequestMsg::PreRequestScriptEdited(m)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text_editor::{Action, Edit};

    use super::*;
    use crate::message::{ScriptsDialogMsg, SidebarMsg};
    use crate::state::sidebar::AuthTarget;

    fn send(state: &mut AppState, msg: ScriptHelpMsg) {
        let _ = crate::app::update::update(state, Message::Sidebar(SidebarMsg::ScriptHelp(msg)));
    }

    fn snippet_index(title: &str) -> usize {
        SNIPPETS.iter().position(|s| s.title == title).unwrap()
    }

    fn state() -> (AppState, crate::test_support::TempDir) {
        let dir = crate::test_support::TempDir::new("script-help");
        (crate::app::boot::load(dir.path().to_path_buf()), dir)
    }

    #[test]
    fn a_snippet_is_appended_to_the_chosen_request_editor() {
        let (mut state, _dir) = state();
        state.tabs.active_tab_mut().modified = false;
        state.tabs.active_tab_mut().active_request_tab = crate::message::RequestTab::Scripts;
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, ScriptHelpMsg::Opened(HelpOrigin::RequestTab));
        assert!(state.modal_open());
        std::hint::black_box(crate::ui::layout::view(&state));

        let uuid = snippet_index("Generate a UUID");
        send(
            &mut state,
            ScriptHelpMsg::Insert {
                snippet: uuid,
                post_response: false,
            },
        );

        let tab = state.tabs.active_tab();
        assert!(tab.pre_request_editor.content().contains("uuidv4()"));
        assert!(tab.test_editor.content().trim().is_empty());
        assert!(tab.modified);
        assert!(
            state.sidebar.script_help.is_none(),
            "the dialog closes after an insert"
        );

        send(&mut state, ScriptHelpMsg::Opened(HelpOrigin::RequestTab));
        let status = snippet_index("Check the status code");
        send(
            &mut state,
            ScriptHelpMsg::Insert {
                snippet: status,
                post_response: true,
            },
        );
        assert!(
            state
                .tabs
                .active_tab()
                .test_editor
                .content()
                .contains("have.status(200)")
        );
    }

    #[test]
    fn a_second_snippet_follows_the_first_after_a_blank_line() {
        assert_eq!(appended("a();\n", "b();"), "a();\n\nb();");
        assert_eq!(appended("  \n", "b();"), "b();");
    }

    #[test]
    fn help_opened_over_the_scripts_dialog_inserts_there_and_returns_to_it() {
        let (mut state, _dir) = state();
        let collection = crate::domain::collection::Collection::new("API".into());
        let id = collection.id.clone();
        state.collections.push(collection);
        let _ = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::ScriptsDialog(ScriptsDialogMsg::Opened(
                AuthTarget::Collection(id),
            ))),
        );
        let _ = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::ScriptsDialog(
                ScriptsDialogMsg::PreRequestEdited(Action::Edit(Edit::Paste(std::sync::Arc::new(
                    "first();".to_owned(),
                )))),
            )),
        );

        send(&mut state, ScriptHelpMsg::Opened(HelpOrigin::ScriptsDialog));
        std::hint::black_box(crate::ui::layout::view(&state));
        let now = snippet_index("Current date and time");
        send(
            &mut state,
            ScriptHelpMsg::Insert {
                snippet: now,
                post_response: false,
            },
        );

        let dialog = state
            .sidebar
            .scripts_dialog
            .as_ref()
            .expect("the Scripts dialog is still open");
        let text = dialog.pre_request.text();
        assert!(text.starts_with("first();"), "{text}");
        assert!(text.contains("toISOString()"), "{text}");
        assert!(dialog.test.text().trim().is_empty());
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn closing_help_and_a_bad_index_change_nothing() {
        let (mut state, _dir) = state();
        send(&mut state, ScriptHelpMsg::Opened(HelpOrigin::RequestTab));
        send(
            &mut state,
            ScriptHelpMsg::Insert {
                snippet: usize::MAX,
                post_response: false,
            },
        );
        assert!(
            state
                .tabs
                .active_tab()
                .pre_request_editor
                .content()
                .trim()
                .is_empty()
        );
        send(&mut state, ScriptHelpMsg::Closed);
        assert!(state.sidebar.script_help.is_none());
    }
}
