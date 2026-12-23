use iced::widget::{Space, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::matrix::{Cell, Matrix, build};

use crate::app::AppState;
use crate::message::{EnvMsg, Message};
use crate::state::env_tools::EnvCompare;
use crate::state::protection::acknowledgement_label;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::panel_style;
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::components::{Surface, field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::theme::{
    SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD, TEXT_SM, TEXT_XL, Tokens,
    UI_FONT_MEDIUM,
};

const COMPARE_WIDTH: f32 = 520.0;
const MATRIX_WIDTH: f32 = 1040.0;
const MATRIX_HEIGHT: f32 = 640.0;
const NAME_COLUMN: f32 = 180.0;
const VALUE_COLUMN: f32 = 210.0;
const PICKER: f32 = 220.0;

fn send(msg: EnvMsg) -> Message {
    Message::Env(msg)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    id: String,
    label: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    if state.env_matrix {
        return matrix_view(state, t);
    }
    match &state.env_compare {
        Some(compare) => compare_view(state, t, compare),
        None => Space::new().into(),
    }
}

fn header<'a>(t: &'static Tokens, title: &'static str, close: EnvMsg) -> Element<'a, Message> {
    let close = icon_button(t, icons::close(), IconSize::Medium).on_press(send(close));
    row![
        text(title).size(TEXT_XL).font(UI_FONT_MEDIUM).color(t.text),
        Space::new().width(Length::Fill),
        tooltip::tooltip(t, close, "Close", Some("Esc".to_owned())),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn modal<'a>(
    t: &'static Tokens,
    card: Element<'a, Message>,
    dismiss: EnvMsg,
) -> Element<'a, Message> {
    crate::ui::widgets::overlay::modal_layer(card, send(dismiss), t.scrim, move |card| {
        container(card)
            .center(Length::Fill)
            .padding(SPACE_2XL)
            .into()
    })
}

fn picker<'a>(
    state: &'a AppState,
    selected: Option<&str>,
    on_select: fn(String) -> EnvMsg,
) -> Element<'a, Message> {
    let t = state.tokens();
    let choices: Vec<Choice> = state
        .environments
        .iter()
        .map(|environment| Choice {
            id: environment.id.clone(),
            label: environment.name.clone(),
        })
        .collect();
    let chosen = choices
        .iter()
        .find(|c| Some(c.id.as_str()) == selected)
        .cloned();
    pick_list(choices, chosen, move |choice: Choice| {
        send(on_select(choice.id))
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .width(PICKER)
    .style(move |_, s| field::picker(t, s))
    .into()
}

fn compare_view<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    compare: &'a EnvCompare,
) -> Element<'a, Message> {
    let labelled = |label: &'static str, control: Element<'a, Message>| {
        row![
            container(text(label).size(TEXT_SM).color(t.on_raised.text_muted)).width(60),
            control
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
    };
    let send_button = button_on(
        t,
        Surface::Raised,
        "Send in both",
        Variant::Primary,
        Size::Regular,
    )
    .on_press_maybe(compare.pair().map(|_| send(EnvMsg::CompareRun)));
    let note = text(
        "Sends the open request once in each environment, without running scripts, and shows the status, headers and body side by side.",
    )
    .size(TEXT_SM)
    .color(t.on_raised.text_muted);
    let mut body = column![
        header(t, "Send in two environments", EnvMsg::CompareClosed),
        note,
        labelled(
            "First",
            picker(state, compare.left.as_deref(), EnvMsg::LeftChosen)
        ),
        labelled(
            "Second",
            picker(state, compare.right.as_deref(), EnvMsg::RightChosen)
        ),
    ]
    .spacing(SPACE_LG);
    let method = &state.tabs.active_tab().method;
    let guarded = state.environments.iter().find(|env| {
        env.needs_confirmation_for(method)
            && [&compare.left, &compare.right].contains(&&Some(env.id.clone()))
    });
    if let Some(env) = guarded {
        body = body.push(confirmation_checkbox(
            t,
            acknowledgement_label(&env.name),
            compare.acknowledged,
            send(EnvMsg::CompareAcknowledged),
        ));
    }
    if let Some(error) = &compare.error {
        body = body.push(
            text(error.as_str())
                .size(TEXT_SM)
                .color(t.on_raised.status.error),
        );
    }
    body = body.push(send_button);
    let card = container(body)
        .padding(SPACE_XL)
        .width(Length::Fill)
        .max_width(COMPARE_WIDTH)
        .style(move |_| panel_style(t));
    modal(t, card.into(), EnvMsg::CompareClosed)
}

fn matrix_view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let matrix = build(&state.environments);
    let body: Element<'a, Message> = if matrix.environments.is_empty() {
        text("No environments yet.")
            .size(TEXT_MD)
            .color(t.on_raised.text_muted)
            .into()
    } else {
        scroll::both(t, table(t, matrix))
            .height(Length::Fill)
            .into()
    };
    let card = container(
        column![
            header(t, "Variables by environment", EnvMsg::MatrixClosed),
            text("Edit a value in place. A dash marks an environment that does not define the variable; typing there adds it. Secret values are masked.")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted),
            body,
        ]
        .spacing(SPACE_LG),
    )
    .padding(SPACE_XL)
    .width(Length::Fill)
    .max_width(MATRIX_WIDTH)
    .height(Length::Fill)
    .max_height(MATRIX_HEIGHT)
    .style(move |_| panel_style(t));
    modal(t, card.into(), EnvMsg::MatrixClosed)
}

fn table<'a>(t: &'static Tokens, matrix: Matrix) -> Element<'a, Message> {
    let mut head = row![
        container(
            text("Variable")
                .size(TEXT_SM)
                .font(UI_FONT_MEDIUM)
                .color(t.text)
        )
        .width(NAME_COLUMN)
    ]
    .spacing(SPACE_XS);
    for (_, name) in &matrix.environments {
        head = head.push(
            container(
                text(name.clone())
                    .size(TEXT_SM)
                    .font(UI_FONT_MEDIUM)
                    .color(t.text),
            )
            .width(VALUE_COLUMN),
        );
    }
    let mut rows = column![head].spacing(SPACE_XS);
    for matrix_row in matrix.rows {
        let mut line = row![
            container(text(matrix_row.name.clone()).size(TEXT_SM).color(
                if matrix_row.has_missing() {
                    t.on_raised.status.error
                } else {
                    t.text
                }
            ))
            .width(NAME_COLUMN)
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
        for ((env_id, _), cell) in matrix.environments.iter().zip(matrix_row.cells) {
            line = line.push(cell_input(t, env_id.clone(), matrix_row.name.clone(), cell));
        }
        rows = rows.push(line);
    }
    rows.into()
}

fn cell_input<'a>(
    t: &'static Tokens,
    env_id: String,
    name: String,
    cell: Cell,
) -> Element<'a, Message> {
    let (value, secret, placeholder) = match cell {
        Cell::Missing => (String::new(), false, "—"),
        Cell::Value { value, secret, .. } => (value, secret, "(empty)"),
    };
    text_input(placeholder, &value)
        .on_input(move |value| {
            send(EnvMsg::CellEdited {
                env_id: env_id.clone(),
                name: name.clone(),
                value,
            })
        })
        .secure(secret)
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(VALUE_COLUMN)
        .style(move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised))
        .into()
}
