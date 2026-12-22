//! The URL row: one 36 px field holding the method menu and the URL, then
//! Send (or Cancel), the "…" menu for import and cURL export, and the
//! environment chip.

use iced::widget::{Space, column, container, row, text, text_editor};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use crate::domain::environment::AppEnvironment;
use crate::domain::request::HttpMethod;
use crate::message::{AppMsg, LiveMsg, MenuId, Message, RequestMsg, SidebarMsg, SidebarPanel};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::hover_box::focus_box;
use crate::ui::components::icon_button::{IconSize, icon_button_toggled};
use crate::ui::components::menu::{self, Align, Entry, Item};
use crate::ui::components::protection::marker;
use crate::ui::components::tooltip::shortcut;
use crate::ui::components::{Surface, field, status_dot, tooltip};
use crate::ui::icons;
use crate::ui::request::var_card::Vars;
use crate::ui::theme::{
    CONTROL_XL, FOCUS_RING, HAIRLINE, MONO, RADIUS_PILL, SPACE_LG, SPACE_MD, SPACE_XS,
    TEXT_CAPTION, TEXT_MD, TEXT_SM, Tokens,
};
use crate::ui::widgets::var_hover::{
    FieldText, VariableColors, VariableHighlighter, variable_format,
};
use rustman_core::domain::protocol::Protocol;

/// Widget id of the URL editor, for Ctrl+L focus.
pub const URL_EDITOR_ID: &str = "url-bar";

/// Width of the method menu inside the field.
const METHOD_WIDTH: f32 = 100.0;
/// Width of the "…" and environment menus.
const MENU_WIDTH: f32 = 280.0;
/// Expanded URLs longer than this are cut for the preview line.
const PREVIEW_MAX_BYTES: usize = 256;

pub fn view<'a>(
    tab: &'a RequestTabState,
    env: Option<&'a AppEnvironment>,
    preview_env: Option<&AppEnvironment>,
    environments: &'a [AppEnvironment],
    open_menu: Option<MenuId>,
    vars: Vars<'a>,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let protocol = tab.effective_protocol();
    let lead: Element<'a, Message> = match protocol.badge() {
        Some(badge) => protocol_badge(badge, t),
        None => method_menu(tab, open_menu == Some(MenuId::Method), t),
    };
    let mut bar = row![url_field(lead, tab, preview_env, vars, t)]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .padding([SPACE_MD, SPACE_LG]);
    match protocol {
        Protocol::Http | Protocol::Grpc => bar = bar.push(send_or_cancel(tab, t)),
        Protocol::WebSocket => bar = bar.push(ws_action(tab, t)),
        Protocol::SocketIo | Protocol::Mqtt => bar = bar.push(live_action(tab, t)),
    }
    if protocol.answers_once() {
        bar = bar.push(actions_menu(open_menu == Some(MenuId::UrlActions), t));
    }
    // The environment chip sits a step further out than the other controls.
    bar = bar.push(
        container(env_menu(
            env,
            environments,
            open_menu == Some(MenuId::Environment),
            t,
        ))
        .padding(Padding {
            left: SPACE_MD,
            ..Padding::ZERO
        }),
    );
    let mut outer = column![in_flight(bar, tab, t)];
    if let Some(preview) = expanded_url(tab, preview_env, t) {
        outer = outer.push(preview);
    }
    if let Some(warning) = unresolved_line(tab, preview_env, t) {
        outer = outer.push(warning);
    }
    if let Some(suggestions) = completion_strip(tab, preview_env, t) {
        outer = outer.push(suggestions);
    }
    outer.into()
}

fn in_flight<'a>(
    bar: iced::widget::Row<'a, Message>,
    tab: &'a RequestTabState,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let Some(sent) = tab.sent.as_ref().filter(|_| tab.is_loading) else {
        return bar.into();
    };
    let phase = crate::ui::components::progress::phase(sent.started.elapsed());
    iced::widget::stack![
        bar,
        container(crate::ui::components::progress::indeterminate(t, phase))
            .height(Length::Fill)
            .align_y(Alignment::End),
    ]
    .into()
}

fn url_field<'a>(
    lead: Element<'a, Message>,
    tab: &'a RequestTabState,
    env: Option<&AppEnvironment>,
    vars: Vars<'a>,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let defined: std::collections::HashSet<String> =
        rustman_core::template::variable_spans(&tab.url)
            .into_iter()
            .map(|(_, name)| name)
            .filter(|name| env.is_some_and(|env| env.variables.contains_key(name)))
            .collect();
    let editor = text_editor(&tab.url_editor)
        .id(URL_EDITOR_ID)
        .placeholder(if tab.protocol == Protocol::Grpc {
            "localhost:50051, or grpcs://host for an encrypted connection"
        } else {
            "Enter a URL, or paste a cURL command"
        })
        .on_action(|action| Message::Request(RequestMsg::UrlEdited(action)))
        .font(MONO)
        .size(TEXT_MD)
        .height(Length::Shrink)
        .padding([0.0, SPACE_LG])
        .wrapping(iced_core::text::Wrapping::None)
        .highlight_with::<VariableHighlighter>(
            VariableColors {
                defined,
                known: t.accent_text,
                unknown: t.status.warning,
            },
            variable_format,
        )
        .style(move |_, _| editor_style(t));
    let editor = vars.wrap(
        editor,
        crate::state::var_card::url_field(),
        FieldText {
            value: &tab.url,
            font: Some(MONO),
            size: TEXT_MD,
            pad_x: SPACE_LG,
            scrolls: false,
            masked: false,
            text_color: Color::BLACK,
            overdraw: None,
            colors: None,
        },
    );
    let field = container(
        row![
            lead,
            container(editor).center_y(Length::Fill).width(Length::Fill)
        ]
        .align_y(Alignment::Center)
        .height(Length::Fill),
    )
    .height(CONTROL_XL)
    .width(Length::Fill);
    focus_box(field, move |hovered, focused| container::Style {
        background: Some(Background::Color(t.surface)),
        border: if focused {
            Border {
                color: t.accent,
                width: FOCUS_RING,
                radius: RADIUS_PILL.into(),
            }
        } else {
            Border {
                color: field::field_border(t, Surface::Canvas, hovered),
                width: HAIRLINE,
                radius: RADIUS_PILL.into(),
            }
        },
        ..Default::default()
    })
}

fn editor_style(t: &Tokens) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        placeholder: t.text_subtle,
        value: t.text,
        selection: field::selection(t),
    }
}

fn method_menu<'a>(tab: &'a RequestTabState, open: bool, t: &'a Tokens) -> Element<'a, Message> {
    let (fg, bg) = status_dot::pill_colors(t.surface, t.method_color(tab.method.as_str()));
    let trigger = iced::widget::button(
        row![
            status_dot::badge(
                text(tab.method.as_str()).font(MONO).size(TEXT_SM).color(fg),
                bg,
                SPACE_MD - 2.0
            ),
            Space::new().width(Length::Fill),
            icons::chevron_down().size(TEXT_SM).color(t.text_muted),
        ]
        .align_y(Alignment::Center)
        .height(Length::Fill),
    )
    .on_press(Message::App(AppMsg::MenuToggled(MenuId::Method)))
    .width(METHOD_WIDTH)
    .height(Length::Fill)
    .padding(Padding {
        left: SPACE_MD,
        right: SPACE_MD,
        ..Padding::ZERO
    })
    .style(move |_, status| method_trigger_style(t, status, open));
    let panel = open.then(|| menu::panel(t, method_entries(tab, t), METHOD_WIDTH + SPACE_LG * 4.0));
    row![
        menu::popover(
            trigger,
            panel,
            Align::Start,
            Message::App(AppMsg::MenuDismissed)
        ),
        crate::ui::components::vsep(t, CONTROL_XL - 2.0),
    ]
    .into()
}

fn method_trigger_style(
    t: &Tokens,
    status: iced::widget::button::Status,
    open: bool,
) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    let lit = open || matches!(status, Status::Hovered | Status::Pressed);
    iced::widget::button::Style {
        background: lit.then_some(Background::Color(t.surface_hover)),
        border: Border {
            radius: iced::border::Radius::default().left(RADIUS_PILL),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn method_entries<'a>(tab: &RequestTabState, t: &'a Tokens) -> Vec<Entry<'a, Message>> {
    HttpMethod::all()
        .iter()
        .map(|m| {
            Item::new(
                m.as_str(),
                Message::Request(RequestMsg::MethodChanged(m.clone())),
            )
            .styled(t.on_raised.methods.for_method(m.as_str()), MONO)
            .checked(&tab.method == m)
            .into()
        })
        .collect()
}

fn protocol_badge<'a>(badge: &'static str, t: &'a Tokens) -> Element<'a, Message> {
    container(text(badge).font(MONO).size(TEXT_SM).color(t.accent_text))
        .center_y(Length::Fill)
        .width(METHOD_WIDTH)
        .padding(Padding {
            left: SPACE_LG,
            ..Padding::ZERO
        })
        .into()
}

fn send_or_cancel<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let hero = |label, variant| {
        crate::ui::components::button::fixed(t, label, variant, Size::Hero, Size::Hero.min_width())
            .style(move |_, status| {
                let mut style = crate::ui::components::button::style(t, variant, status);
                style.border.radius = RADIUS_PILL.into();
                style
            })
    };
    if tab.is_loading {
        let label = if tab.stream.is_some() {
            "Stop"
        } else {
            "Cancel"
        };
        return tooltip(
            t,
            hero(label, Variant::Secondary).on_press(Message::Request(RequestMsg::Abort)),
            label,
            Some("Esc".to_owned()),
        );
    }
    let ready = !tab.url.trim().is_empty();
    tooltip(
        t,
        hero("Send", Variant::Primary)
            .on_press_maybe(ready.then_some(Message::Request(RequestMsg::Send))),
        "Send",
        Some(shortcut("Enter")),
    )
}

fn ws_action<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let (label, variant, msg) = if tab.ws.connected {
        (
            "Disconnect",
            Variant::Secondary,
            Some(RequestMsg::WsDisconnect),
        )
    } else if tab.ws.connecting {
        ("Connecting…", Variant::Primary, None)
    } else {
        ("Connect", Variant::Primary, Some(RequestMsg::WsConnect))
    };
    button(t, label, variant, Size::Hero)
        .on_press_maybe(msg.map(Message::Request))
        .into()
}

fn live_action<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let (label, variant, msg) = match &tab.live.session {
        Some(session) if session.handle.is_some() => {
            ("Disconnect", Variant::Secondary, LiveMsg::Disconnected)
        }
        Some(session) if session.is_open() => ("Cancel", Variant::Secondary, LiveMsg::Disconnected),
        _ => ("Connect", Variant::Primary, LiveMsg::Connected),
    };
    let is_ready = !tab.url.trim().is_empty();
    button(t, label, variant, Size::Hero)
        .on_press_maybe(is_ready.then_some(Message::Live(msg)))
        .into()
}

fn actions_menu(open: bool, t: &Tokens) -> Element<'_, Message> {
    let trigger = icon_button_toggled(t, icons::ellipsis(), IconSize::Large, open)
        .on_press(Message::App(AppMsg::MenuToggled(MenuId::UrlActions)));
    let panel = open.then(|| {
        menu::panel(
            t,
            vec![
                Item::new("Save as…", Message::Request(RequestMsg::SaveRequestAs))
                    .icon(icons::copy())
                    .into(),
                Item::new(
                    "Import cURL / HTTPie…",
                    Message::Request(RequestMsg::OpenImportDialog),
                )
                .icon(icons::import())
                .shortcut(shortcut("I"))
                .into(),
                Item::new("Copy as cURL", Message::Request(RequestMsg::ExportCurl))
                    .icon(icons::curl())
                    .shortcut(shortcut("E"))
                    .into(),
                Item::new(
                    "Generate code…",
                    Message::Request(RequestMsg::OpenCodeDialog),
                )
                .icon(icons::braces())
                .into(),
            ],
            MENU_WIDTH,
        )
    });
    tooltip(
        t,
        menu::popover(
            trigger,
            panel,
            Align::End,
            Message::App(AppMsg::MenuDismissed),
        ),
        "Import cURL, copy as cURL",
        None,
    )
}

fn env_menu<'a>(
    env: Option<&'a AppEnvironment>,
    environments: &'a [AppEnvironment],
    open: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let color = env.and_then(|e| marker(t, e));
    let (dot, name) = match env {
        Some(e) => (color.unwrap_or(t.status.success), e.name.as_str()),
        None => (t.text_subtle, "No environment"),
    };
    let protected = env.is_some_and(|e| e.protected);
    let lead: Element<'a, Message> = if protected {
        icons::lock().size(TEXT_SM).color(t.text).into()
    } else {
        status_dot::dot(dot)
    };
    let outline = color.filter(|_| protected).unwrap_or(t.border);
    let trigger = iced::widget::button(
        row![
            lead,
            text(name).size(TEXT_SM),
            icons::chevron_down().size(TEXT_SM).color(t.text_muted),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .height(Length::Fill),
    )
    .on_press(Message::App(AppMsg::MenuToggled(MenuId::Environment)))
    .height(CONTROL_XL)
    .padding(Padding {
        left: SPACE_LG,
        right: SPACE_MD,
        ..Padding::ZERO
    })
    .style(move |_, status| env_chip_style(t, status, open, outline));
    let panel = open.then(|| menu::panel(t, env_entries(t, env, environments), MENU_WIDTH));
    tooltip(
        t,
        menu::popover(
            trigger,
            panel,
            Align::End,
            Message::App(AppMsg::MenuDismissed),
        ),
        "Environment",
        None,
    )
}

fn env_chip_style(
    t: &Tokens,
    status: iced::widget::button::Status,
    open: bool,
    outline: Color,
) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    let lit = open || matches!(status, Status::Hovered | Status::Pressed);
    iced::widget::button::Style {
        background: lit.then_some(Background::Color(t.hover)),
        text_color: t.text,
        border: Border {
            color: outline,
            width: 1.0,
            radius: RADIUS_PILL.into(),
        },
        ..Default::default()
    }
}

fn env_entries<'a>(
    t: &Tokens,
    active: Option<&AppEnvironment>,
    environments: &'a [AppEnvironment],
) -> Vec<Entry<'a, Message>> {
    let select = |id: &str| Message::Sidebar(SidebarMsg::EnvironmentSelected(id.to_owned()));
    let mut entries: Vec<Entry<'a, Message>> = environments
        .iter()
        .map(|e| {
            Item::new(e.name.as_str(), select(&e.id))
                .checked(active.is_some_and(|a| a.id == e.id))
                .dot(marker(t, e))
                .into()
        })
        .collect();
    entries.push(
        Item::new("No environment", select(""))
            .checked(active.is_none())
            .into(),
    );
    entries.push(Entry::Separator);
    entries.push(
        Item::new(
            "Manage environments…",
            Message::Sidebar(SidebarMsg::PanelSelected(SidebarPanel::Environments)),
        )
        .icon(icons::environments())
        .into(),
    );
    entries.push(
        Item::new(
            "Global variables…",
            Message::Sidebar(SidebarMsg::VariablesDialog(
                crate::message::VariablesDialogMsg::GlobalsOpened,
            )),
        )
        .icon(icons::braces())
        .into(),
    );
    entries
}

/// The URL with `{{variables}}` expanded, under the field, when the active
/// environment changes what is sent.
fn expanded_url<'a>(
    tab: &RequestTabState,
    env: Option<&AppEnvironment>,
    t: &'a Tokens,
) -> Option<Element<'a, Message>> {
    if !tab.effective_protocol().is_http() || env.is_none() || !tab.url.contains("{{") {
        return None;
    }
    let mut url = rustman_core::template::resolve_url(&tab.url, env);
    if url.len() > PREVIEW_MAX_BYTES {
        url = format!(
            "{}…",
            rustman_core::text::head_capped(&url, PREVIEW_MAX_BYTES)
        );
    }
    Some(
        container(text(url).size(TEXT_CAPTION).font(MONO).color(t.text_muted))
            .padding(Padding {
                left: SPACE_LG + METHOD_WIDTH + SPACE_LG,
                bottom: SPACE_XS,
                ..Padding::ZERO
            })
            .into(),
    )
}

/// `{{names}}` in the URL, params, path variables and headers that nothing
/// in scope defines, which would be sent as written.
pub(crate) fn unresolved_in_tab(
    tab: &RequestTabState,
    env: Option<&AppEnvironment>,
) -> Vec<String> {
    let rows = tab
        .params
        .iter()
        .chain(&tab.headers)
        .filter(|row| row.enabled && !row.key.is_empty());
    let texts = std::iter::once(tab.url.as_str())
        .chain(rows.flat_map(|row| [row.key.as_str(), row.value.as_str()]))
        .chain(
            tab.path_variables
                .iter()
                .filter(|v| v.enabled)
                .map(|v| v.value.as_str()),
        );
    let mut names: Vec<String> = Vec::new();
    for text in texts {
        for name in rustman_core::template::unresolved_names(text, env) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Names offered for completion at most.
const COMPLETIONS_SHOWN: usize = 8;

/// Names in scope that finish the `{{` being typed, as buttons under the
/// URL bar.
fn completion_strip<'a>(
    tab: &RequestTabState,
    env: Option<&AppEnvironment>,
    t: &'a Tokens,
) -> Option<Element<'a, Message>> {
    let completion = tab.completion.as_ref()?;
    let in_scope = env
        .map(|env| env.variables.keys().map(String::as_str))
        .into_iter()
        .flatten();
    let names = rustman_core::template::completions(
        &completion.typed,
        in_scope.chain(rustman_core::dynamic::DYNAMIC_NAMES.iter().copied()),
        COMPLETIONS_SHOWN,
    );
    if names.is_empty() {
        return None;
    }
    let mut strip = row![text("Variables:").size(TEXT_CAPTION).color(t.text_muted)]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
    for name in names {
        strip = strip.push(
            crate::ui::components::button::button(
                t,
                name.to_owned(),
                crate::ui::components::button::Variant::Ghost,
                crate::ui::components::button::Size::Compact,
            )
            .on_press(Message::Request(RequestMsg::CompletionChosen(
                name.to_owned(),
            ))),
        );
    }
    strip = strip.push(
        crate::ui::components::icon_button::icon_button(
            t,
            icons::close(),
            crate::ui::components::icon_button::IconSize::Small,
        )
        .on_press(Message::Request(RequestMsg::CompletionDismissed)),
    );
    Some(
        container(strip)
            .padding(Padding {
                left: SPACE_LG + METHOD_WIDTH + SPACE_LG,
                bottom: SPACE_XS,
                ..Padding::ZERO
            })
            .into(),
    )
}

fn unresolved_line<'a>(
    tab: &RequestTabState,
    env: Option<&AppEnvironment>,
    t: &'a Tokens,
) -> Option<Element<'a, Message>> {
    let names = unresolved_in_tab(tab, env);
    if names.is_empty() {
        return None;
    }
    let listed = names
        .iter()
        .map(|n| format!("{{{{{n}}}}}"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(
        container(
            text(format!(
                "Not defined, sent as written unless a script sets it: {listed}"
            ))
            .size(TEXT_CAPTION)
            .color(t.status.warning),
        )
        .padding(Padding {
            left: SPACE_LG + METHOD_WIDTH + SPACE_LG,
            bottom: SPACE_XS,
            ..Padding::ZERO
        })
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undefined_names_in_the_url_params_and_headers_are_found_once() {
        let mut tab = RequestTabState::new();
        tab.url = "{{host}}/x/{{id}}".into();
        tab.headers = vec![crate::domain::request::KeyValue {
            key: "Authorization".into(),
            value: "Bearer {{token}} {{id}}".into(),
            ..crate::domain::request::KeyValue::new_empty()
        }];
        let mut scope = env("e", "E");
        scope.variables.insert("host".into(), "a.test".into());
        assert_eq!(unresolved_in_tab(&tab, Some(&scope)), ["id", "token"]);
        tab.headers[0].enabled = false;
        assert_eq!(unresolved_in_tab(&tab, Some(&scope)), ["id"]);
    }

    fn env(id: &str, name: &str) -> AppEnvironment {
        AppEnvironment {
            id: id.to_owned(),
            name: name.to_owned(),
            variables: std::collections::HashMap::new(),
            is_active: false,
            ..Default::default()
        }
    }

    #[test]
    fn the_environment_menu_lists_each_environment_then_none_and_manage() {
        let envs = [env("a", "Local"), env("b", "Staging")];
        assert_eq!(
            env_entries(Tokens::for_theme(0), Some(&envs[0]), &envs).len(),
            6
        );
    }
}
