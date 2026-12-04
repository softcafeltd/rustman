//! The response pane.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::message::{Message, RequestMsg, ResponseTab};
use crate::state::tabs::RequestTabState;
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::icons;
use crate::ui::theme::{SPACE_LG, SPACE_XS, TEXT_CAPTION, Tokens};

pub mod body;
pub mod cookies;
pub mod diff;
pub mod header;
pub mod headers;
pub mod sent;
pub mod states;
pub mod tabs;
pub mod tests;

/// The whole pane: response tabs only once there is a response to show.
pub fn pane<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    if tab.is_loading {
        return states::loading(tab, t);
    }
    if tab.response.is_none() {
        return states::empty(t);
    }
    if let Some(view) = &tab.response_view
        && let Some(failure) = &view.failure
    {
        return states::failed(tab, failure, &view.status, t);
    }
    let bar = tabs::bar(tab, t);
    let bar = match header::trailing(tab, t) {
        Some(header) => bar.trailing(header),
        None => bar,
    };
    let content = match tab.active_response_tab {
        ResponseTab::Body => body::view(tab),
        ResponseTab::Headers => headers::view(tab),
        ResponseTab::Cookies => cookies::view(tab),
        ResponseTab::Tests => tests::view(tab),
        ResponseTab::Diff => diff::view(tab),
        ResponseTab::Request => sent::view(tab, t),
    };
    match unresolved_notice(tab, t) {
        Some(notice) => column![bar, notice, content].into(),
        None => column![bar, content].into(),
    }
}

fn unresolved_notice<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    if tab.sent_unresolved.is_empty() {
        return None;
    }
    let listed = tab
        .sent_unresolved
        .iter()
        .map(|name| format!("{{{{{name}}}}}"))
        .collect::<Vec<_>>()
        .join(", ");
    let dismiss = icon_button(t, icons::close(), IconSize::Small).on_press(Message::Request(RequestMsg::UnresolvedNoticeDismissed));
    Some(
        container(
            row![
                text(format!("Sent as written, not defined: {listed}"))
                    .size(TEXT_CAPTION)
                    .color(t.status.warning),
                Space::new().width(Length::Fill),
                dismiss,
            ]
            .align_y(Alignment::Center),
        )
        .padding([SPACE_XS, SPACE_LG])
        .width(Length::Fill)
        .into(),
    )
}
