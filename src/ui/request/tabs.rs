//! The request pane's tab bar, and the body-mode toolbar shown under it on
//! the Body tab.

use iced::widget::{Space, container, radio, row, text};
use iced::{Alignment, Background, Element, Length};

use rustman_core::domain::protocol::Protocol;

use crate::domain::request::BodyType;
use crate::message::{AppMsg, GrpcMsg, MenuId, Message, RequestMsg, RequestTab};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::menu::{self, Align, Entry, Item};
use crate::ui::components::tab_bar::{Tab, TabBar};
use crate::ui::theme::{SPACE_LG, SPACE_MD, SPACE_XS, TEXT_SM, Tokens};

const TABS: [(RequestTab, &str); 8] = [
    (RequestTab::Params, "Params"),
    (RequestTab::Headers, "Headers"),
    (RequestTab::Body, "Body"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Scripts, "Scripts"),
    (RequestTab::Checks, "Checks"),
    (RequestTab::Examples, "Examples"),
    (RequestTab::Settings, "Settings"),
];

const GRPC_TABS: [(RequestTab, &str); 8] = [
    (RequestTab::Grpc, "Method"),
    (RequestTab::Body, "Message"),
    (RequestTab::Headers, "Metadata"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Scripts, "Scripts"),
    (RequestTab::Checks, "Checks"),
    (RequestTab::Examples, "Examples"),
    (RequestTab::Settings, "Settings"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    None,
    FormData,
    UrlEncoded,
    Raw,
    Binary,
    GraphQl,
}

const MODES: [(Mode, &str); 6] = [
    (Mode::None, "none"),
    (Mode::FormData, "form-data"),
    (Mode::UrlEncoded, "x-www-form-urlencoded"),
    (Mode::Raw, "raw"),
    (Mode::Binary, "binary"),
    (Mode::GraphQl, "GraphQL"),
];

const RAW_LANGUAGES: [(BodyType, &str); 5] = [
    (BodyType::Text, "Text"),
    (BodyType::JavaScript, "JavaScript"),
    (BodyType::Json, "JSON"),
    (BodyType::Html, "HTML"),
    (BodyType::Xml, "XML"),
];

const RADIO_SIZE: f32 = 14.0;
const LANGUAGE_MENU_WIDTH: f32 = 180.0;

fn mode_of(kind: &BodyType) -> Mode {
    match kind {
        BodyType::None => Mode::None,
        BodyType::Multipart | BodyType::FormData => Mode::FormData,
        BodyType::UrlEncoded => Mode::UrlEncoded,
        BodyType::Binary => Mode::Binary,
        BodyType::GraphQL => Mode::GraphQl,
        BodyType::Json | BodyType::Text | BodyType::Xml | BodyType::Html | BodyType::JavaScript => {
            Mode::Raw
        }
    }
}

fn body_type_for(mode: Mode, current: &BodyType) -> BodyType {
    match mode {
        Mode::None => BodyType::None,
        Mode::FormData => BodyType::Multipart,
        Mode::UrlEncoded => BodyType::UrlEncoded,
        Mode::Binary => BodyType::Binary,
        Mode::GraphQl => BodyType::GraphQL,
        Mode::Raw if mode_of(current) == Mode::Raw => current.clone(),
        Mode::Raw => BodyType::Json,
    }
}

pub fn view<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let tabs = if tab.protocol == Protocol::Grpc {
        &GRPC_TABS
    } else {
        &TABS
    };
    let bar = tabs.iter().fold(TabBar::new(t), |bar, (kind, label)| {
        bar.tab(
            Tab::new(
                label,
                Message::Request(RequestMsg::TabSelected(kind.clone())),
            )
            .active(tab.shown_request_tab() == kind)
            .count(count(tab, kind)),
        )
    });
    match tab.shown_request_tab() {
        RequestTab::Params => bar.trailing(bulk_toggle(
            t,
            tab.params_bulk.is_some(),
            RequestMsg::ParamsBulkToggle,
        )),
        RequestTab::Headers => bar.trailing(bulk_toggle(
            t,
            tab.headers_bulk.is_some(),
            RequestMsg::HeadersBulkToggle,
        )),
        _ => bar,
    }
    .into()
}

/// The rows that will be sent, by the request's own rules: a param needs a
/// key or a value (`?=v` counts), a header needs a name.
fn count(tab: &RequestTabState, kind: &RequestTab) -> usize {
    match kind {
        RequestTab::Params => tab
            .params
            .iter()
            .filter(|p| p.enabled && !p.is_blank())
            .count(),
        RequestTab::Headers => tab
            .headers
            .iter()
            .filter(|h| h.enabled && !h.key.is_empty())
            .count(),
        RequestTab::Checks => {
            tab.checks.rules.iter().filter(|c| c.enabled).count()
                + tab.checks.extractors.iter().filter(|e| e.enabled).count()
        }
        RequestTab::Examples => tab.examples.len(),
        _ => 0,
    }
}

fn bulk_toggle(t: &Tokens, bulk: bool, msg: RequestMsg) -> Element<'_, Message> {
    let label = if bulk { "Table view" } else { "Bulk edit" };
    button(t, label, Variant::Ghost, Size::Compact)
        .on_press(Message::Request(msg))
        .into()
}

pub fn body_toolbar<'a>(
    tab: &'a RequestTabState,
    t: &'a Tokens,
    open_menu: Option<MenuId>,
) -> Element<'a, Message> {
    let selected = mode_of(&tab.body_type);
    let current = tab.body_type.clone();
    let mut modes = row![].spacing(SPACE_LG).align_y(Alignment::Center);
    for (mode, label) in MODES {
        let current = current.clone();
        modes = modes.push(
            radio(label, mode, Some(selected), move |m| {
                Message::Request(RequestMsg::BodyTypeChanged(body_type_for(m, &current)))
            })
            .size(RADIO_SIZE)
            .text_size(TEXT_SM)
            .spacing(SPACE_MD)
            .style(move |_, status| radio_style(t, status)),
        );
    }
    if selected == Mode::Raw {
        modes = modes.push(language_menu(tab, t, open_menu == Some(MenuId::BodyType)));
    }
    if tab.protocol == Protocol::Grpc {
        modes = row![];
    }
    let mut bar = row![modes, Space::new().width(Length::Fill)]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center);
    let can_send = tab
        .stream
        .as_ref()
        .is_some_and(|stream| stream.outbox.is_some());
    if can_send {
        bar = bar
            .push(
                button(t, "Send message", Variant::Secondary, Size::Compact)
                    .on_press(Message::Grpc(GrpcMsg::SendMessage)),
            )
            .push(
                button(t, "End stream", Variant::Ghost, Size::Compact)
                    .on_press(Message::Grpc(GrpcMsg::EndStream)),
            );
    }
    if tab.body_type == BodyType::Json {
        bar = bar.push(
            button(t, "Beautify", Variant::Ghost, Size::Compact)
                .on_press(Message::Request(RequestMsg::FormatBody)),
        );
    }
    container(bar)
        .padding([SPACE_XS, SPACE_MD])
        .width(Length::Fill)
        .into()
}

fn radio_style(t: &Tokens, status: radio::Status) -> radio::Style {
    let (selected, hovered) = match status {
        radio::Status::Active { is_selected } => (is_selected, false),
        radio::Status::Hovered { is_selected } => (is_selected, true),
    };
    radio::Style {
        background: Background::Color(if hovered { t.hover } else { t.canvas }),
        dot_color: t.accent,
        border_width: if selected { 1.5 } else { 1.0 },
        border_color: if selected {
            t.accent
        } else if hovered {
            t.text_muted
        } else {
            t.border_strong
        },
        text_color: Some(if selected { t.text } else { t.text_muted }),
    }
}

fn language_menu<'a>(tab: &'a RequestTabState, t: &'a Tokens, open: bool) -> Element<'a, Message> {
    let trigger = menu::trigger(
        t,
        text(raw_language_label(&tab.body_type))
            .size(TEXT_SM)
            .color(t.accent_text),
        open,
    )
    .on_press(Message::App(AppMsg::MenuToggled(MenuId::BodyType)));
    let panel = open.then(|| menu::panel(t, language_entries(tab), LANGUAGE_MENU_WIDTH));
    menu::popover(
        trigger,
        panel,
        Align::Start,
        Message::App(AppMsg::MenuDismissed),
    )
}

fn language_entries<'a>(tab: &RequestTabState) -> Vec<Entry<'a, Message>> {
    let mut entries: Vec<Entry<'a, Message>> = RAW_LANGUAGES
        .iter()
        .map(|(kind, label)| {
            Item::new(
                *label,
                Message::Request(RequestMsg::BodyTypeChanged(kind.clone())),
            )
            .checked(&tab.body_type == kind)
            .into()
        })
        .collect();
    if matches!(tab.body_type, BodyType::Json | BodyType::Text) {
        entries.push(Entry::Separator);
        entries.push(
            Item::new(
                "Indent with tabs",
                Message::Request(RequestMsg::ToggleBodyIndentStyle),
            )
            .checked(tab.body_indent_tabs)
            .into(),
        );
    }
    entries
}

fn raw_language_label(kind: &BodyType) -> &'static str {
    RAW_LANGUAGES
        .iter()
        .find(|(k, _)| k == kind)
        .map_or("Text", |(_, label)| label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_rows_that_will_be_sent() {
        let mut tab = RequestTabState::new();
        let row = |key: &str, enabled| crate::domain::request::KeyValue {
            id: key.to_owned(),
            key: key.to_owned(),
            value: String::new(),
            enabled,
            description: String::new(),
        };
        tab.params = vec![row("page", true), row("", true), row("off", false)];
        assert_eq!(count(&tab, &RequestTab::Params), 1);
        assert_eq!(count(&tab, &RequestTab::Body), 0);
    }

    #[test]
    fn the_indent_toggle_is_offered_only_for_text_bodies() {
        let mut tab = RequestTabState::new();
        tab.body_type = BodyType::Xml;
        assert_eq!(language_entries(&tab).len(), RAW_LANGUAGES.len());
        tab.body_type = BodyType::Json;
        assert_eq!(language_entries(&tab).len(), RAW_LANGUAGES.len() + 2);
        assert_eq!(raw_language_label(&BodyType::Html), "HTML");
    }

    #[test]
    fn raw_keeps_its_language_and_starts_as_json() {
        assert_eq!(body_type_for(Mode::Raw, &BodyType::Xml), BodyType::Xml);
        assert_eq!(body_type_for(Mode::Raw, &BodyType::None), BodyType::Json);
        assert_eq!(
            body_type_for(Mode::Raw, &BodyType::Multipart),
            BodyType::Json
        );
        assert_eq!(mode_of(&BodyType::FormData), Mode::FormData);
        for (mode, _) in MODES {
            assert_eq!(mode_of(&body_type_for(mode, &BodyType::Html)), mode);
        }
    }
}
