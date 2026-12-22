use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Length};
use rustman_core::capture::Capture;
use rustman_core::text::human_size;

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, RulesMsg};
use crate::state::capture::{CaptureMenu, CaptureUse, ReadableCapture, Side};
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::{self, Align, Entry, Item};
use crate::ui::components::tab_bar::{Tab, TabBar};
use crate::ui::components::{hairline, scroll, tooltip};
use crate::ui::icons;
use crate::ui::response::sent;
use crate::ui::theme::{LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_SM, Tokens, line};

const EXAMPLE_MENU_WIDTH: f32 = 320.0;

fn send(msg: CaptureMsg) -> Message {
    Message::Capture(msg)
}

pub fn view<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    shown: &'a ReadableCapture,
) -> Element<'a, Message> {
    let capture = &*shown.capture;
    let head = container(
        column![summary(t, capture)].push((!capture.tunnel).then(|| actions(state, t, capture))),
    )
    .padding([SPACE_MD, SPACE_LG]);
    let page = column![head, hairline(t)];
    if capture.tunnel {
        return page.push(tunnel(t, capture)).height(Length::Fill).into();
    }
    page.push(sides(state, t, shown))
        .push(message(state, t, shown))
        .height(Length::Fill)
        .into()
}

fn summary<'a>(t: &'static Tokens, capture: &'a Capture) -> Element<'a, Message> {
    let close =
        icon_button(t, icons::close(), IconSize::Small).on_press(send(CaptureMsg::DetailClosed));
    let line_of = |content: String, color| {
        text(content)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(color)
    };
    let sizes = format!(
        "{} sent, {} received, {} ms",
        human_size(usize::try_from(capture.request_body.size).unwrap_or(usize::MAX)),
        human_size(usize::try_from(capture.response_body.size).unwrap_or(usize::MAX)),
        capture.timings.total_ms,
    );
    column![
        row![
            text(capture.url.as_str())
                .size(TEXT_SM)
                .font(MONO)
                .color(t.text)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            tooltip::tooltip(t, close, "Close", None),
        ]
        .spacing(SPACE_MD),
        line_of(sizes, t.text_muted),
    ]
    .push(
        capture
            .note
            .as_ref()
            .map(|note| line_of(note.clone(), t.status.warning)),
    )
    .push(
        capture
            .error
            .as_ref()
            .map(|error| line_of(error.clone(), t.status.error)),
    )
    .spacing(SPACE_XS)
    .into()
}

fn actions<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    capture: &'a Capture,
) -> Element<'a, Message> {
    let id = capture.id;
    let action = |label, variant, purpose| {
        button(t, label, variant, Size::Compact).on_press(send(CaptureMsg::Used(id, purpose)))
    };
    let is_answered = capture.finished && capture.status.is_some() && capture.error.is_none();
    let example = button(t, "Save as example", Variant::Ghost, Size::Compact)
        .on_press_maybe(is_answered.then(|| send(CaptureMsg::ExamplesListed(id))));
    let targets = match &state.capture.menu {
        Some(CaptureMenu::Examples(targets)) => {
            let entries: Vec<Entry<'a, Message>> = targets
                .iter()
                .map(|target| {
                    let purpose = CaptureUse::Example(target.clone());
                    Item::new(target.label.clone(), send(CaptureMsg::Used(id, purpose))).into()
                })
                .collect();
            Some(menu::panel(t, entries, EXAMPLE_MENU_WIDTH))
        }
        _ => None,
    };
    container(
        row![
            action("Open in tab", Variant::Secondary, CaptureUse::Tab),
            action("Replay", Variant::Ghost, CaptureUse::Replay),
            action("Save to collection", Variant::Ghost, CaptureUse::Collection),
            menu::popover(example, targets, Align::Start, send(CaptureMsg::MenuClosed)),
            button(t, "Add rule", Variant::Ghost, Size::Compact)
                .on_press(send(CaptureMsg::Rules(RulesMsg::AddedFor(id)))),
        ]
        .spacing(SPACE_XS)
        .wrap(),
    )
    .padding([SPACE_XS, 0.0])
    .into()
}

fn sides<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    shown: &'a ReadableCapture,
) -> Element<'a, Message> {
    let panel = &state.capture;
    let message = side(state, shown);
    let tab = |label, side| {
        Tab::new(label, send(CaptureMsg::SideSelected(side))).active(panel.side == side)
    };
    let credentials = message.headers.iter().any(|header| header.secret).then(|| {
        let label = if panel.credentials_shown {
            "Hide credentials"
        } else {
            "Show credentials"
        };
        button(t, label, Variant::Ghost, Size::Compact)
            .on_press(send(CaptureMsg::CredentialsToggled))
    });
    let copy = (!message.body.is_empty()).then(|| {
        tooltip::tooltip(
            t,
            icon_button(t, icons::copy(), IconSize::Small).on_press(send(CaptureMsg::BodyCopied)),
            "Copy body",
            None,
        )
    });
    TabBar::new(t)
        .tab(tab("Response", Side::Response))
        .tab(tab("Request", Side::Request))
        .trailing(
            row![]
                .push(credentials)
                .push(copy)
                .spacing(SPACE_XS)
                .align_y(Alignment::Center),
        )
        .into()
}

fn side<'a>(
    state: &AppState,
    shown: &'a ReadableCapture,
) -> &'a crate::state::capture::ReadableMessage {
    match state.capture.side {
        Side::Request => &shown.request,
        Side::Response => &shown.response,
    }
}

fn message<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    shown: &'a ReadableCapture,
) -> Element<'a, Message> {
    let message = side(state, shown);
    let note = message
        .note
        .as_deref()
        .map(|note| text(note).size(TEXT_SM).color(t.text_muted));
    let mut content = column![sent::headers(
        &message.headers,
        state.capture.credentials_shown,
        t
    )]
    .spacing(SPACE_LG);
    if !message.body.is_empty() || message.note.is_none() {
        content = content.push(sent::body(&message.body, t));
    }
    scroll::vertical(
        t,
        container(content.push(note)).padding([SPACE_MD, SPACE_LG]),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn tunnel<'a>(t: &'static Tokens, capture: &'a Capture) -> Element<'a, Message> {
    let decrypt = button(t, "Decrypt this host", Variant::Secondary, Size::Compact)
        .on_press(send(CaptureMsg::HostDecrypted(capture.host().to_owned())));
    container(
        column![
            text("This connection was passed through encrypted, so only its size is known. New connections to the host are decrypted once it is on the list and the program trusts Rustman's certificate.")
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.text_muted),
            Space::new().height(SPACE_XS),
            decrypt,
        ]
        .spacing(SPACE_XS),
    )
    .padding([SPACE_MD, SPACE_LG])
    .into()
}
