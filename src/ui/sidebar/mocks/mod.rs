//! Mocks: one row per collection to start and stop its mock, its settings,
//! and the calls the running ones answered.

use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, hover, row, text, text_input};
use iced::{Alignment, Background, Element, Length, Padding};
use rustman_core::mock::Mock;

use crate::app::AppState;
use crate::domain::collection::Collection;
use crate::message::{Message, MocksMsg, SidebarMsg};
use crate::state::mocks::{BASE_URL_VARIABLE, Hit, MockField, MockForm};
use crate::ui::components::button::{Size, Variant, button, button_with_icon};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::{self, Align, Entry, Item};
use crate::ui::components::{field, hairline, scroll, status_dot, tooltip};
use crate::ui::icons;
use crate::ui::settings::switch;
use crate::ui::sidebar::collections::METHOD_COLUMN;
use crate::ui::theme::{
    HAIRLINE, ICON_LG, ICON_SM, LINE_MD, LINE_SM, MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, SPACE_XL,
    SPACE_XS, TAB_STRIP_HEIGHT, TEXT_CAPTION, TEXT_LG, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM,
    line,
};

const INSET: f32 = SPACE_MD + ICON_LG + SPACE_XS;
const LABEL_WIDTH: f32 = 72.0;
const MS_WIDTH: f32 = 56.0;
const MENU_WIDTH: f32 = 200.0;

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    if state.collections.is_empty() {
        return column![title_bar(t, "Mocks", None), hairline(t), empty_state(t)]
            .height(Length::Fill)
            .into();
    }
    let rows = state.collections.iter().map(|c| mock_rows(state, t, c));
    let list = scroll::vertical(t, column(rows).padding([SPACE_XS, 0.0])).height(Length::Fill);
    let mut panel = column![title_bar(t, "Mocks", None), hairline(t), list].height(Length::Fill);
    if !state.mock_panel.running.is_empty() || !state.mock_panel.hits.is_empty() {
        let clear = button(t, "Clear", Variant::Ghost, Size::Compact).on_press_maybe(
            (!state.mock_panel.hits.is_empty()).then_some(Message::Mocks(MocksMsg::HitsCleared)),
        );
        panel = panel
            .push(hairline(t))
            .push(title_bar(t, "Calls", Some(clear.into())))
            .push(hairline(t))
            .push(calls(state, t));
    }
    panel.into()
}

fn title_bar<'a>(
    t: &'static Tokens,
    title: &'static str,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        row![
            text(title)
                .size(TEXT_LG)
                .font(UI_FONT_MEDIUM)
                .color(t.text)
                .width(Length::Fill),
        ]
        .push(action)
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

fn mock_rows<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    collection: &'a Collection,
) -> Element<'a, Message> {
    let id = collection.id.as_str();
    let panel = &state.mock_panel;
    let form = panel.form.as_ref().filter(|form| form.collection_id == id);
    let mock = state.mocks.iter().find(|mock| mock.collection_id == id);
    let mut rows = column![mock_row(state, t, collection, form.is_some())];
    if let Some(error) = panel.errors.get(id) {
        rows = rows.push(
            container(
                text(error.as_str())
                    .size(TEXT_CAPTION)
                    .line_height(line(LINE_SM))
                    .color(t.status.error),
            )
            .padding(Padding {
                left: INSET,
                right: SPACE_MD,
                bottom: SPACE_XS,
                ..Padding::ZERO
            }),
        );
    }
    rows.push(form.map(|form| settings(state, t, id, mock, form)))
        .into()
}

fn mock_row<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    collection: &'a Collection,
    is_open: bool,
) -> Element<'a, Message> {
    let id = collection.id.clone();
    let running = state.mock_panel.running.get(&id);
    let chevron = if is_open {
        icons::chevron_down()
    } else {
        icons::chevron_right()
    };
    let port = running.map(|running| match running.port {
        Some(port) => text(format!(":{port}")).font(MONO).color(t.status.success),
        None => text("Starting…").color(t.text_muted),
    });
    let name = row![
        container(chevron.size(ICON_SM).color(t.text_muted))
            .center_x(ICON_LG)
            .center_y(ICON_LG),
        text(collection.name.as_str())
            .size(TEXT_MD)
            .color(t.text)
            .width(Length::Fill)
            .wrapping(Wrapping::None),
    ]
    .push(port.map(|port| port.size(TEXT_CAPTION)))
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    let open = flat_row(t, name)
        .on_press(Message::Mocks(MocksMsg::SettingsToggled(id.clone())))
        .padding(Padding {
            left: SPACE_MD,
            right: SPACE_XS,
            ..Padding::ZERO
        });
    let switch = if running.is_some() {
        button(t, "Stop", Variant::Ghost, Size::Compact)
            .on_press(Message::Mocks(MocksMsg::Stopped(id)))
    } else {
        button(t, "Start", Variant::Secondary, Size::Compact)
            .on_press(Message::Mocks(MocksMsg::Started(id)))
    };
    row![open, switch]
        .align_y(Alignment::Center)
        .padding(Padding {
            right: SPACE_MD,
            ..Padding::ZERO
        })
        .into()
}

fn flat_row<'a>(
    t: &'static Tokens,
    content: impl Into<Element<'a, Message>>,
) -> iced::widget::Button<'a, Message> {
    iced::widget::button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .style(move |_, status| {
            use iced::widget::button::Status;
            iced::widget::button::Style {
                background: matches!(status, Status::Hovered | Status::Pressed)
                    .then_some(Background::Color(t.hover)),
                text_color: t.text,
                ..Default::default()
            }
        })
}

fn settings<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    id: &'a str,
    mock: Option<&'a Mock>,
    form: &'a MockForm,
) -> Element<'a, Message> {
    let is_running = state.mock_panel.is_running(id);
    let has_url = state.mock_panel.port_of(id, mock).is_some();
    let is_cors = mock.is_none_or(|mock| mock.options.cors);
    let from_spec = mock.is_none_or(|mock| mock.options.use_spec);
    let is_validated = mock.is_some_and(|mock| mock.options.validate);
    let spec = state.spec_of(id).is_some();
    let is_automatic = mock.is_some_and(|mock| mock.auto_start);
    let delay = row![
        input(
            t,
            "0",
            &form.min_ms,
            MockField::MinMs,
            MS_WIDTH.into(),
            true
        ),
        text("to").size(TEXT_SM).color(t.text_muted),
        input(
            t,
            "0",
            &form.max_ms,
            MockField::MaxMs,
            MS_WIDTH.into(),
            true
        ),
        text("ms").size(TEXT_SM).color(t.text_muted),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    let toggle = |label, on, msg| {
        row![
            text(label).size(TEXT_SM).color(t.text).width(Length::Fill),
            switch(t, on, Message::Mocks(msg)),
        ]
        .align_y(Alignment::Center)
    };
    let copy = button_with_icon(t, icons::copy(), "Copy URL", Variant::Ghost, Size::Compact)
        .on_press_maybe(has_url.then(|| Message::Mocks(MocksMsg::BaseUrlCopied(id.to_owned()))));
    column![
        labelled(
            t,
            "Port",
            input(
                t,
                "Any free port",
                &form.port,
                MockField::Port,
                Length::Fill,
                !is_running
            )
        ),
        labelled(
            t,
            "Base path",
            input(
                t,
                "/v1",
                &form.base_path,
                MockField::BasePath,
                Length::Fill,
                true
            )
        ),
        labelled(t, "Delay", delay),
        toggle(
            "Allow calls from web pages",
            is_cors,
            MocksMsg::CorsToggled(id.to_owned())
        ),
        toggle(
            "Start with Rustman",
            is_automatic,
            MocksMsg::AutoStartToggled(id.to_owned())
        ),
    ]
    .push(spec.then(|| {
        toggle(
            "Answer the rest from the API spec",
            from_spec,
            MocksMsg::SpecToggled(id.to_owned()),
        )
    }))
    .push(spec.then(|| {
        toggle(
            "Refuse calls the API spec doesn't allow",
            is_validated,
            MocksMsg::ValidationToggled(id.to_owned()),
        )
    }))
    .push(row![copy, save_url(state, t, id, has_url)].spacing(SPACE_XS))
    .push((!has_url).then(|| {
        text("Start the mock or set a port to get its URL.")
            .size(TEXT_CAPTION)
            .color(t.text_muted)
    }))
    .spacing(SPACE_MD)
    .padding(Padding {
        left: INSET,
        right: SPACE_MD,
        top: SPACE_XS,
        bottom: SPACE_LG,
    })
    .into()
}

fn labelled<'a>(
    t: &'static Tokens,
    label: &'static str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(TEXT_SM)
            .color(t.text_muted)
            .width(LABEL_WIDTH),
        control.into(),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn input<'a>(
    t: &'static Tokens,
    placeholder: &'static str,
    value: &'a str,
    field: MockField,
    width: Length,
    is_editable: bool,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .on_input_maybe(
            is_editable.then_some(move |text| Message::Mocks(MocksMsg::FieldEdited(field, text))),
        )
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(width)
        .style(move |_: &iced::Theme, s| field::field(t, s))
        .into()
}

/// Puts the mock's URL into an environment picked from a menu.
fn save_url<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    id: &str,
    has_url: bool,
) -> Element<'a, Message> {
    let menu_id = format!("mock-env:{id}");
    let is_open = state.sidebar.context_menu.as_deref() == Some(menu_id.as_str());
    let can_save = has_url && !state.environments.is_empty();
    let trigger = button_with_icon(
        t,
        icons::environments(),
        "Save as variable",
        Variant::Ghost,
        Size::Compact,
    )
    .on_press_maybe(can_save.then_some(Message::Sidebar(SidebarMsg::ContextMenuOpened(menu_id))));
    let panel = (is_open && can_save).then(|| {
        let entries: Vec<Entry<'a, Message>> = state
            .environments
            .iter()
            .map(|env| {
                Item::new(
                    env.name.clone(),
                    Message::Mocks(MocksMsg::BaseUrlSaved {
                        collection_id: id.to_owned(),
                        env_id: env.id.clone(),
                    }),
                )
                .into()
            })
            .collect();
        menu::panel(t, entries, MENU_WIDTH)
    });
    let tip = format!("Set {{{{{BASE_URL_VARIABLE}}}}} in an environment");
    menu::popover(
        tooltip::tooltip(t, trigger, tip, None),
        panel,
        Align::End,
        Message::Sidebar(SidebarMsg::ContextMenuClosed),
    )
}

fn calls<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    if state.mock_panel.hits.is_empty() {
        return container(
            text("Calls to a running mock are listed here.")
                .size(TEXT_SM)
                .color(t.text_muted),
        )
        .padding([SPACE_MD, SPACE_LG])
        .height(Length::Fill)
        .into();
    }
    let rows = state.mock_panel.hits.iter().map(|hit| call_row(t, hit));
    scroll::vertical(t, column(rows).padding([SPACE_XS, 0.0]))
        .height(Length::Fill)
        .into()
}

fn call_row<'a>(t: &'static Tokens, hit: &'a Hit) -> Element<'a, Message> {
    let content = row![
        status_dot::method_badge(t, &hit.method, *METHOD_COLUMN),
        container(
            text(hit.path.as_str())
                .size(TEXT_SM)
                .font(MONO)
                .color(t.text)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        Space::new().width(SPACE_MD),
        text(hit.status.to_string())
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(t.status_color(hit.status)),
    ]
    .align_y(Alignment::Center);
    let open = flat_row(t, content)
        .on_press_maybe(
            hit.request_id
                .clone()
                .map(|id| Message::Mocks(MocksMsg::HitOpened(id))),
        )
        .padding([0.0, SPACE_MD]);
    let outcome = if hit.is_unknown() {
        "no request matches"
    } else if hit.request_id.is_some() {
        "click to open the request"
    } else {
        "answered by the mock or its API spec"
    };
    let summary = format!(
        "{} {}: {} in {} ms, {outcome}",
        hit.method, hit.path, hit.status, hit.ms
    );
    let base = tooltip::tooltip(t, open, summary, None);
    if !hit.is_unknown() {
        return base;
    }
    let create = icon_button(t, icons::file_plus(), IconSize::Small)
        .on_press(Message::Mocks(MocksMsg::RequestFromHit(hit.id)));
    let action = container(tooltip::tooltip(
        t,
        create,
        "Create request and example",
        None,
    ))
    .width(Length::Fill)
    .height(ROW_HEIGHT)
    .align_x(Alignment::End)
    .align_y(Alignment::Center)
    .padding(Padding {
        right: SPACE_XS,
        ..Padding::ZERO
    });
    hover(base, action)
}

fn empty_state(t: &'static Tokens) -> Element<'static, Message> {
    let new = button_with_icon(
        t,
        icons::folder_plus(),
        "New collection",
        Variant::Secondary,
        Size::Regular,
    )
    .on_press(Message::Sidebar(SidebarMsg::NewCollection));
    container(
        column![
            text("Nothing to mock yet")
                .size(TEXT_MD)
                .line_height(line(LINE_MD))
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            text("A mock answers calls on this computer with the examples saved in a collection.")
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.text_muted),
            Space::new().height(SPACE_XS),
            new,
        ]
        .spacing(SPACE_XS),
    )
    .padding([SPACE_XL, SPACE_LG])
    .into()
}
