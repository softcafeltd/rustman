use iced::widget::{Space, column, container, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use rustman_core::capture::CaptureKind;

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, RulesMsg};
use crate::state::capture::{CaptureField, CaptureMenu, Shell};
use crate::ui::components::button::{Size, Variant, button, button_with_icon};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::{self, Align, Entry, Item};
use crate::ui::components::tab_bar::{Tab, TabBar};
use crate::ui::components::{field, hairline, tooltip};
use crate::ui::icons;
use crate::ui::theme::{
    HAIRLINE, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TAB_STRIP_HEIGHT, TEXT_LG, TEXT_SM, Tokens,
    UI_FONT_MEDIUM,
};

const PORT_WIDTH: f32 = 72.0;
const SEARCH_WIDTH: f32 = 280.0;
const SHELL_MENU_WIDTH: f32 = 180.0;

fn send(msg: CaptureMsg) -> Message {
    Message::Capture(msg)
}

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    column![controls(state, t), hairline(t), filters(state, t)].into()
}

fn controls<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let panel = &state.capture;
    let is_stopping = panel
        .running
        .as_ref()
        .is_some_and(|running| running.cancel.is_cancelled());
    let switch = match &panel.running {
        None => {
            button(t, "Start", Variant::Primary, Size::Compact).on_press(send(CaptureMsg::Started))
        }
        Some(_) => button(t, "Stop", Variant::Secondary, Size::Compact)
            .on_press_maybe((!is_stopping).then(|| send(CaptureMsg::Stopped))),
    };
    let address: Element<'a, Message> = match (&panel.running, panel.port()) {
        (None, _) => row![
            text("Port").size(TEXT_SM).color(t.text_muted),
            text_input("Any", &panel.settings.port)
                .on_input(|text| send(CaptureMsg::FieldEdited(CaptureField::Port, text)))
                .on_submit(send(CaptureMsg::Started))
                .size(TEXT_SM)
                .padding([SPACE_XS, SPACE_MD])
                .width(PORT_WIDTH)
                .style(move |_: &iced::Theme, s| field::field(t, s)),
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center)
        .into(),
        (Some(_), _) if is_stopping => text("Stopping…").size(TEXT_SM).color(t.text_muted).into(),
        (Some(_), None) => text("Starting…").size(TEXT_SM).color(t.text_muted).into(),
        (Some(_), Some(port)) => text(format!("http://127.0.0.1:{port}"))
            .size(TEXT_SM)
            .font(MONO)
            .color(t.status.success)
            .into(),
    };
    let hosts =
        button(t, "Hosts", Variant::Ghost, Size::Compact).on_press(send(CaptureMsg::HostsToggled));
    let enabled = panel.rules.iter().filter(|rule| rule.enabled).count();
    let rules_label = match enabled {
        0 => "Rules".to_owned(),
        count => format!("Rules ({count})"),
    };
    let rules = button(t, rules_label, Variant::Ghost, Size::Compact)
        .on_press(send(CaptureMsg::Rules(RulesMsg::Toggled)));
    let has_captures = !panel.buffer.is_empty();
    let export_label = match panel.selected.len() {
        0 => "Export as HAR".to_owned(),
        count => format!("Export {count} as HAR"),
    };
    let export = button(t, export_label, Variant::Ghost, Size::Compact)
        .on_press_maybe(has_captures.then(|| send(CaptureMsg::ExportAsked)));
    let clear = button(t, "Clear", Variant::Ghost, Size::Compact)
        .on_press_maybe(has_captures.then(|| send(CaptureMsg::Cleared)));
    let close = icon_button(t, icons::close(), IconSize::Medium).on_press(send(CaptureMsg::Closed));
    container(
        row![
            text("Capture")
                .size(TEXT_LG)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            switch,
            address,
            Space::new().width(Length::Fill),
            proxy_settings(state, t),
            tooltip::tooltip(t, hosts, "Which hosts are recorded and decrypted", None),
            tooltip::tooltip(t, rules, "What the proxy changes in calls", None),
            export,
            clear,
            tooltip::tooltip(t, close, "Back to the request", Some("Esc".to_owned())),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    )
    .height(TAB_STRIP_HEIGHT - HAIRLINE)
    .padding(Padding {
        left: SPACE_LG,
        right: SPACE_MD,
        ..Padding::ZERO
    })
    .align_y(Alignment::Center)
    .into()
}

fn proxy_settings<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let panel = &state.capture;
    let is_open = panel.menu == Some(CaptureMenu::ProxySettings);
    let trigger = button_with_icon(
        t,
        icons::copy(),
        "Copy proxy settings",
        Variant::Ghost,
        Size::Compact,
    )
    .on_press_maybe(panel.port().map(|_| send(CaptureMsg::ProxySettingsListed)));
    let shells = is_open.then(|| {
        let entries: Vec<Entry<'a, Message>> = Shell::ALL
            .into_iter()
            .map(|shell| {
                Item::new(shell.label(), send(CaptureMsg::ProxySettingsCopied(shell))).into()
            })
            .collect();
        menu::panel(t, entries, SHELL_MENU_WIDTH)
    });
    menu::popover(trigger, shells, Align::End, send(CaptureMsg::MenuClosed))
}

fn filters<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let panel = &state.capture;
    let tab = |label, kind| {
        Tab::new(label, send(CaptureMsg::KindSelected(kind))).active(panel.search.kind == kind)
    };
    let search = text_input("Search method, URL, status or type", &panel.search.text)
        .on_input(|text| send(CaptureMsg::SearchEdited(text)))
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(SEARCH_WIDTH)
        .style(move |_: &iced::Theme, s| field::field(t, s));
    let (listed, all) = (panel.listed.len(), panel.buffer.len());
    let count = if listed == all {
        format!("{all} captured")
    } else {
        format!("{listed} of {all}")
    };
    TabBar::new(t)
        .tab(tab("All", CaptureKind::All))
        .tab(tab("JSON", CaptureKind::Json))
        .tab(tab("Errors", CaptureKind::Errors))
        .trailing(
            row![text(count).size(TEXT_SM).color(t.text_muted), search,]
                .spacing(SPACE_MD)
                .align_y(Alignment::Center),
        )
        .into()
}
