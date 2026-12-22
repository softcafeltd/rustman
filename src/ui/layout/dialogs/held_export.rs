use iced::Element;
use iced::widget::Space;

use super::{Dialog, MEDIUM, cancel, danger, paragraph, title};
use crate::app::AppState;
use crate::message::{ImportMsg, Message};

pub(in crate::ui::layout) fn held_export_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(held) = &state.pending_export else {
        return Space::new().into();
    };
    let cancelled = Message::Import(ImportMsg::HeldExportCancelled);
    Dialog {
        width: MEDIUM,
        title: title(t, "This export still contains secrets"),
        subtitle: None,
        body: paragraph(
            t,
            format!(
                "{} holds the value of {}, for example in a URL, a param or a body. Replace it there with a {{{{variable}}}} to keep it out of the file.",
                held.file_name,
                held.names.join(", ")
            ),
        ),
        footer: vec![
            cancel(t, "Cancel", cancelled.clone()),
            danger(
                t,
                "Export anyway",
                Message::Import(ImportMsg::HeldExportConfirmed),
            ),
        ],
        dismiss: cancelled,
    }
    .view(t)
}
