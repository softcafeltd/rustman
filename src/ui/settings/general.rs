use iced::Element;
use iced::widget::{column, container, text_input};
use rustman_core::script_snippets::Phase;

use crate::app::AppState;
use crate::message::{HelpOrigin, Message, SettingsMsg, WindowMsg};
use crate::ui::components::script_editor::{framed, script_editor};
use crate::ui::components::{Surface, field};
use crate::ui::theme::{CONTROL_MD, SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_SM, Tokens};

use super::{rows, section, setting_row, switch};

const TIMEOUT_FIELD: f32 = 120.0;
const SCRIPT_HEIGHT: f32 = 160.0;

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let timeout = text_input("30000", &state.default_timeout_text)
        .on_input(|v| Message::Settings(SettingsMsg::DefaultTimeoutChanged(v)))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(TIMEOUT_FIELD)
        .style(move |_, s| field::field_on(t, s, Surface::Raised));
    let scripts = column![
        framed(
            t,
            SCRIPT_HEIGHT,
            script_editor(
                t,
                Phase::PreRequest,
                HelpOrigin::GlobalScripts,
                &state.global_pre_request_editor,
                |m| Message::Settings(SettingsMsg::GlobalPreRequestScriptEdited(m)),
            )
        ),
        framed(
            t,
            SCRIPT_HEIGHT,
            script_editor(
                t,
                Phase::PostResponse,
                HelpOrigin::GlobalScripts,
                &state.global_test_editor,
                |m| Message::Settings(SettingsMsg::GlobalTestScriptEdited(m)),
            )
        ),
    ]
    .spacing(SPACE_LG);
    column![
        rows(
            t,
            vec![
                setting_row(
                    t,
                    "Use system title bar",
                    "Use your desktop's window frame instead of Rustman's title bar.",
                    switch(t, state.window_prefs.system_title_bar, Message::Window(WindowMsg::SystemTitleBarToggled)),
                ),
                setting_row(
                    t,
                    "Request timeout (ms)",
                    if state.timeout_overridden() {
                        "Under 1000 or not a number, so requests use 30000."
                    } else {
                        "Applied to every request. Under 1000 falls back to 30000."
                    },
                    container(timeout).height(CONTROL_MD).center_y(CONTROL_MD),
                ),
            ],
        ),
        section(
            t,
            "Global scripts",
            "Run before every request's own pre-request and post-response scripts, for setup you'd otherwise repeat.",
            scripts,
        ),
    ]
    .spacing(SPACE_2XL)
    .into()
}
