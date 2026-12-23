use iced::widget::{Space, column, row, text};
use iced::{Alignment, Element, Length};
use rustman_core::load::StoredLoadRun;

use super::{micros, send, when};
use crate::message::{LoadMsg, Message};
use crate::state::load::LoadState;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::{Surface, hairline};
use crate::ui::icons;
use crate::ui::theme::{ROW_HEIGHT, SPACE_MD, SPACE_XS, TEXT_SM, Tokens, UI_FONT_MEDIUM};

const ACTIONS: f32 = 170.0;

fn cell<'a>(words: String, portion: u16, color: iced::Color) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .color(color)
        .width(Length::FillPortion(portion))
        .into()
}

fn is_shown(load: &LoadState, run: &StoredLoadRun) -> bool {
    load.summary.is_some() && run.started_at == load.started_at
}

fn actions<'a>(
    load: &LoadState,
    run: &'a StoredLoadRun,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let link = |label: &'static str, message: LoadMsg| {
        button_on(t, Surface::Raised, label, Variant::Ghost, Size::Compact).on_press(send(message))
    };
    let mut buttons = row![Space::new().width(Length::Fill)]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
    if is_shown(load, run) {
        buttons = buttons.push(
            text("Shown above")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted),
        );
    } else {
        if load
            .compare
            .as_ref()
            .is_some_and(|other| other.id == run.id)
        {
            buttons = buttons.push(link("Stop comparing", LoadMsg::CompareCleared));
        } else if load.summary.is_some() {
            buttons = buttons.push(link("Compare", LoadMsg::CompareChosen(run.id.clone())));
        }
        buttons = buttons.push(link("Open", LoadMsg::PastRunOpened(run.id.clone())));
    }
    buttons.width(ACTIONS).into()
}

fn run_row<'a>(
    load: &LoadState,
    run: &'a StoredLoadRun,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let (icon, word, color) = if run.summary.passed() {
        (icons::check(), "Passed", t.on_raised.status.success)
    } else {
        (icons::close(), "Failed", t.on_raised.status.error)
    };
    row![
        cell(when(run.started_at), 3, t.text),
        row![
            icon.size(TEXT_SM).color(color),
            text(word).size(TEXT_SM).color(t.text)
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center)
        .width(Length::FillPortion(2)),
        cell(run.summary.requests.to_string(), 2, t.text),
        cell(format!("{:.1}", run.summary.rps), 2, t.text),
        cell(micros(run.summary.latency.p95_us), 2, t.text),
        actions(load, run, t),
    ]
    .spacing(SPACE_MD)
    .height(ROW_HEIGHT)
    .align_y(Alignment::Center)
    .into()
}

pub fn list<'a>(load: &'a LoadState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    if load.past_runs.is_empty() || load.is_running() {
        return None;
    }
    let muted = t.on_raised.text_muted;
    let head = row![
        text("Past runs")
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(t.text)
            .width(Length::FillPortion(3)),
        cell("Result".to_owned(), 2, muted),
        cell("Requests".to_owned(), 2, muted),
        cell("Per second".to_owned(), 2, muted),
        cell("p95".to_owned(), 2, muted),
        Space::new().width(ACTIONS),
    ]
    .spacing(SPACE_MD)
    .height(ROW_HEIGHT)
    .align_y(Alignment::Center);
    let rows = load
        .past_runs
        .iter()
        .fold(column![head, hairline(t)], |rows, run| {
            rows.push(run_row(load, run, t))
        });
    Some(rows.into())
}
