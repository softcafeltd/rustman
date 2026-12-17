//! The response header at the end of the response tab bar: colored status,
//! muted timing and size, then the body actions.

use std::sync::LazyLock;

use iced::widget::{Text, row, text};
use iced::{Alignment, Element};

use crate::domain::response::HttpResponse;
use crate::message::{CompareSource, Message, ResponseMsg};
use crate::state::response_view::ResponseView;
use crate::state::tabs::RequestTabState;
use crate::ui::components::icon_button::IconSize;
use crate::ui::components::tooltip::shortcut;
use crate::ui::components::{icon_button, status_dot, tooltip, vsep};
use crate::ui::icons;
use crate::ui::theme::{INLINE_SEPARATOR, SPACE_MD, TEXT_SM, Tokens};
use crate::ui::tree_label::Face;

/// The gap between the header's muted items: one space of its text, so
/// "2 ms · 1.4 KB" reads as the one line it was before it was split up for
/// the tooltips.
static GAP: LazyLock<f32> = LazyLock::new(|| Face::Regular.advance(' ', TEXT_SM));
const DOT: &str = "·";

/// `None` until there is a response to describe.
pub fn trailing<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let resp = tab.response.as_ref().filter(|r| r.error.is_none())?;
    let view = tab.response_view.as_ref()?;
    let filterable = tab.filter_unavailable().is_none();
    Some(
        row![
            status_dot::status_text(t, view.status.as_str(), t.status_color(resp.status)),
            meta(view, t),
            vsep(t, INLINE_SEPARATOR),
            actions(resp, filterable, tab.previous_response.is_some(), t),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into(),
    )
}

/// "2 ms · 1.4 KB · ↪ 2 redirects", muted. Only the size and the redirects
/// have more to say on hover.
fn meta<'a>(view: &'a ResponseView, t: &'a Tokens) -> Element<'a, Message> {
    fn muted<'a>(s: &'a str, t: &Tokens) -> Text<'a> {
        text(s).size(TEXT_SM).color(t.text_muted)
    }
    let with_tip = |item: Text<'a>, tip: Option<&'a str>| -> Element<'a, Message> {
        match tip {
            Some(tip) => tooltip(t, item, tip, None),
            None => item.into(),
        }
    };
    let mut line = row![with_tip(
        muted(&view.elapsed, t),
        view.elapsed_tip.as_deref()
    )]
    .spacing(*GAP)
    .align_y(Alignment::Center);
    if let Some(size) = &view.size {
        line = line
            .push(muted(DOT, t))
            .push(with_tip(muted(size, t), view.size_tip.as_deref()));
    }
    if let Some(redirects) = &view.redirects {
        line = line
            .push(muted(DOT, t))
            .push(with_tip(muted(&redirects.label, t), Some(&redirects.hops)));
    }
    line.into()
}

fn actions<'a>(
    resp: &HttpResponse,
    filterable: bool,
    has_previous: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let action = |icon, msg: Option<ResponseMsg>, label: &'static str, keys: Option<String>| {
        tooltip(
            t,
            icon_button(t, icon, IconSize::Small).on_press_maybe(msg.map(Message::Response)),
            label,
            keys,
        )
    };
    let savable = !resp.body_stored || resp.binary_data.is_some();
    let complete = !resp.is_binary && !resp.body_stored;
    row![
        action(
            icons::search(),
            Some(ResponseMsg::SearchOpen),
            "Search",
            Some(shortcut("F"))
        ),
        action(
            icons::braces(),
            filterable.then_some(ResponseMsg::FilterOpen),
            if filterable {
                "Filter with JSONPath"
            } else {
                "Only a complete JSON response can be filtered"
            },
            filterable.then(|| shortcut("J")),
        ),
        action(
            icons::file_plus(),
            complete.then_some(ResponseMsg::SaveExample),
            if complete {
                "Save as example"
            } else {
                "Only a complete text response can be saved as an example"
            },
            None,
        ),
        action(
            icons::columns(),
            (complete && has_previous)
                .then_some(ResponseMsg::CompareStart(CompareSource::Previous)),
            if has_previous {
                "Compare with the previous response"
            } else {
                "No earlier response to compare with"
            },
            None,
        ),
        action(
            icons::import(),
            savable.then_some(ResponseMsg::SaveBody),
            "Save to file",
            None
        ),
        action(
            icons::copy(),
            (!resp.is_binary).then_some(ResponseMsg::CopyBody),
            "Copy body",
            None
        ),
    ]
    .spacing(SPACE_MD)
    .into()
}
