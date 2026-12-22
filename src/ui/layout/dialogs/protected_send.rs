use iced::Element;
use iced::widget::{Space, column};

use super::{Dialog, NARROW, cancel, danger, paragraph, title};
use crate::app::AppState;
use crate::message::{Message, ProtectionMsg};
use crate::state::protection::SNOOZE_MINUTES;
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::theme::SPACE_XL;

pub(in crate::ui::layout) fn protected_send_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(pending) = &state.protection.pending else {
        return Space::new().into();
    };
    let msg = Message::Protection;
    Dialog {
        width: NARROW,
        title: title(
            t,
            format!("Send {} to {}?", pending.method, pending.env_name),
        ),
        subtitle: None,
        body: column![
            paragraph(
                t,
                "This environment is protected, and the request can change its data.",
            ),
            confirmation_checkbox(
                t,
                format!("Don't ask for {SNOOZE_MINUTES} minutes"),
                pending.snooze,
                msg(ProtectionMsg::SnoozeToggled),
            ),
        ]
        .spacing(SPACE_XL)
        .into(),
        footer: vec![
            cancel(t, "Cancel", msg(ProtectionMsg::Cancelled)),
            danger(t, "Send", msg(ProtectionMsg::Confirmed)),
        ],
        dismiss: msg(ProtectionMsg::Cancelled),
    }
    .view(t)
}
