//! Cookies: what the shared jar holds, by domain, and an editor for one
//! cookie.

use iced::widget::{Space, checkbox, column, container, row, text, text_input};
use iced::{Alignment, Background, Element, Length, Padding};

use crate::app::AppState;
use crate::message::{CookiesMsg, Message};
use crate::services::http::StoredCookie;
use crate::state::cookies::{CookieDraft, CookieField, CookieFlag, CookiesDialog, format_expiry};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::components::{Surface, field, hairline, scroll, tooltip};
use crate::ui::icons;
use crate::ui::theme::{
    CONTROL_XL, LINE_MD, MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_MD,
    TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

use super::{Dialog, WIDE, cancel, confirm, label, panel, paragraph, title};

const LIST_HEIGHT: f32 = 320.0;
const EXPIRY_WIDTH: f32 = 128.0;

fn send(msg: CookiesMsg) -> Message {
    Message::Cookies(msg)
}

pub(in crate::ui::layout) fn cookies_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(dialog) = &state.cookies_dialog else {
        return Space::new().into();
    };
    match &dialog.draft {
        Some(draft) => editor(t, dialog, draft),
        None => list(t, dialog),
    }
}

fn list<'a>(t: &'a Tokens, dialog: &'a CookiesDialog) -> Element<'a, Message> {
    let body: Element<'a, Message> = if dialog.cookies.is_empty() {
        container(paragraph(
            t,
            "No cookies yet. Responses that set cookies add them here, or add one yourself.",
        ))
        .padding([SPACE_LG, 0.0])
        .into()
    } else {
        let mut rows = column![];
        let mut current: Option<&str> = None;
        for (index, cookie) in dialog.cookies.iter().enumerate() {
            if current != Some(cookie.domain.as_str()) {
                if current.is_some() {
                    rows = rows.push(hairline(t));
                }
                current = Some(cookie.domain.as_str());
                rows = rows.push(domain_row(t, &cookie.domain));
            }
            rows = rows.push(cookie_row(t, index, cookie));
        }
        panel(t, scroll::vertical(t, rows.padding([SPACE_XS, 0.0])))
            .height(LIST_HEIGHT)
            .into()
    };
    let clear = button_on(
        t,
        Surface::Raised,
        "Clear all",
        Variant::Secondary,
        Size::Large,
    )
    .on_press_maybe((!dialog.cookies.is_empty()).then(|| send(CookiesMsg::AllCleared)))
    .into();
    Dialog {
        width: WIDE,
        title: title(t, "Cookies"),
        subtitle: Some(paragraph(
            t,
            "Kept in memory until the app closes, and sent back to the sites that set them.",
        )),
        body,
        footer: vec![
            clear,
            cancel(t, "Add cookie", send(CookiesMsg::Added(None))),
            confirm(t, "Done", send(CookiesMsg::Closed)),
        ],
        dismiss: send(CookiesMsg::Closed),
    }
    .view(t)
}

fn domain_row<'a>(t: &'a Tokens, domain: &'a str) -> Element<'a, Message> {
    let add = icon_button(t, icons::plus(), IconSize::Small)
        .on_press(send(CookiesMsg::Added(Some(domain.to_owned()))));
    let remove = icon_button(t, icons::trash(), IconSize::Small)
        .on_press(send(CookiesMsg::DomainDeleted(domain.to_owned())));
    container(
        row![
            text(domain)
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text)
                .width(Length::Fill),
            tooltip::tooltip(t, add, format!("Add a cookie for {domain}"), None),
            tooltip::tooltip(t, remove, format!("Delete every cookie for {domain}"), None),
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center),
    )
    .height(ROW_HEIGHT)
    .align_y(Alignment::Center)
    .padding([0.0, SPACE_MD])
    .into()
}

fn cookie_row<'a>(t: &'a Tokens, index: usize, cookie: &'a StoredCookie) -> Element<'a, Message> {
    let expiry = cookie.expires.map_or_else(
        || "Session".to_owned(),
        |at| format!("Until {}", format_expiry(at)),
    );
    let summary = row![
        text(cookie.name.as_str())
            .size(TEXT_SM)
            .font(MONO)
            .color(t.text),
        text(cookie.value.as_str())
            .size(TEXT_SM)
            .font(MONO)
            .color(t.on_raised.text_muted)
            .width(Length::Fill)
            .wrapping(iced_core::text::Wrapping::None),
        text(expiry)
            .size(TEXT_CAPTION)
            .color(t.on_raised.text_muted)
            .width(EXPIRY_WIDTH),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let open = iced::widget::button(
        container(summary)
            .height(ROW_HEIGHT)
            .align_y(Alignment::Center),
    )
    .on_press(send(CookiesMsg::Edited(index)))
    .width(Length::Fill)
    .padding(Padding {
        left: SPACE_MD + SPACE_LG,
        right: SPACE_XS,
        ..Padding::ZERO
    })
    .style(move |_, status| {
        use iced::widget::button::Status;
        iced::widget::button::Style {
            background: matches!(status, Status::Hovered | Status::Pressed)
                .then_some(Background::Color(t.on_raised.hover)),
            text_color: t.text,
            ..Default::default()
        }
    });
    let remove =
        icon_button(t, icons::close(), IconSize::Small).on_press(send(CookiesMsg::Deleted(index)));
    row![
        open,
        tooltip::tooltip(t, remove, "Delete this cookie", None),
        Space::new().width(SPACE_MD)
    ]
    .align_y(Alignment::Center)
    .into()
}

fn editor<'a>(
    t: &'a Tokens,
    dialog: &'a CookiesDialog,
    draft: &'a CookieDraft,
) -> Element<'a, Message> {
    let input = |label_text: &'static str,
                 placeholder: &'static str,
                 value: &'a str,
                 which: CookieField| {
        column![
            label(t, label_text),
            text_input(placeholder, value)
                .on_input(move |s| send(CookiesMsg::FieldChanged(which, s)))
                .on_submit(send(CookiesMsg::DraftSaved))
                .font(MONO)
                .size(TEXT_MD)
                .line_height(line(LINE_MD))
                .padding([(CONTROL_XL - LINE_MD) / 2.0, SPACE_LG])
                .style(move |_, s| field::field_on(t, s, Surface::Raised)),
        ]
    };
    let flag = |label_text: &'static str, on: bool, which: CookieFlag| {
        checkbox(on)
            .label(label_text)
            .on_toggle(move |_| send(CookiesMsg::FlagToggled(which)))
            .size(TEXT_MD)
            .text_size(TEXT_SM)
            .style(move |_, status| checkbox_style(t, status))
    };
    let mut body = column![
        row![
            input(
                "Domain",
                "api.example.com",
                &draft.domain,
                CookieField::Domain
            )
            .width(Length::FillPortion(3)),
            input("Path", "/", &draft.path, CookieField::Path).width(Length::FillPortion(2)),
        ]
        .spacing(SPACE_MD),
        row![
            input("Name", "session", &draft.name, CookieField::Name).width(Length::FillPortion(2)),
            input("Value", "", &draft.value, CookieField::Value).width(Length::FillPortion(3)),
        ]
        .spacing(SPACE_MD),
        input(
            "Expires (UTC)",
            "Blank for a session cookie, or 2027-01-31 12:00",
            &draft.expires,
            CookieField::Expires
        ),
        row![
            flag(
                "Send to subdomains",
                draft.subdomains,
                CookieFlag::Subdomains
            ),
            flag("HTTPS only (Secure)", draft.secure, CookieFlag::Secure),
            flag("HttpOnly", draft.http_only, CookieFlag::HttpOnly),
        ]
        .spacing(SPACE_LG),
    ]
    .spacing(SPACE_MD);
    if let Some(error) = &dialog.error {
        body = body.push(
            text(error.as_str())
                .size(TEXT_SM)
                .color(t.on_raised.status.error),
        );
    }
    let heading = if draft.original.is_some() {
        "Edit cookie"
    } else {
        "Add cookie"
    };
    Dialog {
        width: WIDE,
        title: title(t, heading),
        subtitle: None,
        body: body.into(),
        footer: vec![
            cancel(t, "Back", send(CookiesMsg::DraftCancelled)),
            confirm(t, "Save cookie", send(CookiesMsg::DraftSaved)),
        ],
        dismiss: send(CookiesMsg::Closed),
    }
    .view(t)
}
