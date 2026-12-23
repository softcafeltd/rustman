use iced::Task;
use iced_code_editor::CodeEditor;
use rustman_core::script_snippets::SNIPPETS;

use crate::app::AppState;
use crate::message::{
    FlowMsg, HelpOrigin, Message, RequestMsg, ScriptHelpMsg, ScriptsDialogMsg, SettingsMsg,
    SidebarMsg,
};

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

fn append_to(editor: &mut CodeEditor, code: &str) -> Task<iced_code_editor::Message> {
    let text = appended(&editor.content(), code);
    editor.reset(&text)
}

fn insert(state: &mut AppState, snippet: usize, post_response: bool) -> Task<Message> {
    let Some(snippet) = SNIPPETS.get(snippet) else {
        return Task::none();
    };
    let Some(origin) = state.sidebar.script_help.take() else {
        return Task::none();
    };
    let code = snippet.code;
    match (origin, post_response) {
        (HelpOrigin::RequestTab, false) => {
            let tab = state.tabs.active_tab_mut();
            tab.modified = true;
            append_to(&mut tab.pre_request_editor, code)
                .map(|m| Message::Request(RequestMsg::PreRequestScriptEdited(m)))
        }
        (HelpOrigin::RequestTab, true) => {
            let tab = state.tabs.active_tab_mut();
            tab.modified = true;
            append_to(&mut tab.test_editor, code)
                .map(|m| Message::Request(RequestMsg::TestScriptEdited(m)))
        }
        (HelpOrigin::ScriptsDialog, _) => {
            let Some(dialog) = state.sidebar.scripts_dialog.as_mut() else {
                return Task::none();
            };
            let sent = |msg| Message::Sidebar(SidebarMsg::ScriptsDialog(msg));
            if post_response {
                append_to(&mut dialog.test, code)
                    .map(move |m| sent(ScriptsDialogMsg::TestEdited(m)))
            } else {
                append_to(&mut dialog.pre_request, code)
                    .map(move |m| sent(ScriptsDialogMsg::PreRequestEdited(m)))
            }
        }
        (HelpOrigin::GlobalScripts, false) => append_to(&mut state.global_pre_request_editor, code)
            .map(|m| Message::Settings(SettingsMsg::GlobalPreRequestScriptEdited(m))),
        (HelpOrigin::GlobalScripts, true) => append_to(&mut state.global_test_editor, code)
            .map(|m| Message::Settings(SettingsMsg::GlobalTestScriptEdited(m))),
        (HelpOrigin::Flow, _) => {
            let Some(editor) = state.flow_editor.as_mut() else {
                return Task::none();
            };
            let task = append_to(&mut editor.script, code);
            crate::app::update::flows::script_changed(state);
            task.map(|m| Message::Flows(FlowMsg::ScriptEdited(m)))
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{self, Key, key};
    use iced::{Event, Vector, mouse};
    use iced_code_editor::Message as EditorMessage;

    use super::*;
    use crate::message::RequestTab;
    use crate::state::flows::NodeChoice;
    use crate::state::sidebar::AuthTarget;
    use crate::test_window::TestWindow;
    use crate::ui::components::script_editor::HELP_ID;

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
                ScriptsDialogMsg::PreRequestEdited(EditorMessage::Paste("first();".to_owned())),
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
        let text = dialog.pre_request.content();
        assert!(text.starts_with("first();"), "{text}");
        assert!(text.contains("toISOString()"), "{text}");
        assert!(dialog.test.content().trim().is_empty());
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    /// The window with one script editor of `origin` on screen.
    fn showing(origin: HelpOrigin) -> (AppState, crate::test_support::TempDir) {
        let (mut state, dir) = state();
        state.tabs.active_tab_mut().revealed = true;
        let collection = crate::domain::collection::Collection::new("API".into());
        let id = collection.id.clone();
        state.collections.push(collection);
        let steps = match origin {
            HelpOrigin::RequestTab => vec![Message::Request(RequestMsg::TabSelected(
                RequestTab::Scripts,
            ))],
            HelpOrigin::ScriptsDialog => vec![Message::Sidebar(SidebarMsg::ScriptsDialog(
                ScriptsDialogMsg::Opened(AuthTarget::Collection(id)),
            ))],
            HelpOrigin::GlobalScripts => vec![Message::Settings(SettingsMsg::PageSelected(
                crate::ui::settings::Page::General,
            ))],
            HelpOrigin::Flow => vec![
                Message::Sidebar(SidebarMsg::NewFlowIn(id)),
                Message::Flows(FlowMsg::Edited(crate::message::FlowEdit::NodeAdded(
                    NodeChoice::Script,
                ))),
            ],
        };
        for step in steps {
            let _ = crate::app::update::update(&mut state, step);
        }
        (state, dir)
    }

    fn pre_request(state: &AppState, origin: HelpOrigin) -> String {
        match origin {
            HelpOrigin::RequestTab => state.tabs.active_tab().pre_request_editor.content(),
            HelpOrigin::ScriptsDialog => {
                let dialog = state.sidebar.scripts_dialog.as_ref().unwrap();
                dialog.pre_request.content()
            }
            HelpOrigin::GlobalScripts => state.global_pre_request_editor.content(),
            HelpOrigin::Flow => {
                let flow = &state.flows[0];
                let source = flow.nodes.iter().find_map(|node| match &node.kind {
                    rustman_core::flow::NodeKind::Script { source } => Some(source.clone()),
                    _ => None,
                });
                source.unwrap()
            }
        }
    }

    #[test]
    fn every_script_editor_has_help_that_inserts_into_it() {
        for origin in [
            HelpOrigin::RequestTab,
            HelpOrigin::ScriptsDialog,
            HelpOrigin::GlobalScripts,
            HelpOrigin::Flow,
        ] {
            let (mut state, _dir) = showing(origin);
            let mut window = TestWindow::new();
            window.save(&state, &format!("script_{origin:?}"));
            let help = window.bounds_of(&state, HELP_ID).unwrap().center();
            let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            for message in window.input(&state, help, &[press, release]) {
                let _ = crate::app::update::update(&mut state, message);
            }
            assert_eq!(state.sidebar.script_help, Some(origin));
            TestWindow::new().save(&state, &format!("help_{origin:?}"));

            send(
                &mut state,
                ScriptHelpMsg::Insert {
                    snippet: snippet_index("Generate a UUID"),
                    post_response: false,
                },
            );
            assert!(state.sidebar.script_help.is_none());
            assert!(
                pre_request(&state, origin).contains("uuidv4()"),
                "{origin:?}"
            );
            TestWindow::new().save(&state, &format!("inserted_{origin:?}"));
        }
    }

    fn pressed(key: Key, text: Option<&str>) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        })
    }

    #[test]
    fn a_script_in_a_dialog_is_typed_in_and_escape_still_closes_the_dialog() {
        for origin in [HelpOrigin::ScriptsDialog, HelpOrigin::GlobalScripts] {
            let (mut state, _dir) = showing(origin);
            let mut window = TestWindow::new();
            let help = window.bounds_of(&state, HELP_ID).unwrap();
            let inside = help.position() + Vector::new(-120.0, 60.0);
            let click = [
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ];
            let typed = pressed(Key::Character("x".into()), Some("x"));
            for events in [&click[..], std::slice::from_ref(&typed)] {
                for message in window.input(&state, inside, events) {
                    let _ = crate::app::update::update(&mut state, message);
                }
            }
            let lower = match &state.sidebar.scripts_dialog {
                Some(dialog) => &dialog.test,
                None => &state.global_test_editor,
            };
            assert_eq!(lower.content(), "x", "{origin:?}");

            let escape = pressed(Key::Named(key::Named::Escape), None);
            for message in window.input(&state, inside, &[escape]) {
                let _ = crate::app::update::update(&mut state, message);
            }
            assert!(!state.modal_open(), "{origin:?}");
        }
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
