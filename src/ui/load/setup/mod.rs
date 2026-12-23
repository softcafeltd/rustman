use std::fmt;

use iced::widget::{Space, button, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Border, Color, Element, Length};

use super::{RUN_ID, send};
use crate::app::AppState;
use crate::domain::environment::AppEnvironment;
use crate::message::{LoadMsg, Message};
use crate::state::load::{LoadForm, LoadState, ProfileKind};
use crate::state::protection::{acknowledgement_label, is_unacknowledged};
use crate::ui::components::button::{Size, Variant, fixed};
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::components::segmented::{self, segmented};
use crate::ui::components::{Surface, field};
use crate::ui::icons::ICON_FONT;
use crate::ui::settings::switch;
use crate::ui::theme::{
    CONTROL_SM, HAIRLINE, LINE_SM, RADIUS_SM, SEGMENT_INSET, SPACE_LG, SPACE_MD, SPACE_XL,
    SPACE_XS, TEXT_CAPTION, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

const CHEVRON: char = '\u{e06d}';

#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    id: String,
    label: String,
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

const fn kind_label(kind: ProfileKind) -> &'static str {
    match kind {
        ProfileKind::Constant => "Steady",
        ProfileKind::Ramp => "Ramp",
        ProfileKind::Rate => "Fixed rate",
    }
}

const fn kind_hint(kind: ProfileKind) -> &'static str {
    match kind {
        ProfileKind::Constant => "The same number of users for the whole run.",
        ProfileKind::Ramp => "Users climb or fall to each stage's number over its time.",
        ProfileKind::Rate => "Requests start at a fixed rate, however slow the answers are.",
    }
}

pub fn panel_fill(t: &Tokens) -> Color {
    if t.sidebar == t.canvas {
        t.raised
    } else {
        t.sidebar
    }
}

fn labelled<'a>(
    t: &'static Tokens,
    label: &'static str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        text(label).size(TEXT_SM).font(UI_FONT_MEDIUM).color(t.text),
        control.into()
    ]
    .spacing(SPACE_XS)
    .width(Length::Fill)
    .into()
}

fn hint<'a>(t: &'static Tokens, words: &'a str) -> Element<'a, Message> {
    text(words)
        .size(TEXT_CAPTION)
        .line_height(line(LINE_SM))
        .color(t.on_raised.text_muted)
        .into()
}

fn input<'a>(
    t: &'static Tokens,
    placeholder: &'static str,
    value: &'a str,
    editable: bool,
    on_input: fn(String) -> LoadMsg,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .on_input_maybe(editable.then_some(move |v| send(on_input(v))))
        .size(TEXT_MD)
        .padding([6.0, 10.0])
        .width(Length::Fill)
        .style(move |_: &iced::Theme, status| field::field_on(t, status, Surface::Raised))
        .into()
}

fn profiles<'a>(t: &'static Tokens, chosen: ProfileKind, editable: bool) -> Element<'a, Message> {
    let segments = ProfileKind::ALL.into_iter().fold(
        row![].padding(SEGMENT_INSET).width(Length::Fill),
        |segments, kind| {
            let active = kind == chosen;
            segments.push(
                button(
                    container(text(kind_label(kind)).size(TEXT_SM).font(UI_FONT_MEDIUM))
                        .center(Length::Fill),
                )
                .height(CONTROL_SM)
                .width(Length::Fill)
                .padding(0)
                .on_press_maybe(editable.then_some(send(LoadMsg::ProfileChosen(kind))))
                .style(move |_, status| button::Style {
                    text_color: if active || status == button::Status::Hovered {
                        t.text
                    } else {
                        t.on_raised.text_muted
                    },
                    ..button::Style::default()
                }),
            )
        },
    );
    let panel = panel_fill(t);
    let colors = segmented::Colors {
        track: crate::ui::animation::mix(panel, t.text, 0.09),
        pill: if t.dark {
            crate::ui::animation::mix(panel, t.text, 0.24)
        } else {
            t.canvas
        },
        ..segmented::Colors::from_tokens(t)
    };
    let active = ProfileKind::ALL.iter().position(|kind| *kind == chosen);
    segmented(segments, active, colors, RADIUS_SM)
}

fn environment<'a>(
    state: &'a AppState,
    form: &'a LoadForm,
    t: &'static Tokens,
    editable: bool,
) -> Element<'a, Message> {
    let none = Choice {
        id: String::new(),
        label: "No environment".to_owned(),
    };
    let choices: Vec<Choice> = std::iter::once(none.clone())
        .chain(state.environments.iter().map(|env| Choice {
            id: env.id.clone(),
            label: env.name.clone(),
        }))
        .collect();
    let selected = choices
        .iter()
        .find(|choice| form.env_id.as_deref().unwrap_or_default() == choice.id)
        .cloned()
        .unwrap_or(none);
    if !editable {
        return container(
            text(selected.label)
                .size(TEXT_MD)
                .color(t.on_raised.text_muted),
        )
        .padding([6.0, 10.0])
        .width(Length::Fill)
        .style(move |_| container::Style {
            border: Border {
                color: field::field_border(t, Surface::Raised, false),
                width: HAIRLINE,
                radius: RADIUS_SM.into(),
            },
            ..container::Style::default()
        })
        .into();
    }
    pick_list(choices, Some(selected), |choice: Choice| {
        send(LoadMsg::EnvironmentChosen(choice.id))
    })
    .text_size(TEXT_MD)
    .padding([6.0, 10.0])
    .width(Length::Fill)
    .handle(pick_list::Handle::Static(pick_list::Icon {
        font: ICON_FONT,
        code_point: CHEVRON,
        size: Some(TEXT_MD.into()),
        line_height: text::LineHeight::default(),
        shaping: text::Shaping::Basic,
    }))
    .style(move |_, status| field::picker(t, status))
    .into()
}

fn shape<'a>(form: &'a LoadForm, t: &'static Tokens, editable: bool) -> Element<'a, Message> {
    let duration = || {
        labelled(
            t,
            "Duration",
            input(t, "30s", &form.duration, editable, LoadMsg::DurationChanged),
        )
    };
    match form.kind {
        ProfileKind::Constant => row![
            labelled(
                t,
                "Users",
                input(t, "10", &form.vus, editable, LoadMsg::UsersChanged)
            ),
            duration(),
        ]
        .spacing(SPACE_LG)
        .into(),
        ProfileKind::Ramp => column![
            labelled(
                t,
                "Stages",
                input(
                    t,
                    "10:30s, 50:1m, 0:30s",
                    &form.stages,
                    editable,
                    LoadMsg::StagesChanged,
                ),
            ),
            hint(t, "users:duration, separated by commas"),
        ]
        .spacing(SPACE_XS)
        .into(),
        ProfileKind::Rate => column![
            row![
                labelled(
                    t,
                    "Requests per second",
                    input(t, "50", &form.rps, editable, LoadMsg::RateChanged)
                ),
                duration(),
            ]
            .spacing(SPACE_LG),
            labelled(
                t,
                "Most users at once",
                input(t, "100", &form.max_vus, editable, LoadMsg::MaxUsersChanged)
            ),
        ]
        .spacing(SPACE_LG)
        .into(),
    }
}

pub fn fields<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let editable = !load.is_running();
    let form = &load.form;
    let protection = chosen_env(state, load)
        .filter(|env| env.protected && editable)
        .map(|env| {
            confirmation_checkbox(
                t,
                acknowledgement_label(&env.name),
                is_allowed(state, load),
                send(LoadMsg::ProtectionAcknowledged),
            )
        });
    let scripts: Element<'a, Message> = if editable {
        switch(t, form.scripts, send(LoadMsg::ScriptsToggled))
    } else {
        text(if form.scripts { "On" } else { "Off" })
            .size(TEXT_SM)
            .color(t.on_raised.text_muted)
            .into()
    };
    column![
        column![
            profiles(t, form.kind, editable),
            hint(t, kind_hint(form.kind)),
        ]
        .spacing(SPACE_MD),
        shape(form, t, editable),
        labelled(t, "Environment", environment(state, form, t, editable)),
        protection,
        column![
            labelled(
                t,
                "Pass when",
                input(
                    t,
                    "p95<500ms, error_rate<1%",
                    &form.thresholds,
                    editable,
                    LoadMsg::ThresholdsChanged,
                ),
            ),
            hint(
                t,
                "Any of p50, p90, p95, p99, avg, min, max, error_rate, rps, checks"
            ),
        ]
        .spacing(SPACE_XS),
        labelled(
            t,
            "Pause between requests (ms)",
            input(t, "0", &form.think, editable, LoadMsg::ThinkChanged)
        ),
        row![
            text("Run scripts")
                .size(TEXT_SM)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            Space::new().width(Length::Fill),
            scripts,
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_XL)
    .into()
}

fn chosen_env<'a>(state: &'a AppState, load: &LoadState) -> Option<&'a AppEnvironment> {
    let env_id = load.form.env_id.as_ref()?;
    state.environments.iter().find(|env| &env.id == env_id)
}

fn is_allowed(state: &AppState, load: &LoadState) -> bool {
    !chosen_env(state, load)
        .is_some_and(|env| is_unacknowledged(env, load.form.acknowledged_env.as_deref()))
}

pub fn problem(form: &LoadForm) -> Option<String> {
    form.profile()
        .err()
        .or_else(|| form.threshold_list().err())
        .or_else(|| form.think_time().err())
}

pub fn action<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    if load.is_running() {
        return fixed(t, "Stop", Variant::Secondary, Size::Large, Length::Fill)
            .on_press(send(LoadMsg::Stopped))
            .into();
    }
    let problem = problem(&load.form).or_else(|| load.error.clone());
    let can_run = is_allowed(state, load) && self::problem(&load.form).is_none();
    let label = if load.summary.is_some() {
        "Run again"
    } else {
        "Run"
    };
    column![
        problem.map(|words| {
            text(words)
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.on_raised.status.error)
        }),
        container(
            fixed(t, label, Variant::Primary, Size::Large, Length::Fill)
                .on_press_maybe(can_run.then_some(send(LoadMsg::Started)))
        )
        .id(RUN_ID),
    ]
    .spacing(SPACE_MD)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_that_cannot_run_says_why() {
        assert_eq!(problem(&LoadForm::default()), None);
        let bad = LoadForm {
            vus: "ten".into(),
            ..LoadForm::default()
        };
        assert!(problem(&bad).unwrap().contains("Users"));
        let bad = LoadForm {
            thresholds: "p95 fast".into(),
            ..LoadForm::default()
        };
        assert!(problem(&bad).is_some());
    }
}
