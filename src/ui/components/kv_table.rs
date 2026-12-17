//! Key-value tables (params, headers): 32 px rows, a checkbox column, the
//! key at 35 %, the value after a hairline, delete on hover, and a trailing
//! placeholder row that turns into a real row as soon as it is typed in.

use iced::widget::{Space, checkbox, column, container, hover, row, text, text_input};
use iced::{Alignment, Background, Border, Element, Font, Length, Padding};

use crate::message::KvField;
use crate::ui::components::hover_box::hover_box;
use crate::ui::components::icon_button::IconSize;
use crate::ui::components::{field, hairline, icon_button, tooltip, vhairline};
use crate::ui::icons;
use crate::ui::theme::{
    CONTROL_LG, HAIRLINE, LINE_SM, MONO, RADIUS_XS, SPACE_LG, SPACE_MD, TABLE_ROW_HEIGHT, TEXT_SM,
    Tokens, UI_FONT, line,
};
use crate::ui::widgets::var_hover::Overdraw;

/// Percent of the width up to the value column's hairline.
const KEY_PORTION: u16 = 35;
/// The same, in a table that also has a description column: the three
/// columns take 26, 40 and 34 percent.
const WIDE_KEY_PORTION: u16 = 26;
const WIDE_VALUE_PORTION: u16 = 40;
/// Side of the checkbox and delete cells.
const EDGE_CELL: f32 = CONTROL_LG;
const CHECKBOX: f32 = 14.0;

pub struct Row<'a, M> {
    /// What the row's messages carry.
    pub id: &'a str,
    pub enabled: bool,
    pub key: &'a str,
    pub value: &'a str,
    /// Shown when the table has a description column.
    pub description: &'a str,
    /// A key the table does not let the user edit.
    pub key_locked: bool,
    /// Whether the value and description show as dots.
    pub masked: bool,
    /// Shown after the value input (a header's value suggestions).
    pub suffix: Option<Element<'a, M>>,
    pub key_overdraw: Option<Overdraw>,
    pub value_overdraw: Option<Overdraw>,
    pub wrap_key: Option<Box<dyn FnOnce(Element<'a, M>) -> Element<'a, M> + 'a>>,
    pub wrap_value: Option<Box<dyn FnOnce(Element<'a, M>) -> Element<'a, M> + 'a>>,
}

/// The id of a data row's input, shared by the table and whatever moves the
/// focus into a cell: typing in the placeholder row makes a data row there,
/// and the focus has to follow the text into it.
pub fn input_id(row_id: &str, field: KvField) -> iced::widget::Id {
    let field = match field {
        KvField::Key => "key",
        KvField::Value => "value",
    };
    iced::widget::Id::from(format!("kv-{field}-{row_id}"))
}

/// What each part of a row publishes. A part left as `None` is not drawn:
/// without `description` there is no description column, without `remove` no
/// delete button, and without `append` no placeholder row to type a new row into.
pub struct Actions<M> {
    pub toggle: fn(String) -> M,
    pub key: fn(String, String) -> M,
    pub value: fn(String, String) -> M,
    pub description: Option<fn(String, String) -> M>,
    /// What the third column's empty cells say.
    pub description_hint: &'static str,
    pub remove: Option<fn(String) -> M>,
    pub append: Option<fn(KvField, String) -> M>,
}

impl<M> Clone for Actions<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Actions<M> {}

pub fn kv_table<'a, M: Clone + 'a>(
    t: &'a Tokens,
    rows: Vec<Row<'a, M>>,
    actions: Actions<M>,
    placeholder: &'a str,
    help: Option<&'a str>,
) -> Element<'a, M> {
    let empty = rows.is_empty();
    let mut table = column![];
    for r in rows {
        table = table.push(data_row(t, r, actions));
    }
    if let Some(append) = actions.append {
        table = table.push(placeholder_row(t, actions, append, placeholder));
    }
    let mut content = column![table];
    if let (true, Some(help)) = (empty, help) {
        content = content.push(
            container(
                text(help)
                    .size(TEXT_SM)
                    .line_height(line(LINE_SM))
                    .color(t.text_muted),
            )
            .padding(SPACE_LG),
        );
    }
    content.into()
}

fn data_row<'a, M: Clone + 'a>(t: &'a Tokens, r: Row<'a, M>, a: Actions<M>) -> Element<'a, M> {
    let id = r.id;
    let key = if r.key_locked {
        read_only_cell(t, r.key)
    } else {
        let key = cell(
            t,
            "Key",
            r.key,
            MONO,
            Some(input_id(id, KvField::Key)),
            false,
            r.key_overdraw,
            move |s| (a.key)(id.to_owned(), s),
        );
        match r.wrap_key {
            Some(wrap) if crate::ui::request::cell::is_inline(r.key) => wrap(key),
            _ => key,
        }
    };
    let description = a.description.map(|on_input| {
        cell(
            t,
            a.description_hint,
            r.description,
            UI_FONT,
            None,
            r.masked,
            None,
            move |s| on_input(id.to_owned(), s),
        )
    });
    let value = cell(
        t,
        "Value",
        r.value,
        MONO,
        Some(input_id(id, KvField::Value)),
        r.masked,
        r.value_overdraw,
        move |s| (a.value)(id.to_owned(), s),
    );
    let value = match r.wrap_value {
        Some(wrap) if !r.masked && crate::ui::request::cell::is_inline(r.value) => wrap(value),
        _ => value,
    };
    let mut value_cell = row![value].align_y(Alignment::Center);
    if let Some(suffix) = r.suffix {
        value_cell = value_cell.push(suffix);
    }
    let check = checkbox(r.enabled)
        .on_toggle(move |_| (a.toggle)(id.to_owned()))
        .size(CHECKBOX)
        .spacing(0)
        .style(move |_, status| checkbox_style(t, status));
    let check = container(check)
        .width(EDGE_CELL)
        .padding(Padding {
            left: SPACE_LG,
            ..Padding::ZERO
        })
        .center_y(Length::Fill);
    let base = framed(
        t,
        columns(t, check.into(), key, value_cell.into(), description),
    );
    let tinted = hover_box(base, move |hovered| container::Style {
        background: hovered.then_some(Background::Color(t.hover)),
        ..Default::default()
    });
    let Some(on_remove) = a.remove else {
        return tinted.into();
    };
    let remove = icon_button(t, icons::close().size(TEXT_SM), IconSize::Small)
        .on_press_with(move || on_remove(id.to_owned()));
    let remove = tooltip(t, remove, "Remove", None);
    hover(
        tinted,
        row![
            Space::new().width(Length::Fill),
            container(remove).center(EDGE_CELL)
        ],
    )
}

fn placeholder_row<'a, M: Clone + 'a>(
    t: &'a Tokens,
    a: Actions<M>,
    append: fn(KvField, String) -> M,
    placeholder: &'a str,
) -> Element<'a, M> {
    framed(
        t,
        columns(
            t,
            Space::new().width(EDGE_CELL).into(),
            cell(t, placeholder, "", UI_FONT, None, false, None, move |s| {
                append(KvField::Key, s)
            }),
            cell(t, "Value", "", UI_FONT, None, false, None, move |s| {
                append(KvField::Value, s)
            }),
            a.description.map(|_| Space::new().into()),
        ),
    )
}

/// The mockup's grid: checkbox and key take 35 %, the value (after its
/// hairline) and the delete slot take the rest. With a description column the
/// key takes 26 %, the value 40 % and the description, with the delete slot,
/// the other 34 %.
fn columns<'a, M: 'a>(
    t: &'a Tokens,
    lead: Element<'a, M>,
    key: Element<'a, M>,
    value: Element<'a, M>,
    description: Option<Element<'a, M>>,
) -> iced::widget::Row<'a, M> {
    let cell = |content: Element<'a, M>| {
        container(content)
            .width(Length::Fill)
            .center_y(Length::Fill)
    };
    let Some(description) = description else {
        return row![
            row![lead, cell(key)].width(Length::FillPortion(KEY_PORTION)),
            row![vhairline(t), cell(value), Space::new().width(EDGE_CELL)]
                .width(Length::FillPortion(100 - KEY_PORTION)),
        ];
    };
    row![
        row![lead, cell(key)].width(Length::FillPortion(WIDE_KEY_PORTION)),
        row![vhairline(t), cell(value)].width(Length::FillPortion(WIDE_VALUE_PORTION)),
        row![
            vhairline(t),
            cell(description),
            Space::new().width(EDGE_CELL)
        ]
        .width(Length::FillPortion(
            100 - WIDE_KEY_PORTION - WIDE_VALUE_PORTION
        )),
    ]
}

/// A 32 px row with its bottom hairline.
fn framed<'a, M: 'a>(t: &'a Tokens, content: iced::widget::Row<'a, M>) -> Element<'a, M> {
    column![
        content
            .height(TABLE_ROW_HEIGHT - HAIRLINE)
            .align_y(Alignment::Center),
        hairline(t)
    ]
    .into()
}

/// A key shown as plain text: the URL owns it.
fn read_only_cell<'a, M: 'a>(t: &'a Tokens, key: &'a str) -> Element<'a, M> {
    container(text(key).font(MONO).size(TEXT_SM).color(t.text_muted))
        .padding([0.0, SPACE_MD])
        .center_y(Length::Fill)
        .into()
}

/// A borderless input; values too large to edit inline show a preview.
fn cell<'a, M: Clone + 'a>(
    t: &'a Tokens,
    placeholder: &'a str,
    value: &'a str,
    font: Font,
    id: Option<iced::widget::Id>,
    masked: bool,
    overdraw: Option<Overdraw>,
    on_input: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    if !masked && !crate::ui::request::cell::is_inline(value) {
        return crate::ui::request::cell::preview(value, t);
    }
    let mut input = text_input(placeholder, value).secure(masked);
    if let Some(id) = id {
        input = input.id(id);
    }
    input
        .on_input(on_input)
        .font(font)
        .size(TEXT_SM)
        .padding([0.0, SPACE_MD])
        .style(move |_, status| {
            let mut style = field::cell(t, status);
            if overdraw.as_ref().is_some_and(|overdraw| overdraw.get()) {
                style.value = iced::Color::TRANSPARENT;
            }
            style
        })
        .into()
}

pub(crate) fn checkbox_style(
    t: &Tokens,
    status: iced::widget::checkbox::Status,
) -> iced::widget::checkbox::Style {
    use iced::widget::checkbox::Status;
    let checked = matches!(
        status,
        Status::Active { is_checked: true }
            | Status::Hovered { is_checked: true }
            | Status::Disabled { is_checked: true }
    );
    iced::widget::checkbox::Style {
        background: Background::Color(if checked { t.accent_fill } else { t.surface }),
        icon_color: t.on_accent,
        border: Border {
            color: if checked {
                t.accent_fill
            } else {
                t.border_strong
            },
            width: if checked { 0.0 } else { HAIRLINE },
            radius: RADIUS_XS.into(),
        },
        text_color: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::checkbox::Status;

    #[test]
    fn checked_boxes_use_the_primary_fill() {
        let t = Tokens::for_theme(0);
        let on = checkbox_style(t, Status::Active { is_checked: true });
        assert_eq!(on.background, Background::Color(t.accent_fill));
        let off = checkbox_style(t, Status::Active { is_checked: false });
        assert_eq!(off.border.color, t.border_strong);
    }
}
