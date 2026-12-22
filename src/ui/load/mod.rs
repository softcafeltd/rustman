mod chart;

use std::fmt;

use iced::widget::{Canvas, Space, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::load::{LoadSummary, StoredLoadRun};

use crate::app::AppState;
use crate::domain::environment::AppEnvironment;
use crate::message::{LoadMsg, Message, ReportFormat};
use crate::state::load::{LoadPhase, LoadState, ProfileKind};
use crate::state::protection::{acknowledgement_label, is_unacknowledged};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::panel_style;
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::components::{Surface, field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::settings::switch;
use crate::ui::styles;
use crate::ui::theme::{
    SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD, TEXT_SM, TEXT_XL, Tokens,
    UI_FONT_MEDIUM,
};
use chart::Chart;

const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 700.0;
const SMALL_FIELD: f32 = 90.0;
const STAGES_FIELD: f32 = 250.0;
const THRESHOLDS_FIELD: f32 = 360.0;
const PICKER: f32 = 190.0;
const PAST_RUNS_PICKER: f32 = 250.0;
const CHART_HEIGHT: f32 = 130.0;

fn send(msg: LoadMsg) -> Message {
    Message::Load(msg)
}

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

impl fmt::Display for ProfileKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Constant => "Constant users",
            Self::Ramp => "Ramp users",
            Self::Rate => "Constant arrival rate",
        })
    }
}

fn when(started_at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(started_at).map_or_else(String::new, |at| {
        at.with_timezone(&chrono::Local)
            .format("%b %-d, %H:%M")
            .to_string()
    })
}

fn past_run_label(run: &StoredLoadRun) -> String {
    let verdict = if run.summary.passed() {
        "passed"
    } else {
        "failed"
    };
    format!(
        "{} · {} requests · {verdict}",
        when(run.started_at),
        run.summary.requests
    )
}

fn micros(us: u64) -> String {
    if us < 1_000 {
        format!("{us} µs")
    } else if us < 1_000_000 {
        format!("{:.1} ms", us as f64 / 1_000.0)
    } else {
        format!("{:.2} s", us as f64 / 1_000_000.0)
    }
}

fn labelled<'a>(
    t: &'static Tokens,
    label: &'static str,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![
        text(label).size(TEXT_SM).color(t.on_raised.text_muted),
        control.into()
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center)
    .into()
}

fn input<'a>(
    t: &'static Tokens,
    placeholder: &'static str,
    value: &'a str,
    width: f32,
    editable: bool,
    on_input: fn(String) -> LoadMsg,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .on_input_maybe(editable.then_some(move |v| send(on_input(v))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(width)
        .style(move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised))
        .into()
}

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(load) = &state.load else {
        return Space::new().into();
    };
    let close = icon_button(t, icons::close(), IconSize::Medium).on_press(send(LoadMsg::Closed));
    let head = row![
        text(format!("Load test {}", load.title))
            .size(TEXT_XL)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        Space::new().width(Length::Fill),
        tooltip::tooltip(t, close, "Close", Some("Esc".to_owned())),
    ]
    .align_y(Alignment::Center);
    let card = container(
        column![
            head,
            profile_bar(state, load, t),
            limits_bar(load, t),
            protection_bar(state, load, t),
            actions_bar(load, is_allowed(state, load), t),
            results(load, t)
        ]
        .spacing(SPACE_LG),
    )
    .padding(SPACE_XL)
    .width(Length::Fill)
    .max_width(WIDTH)
    .height(Length::Fill)
    .max_height(HEIGHT)
    .style(move |_| panel_style(t));
    crate::ui::widgets::overlay::modal_layer(card, send(LoadMsg::Closed), t.scrim, move |card| {
        container(card)
            .center(Length::Fill)
            .padding(SPACE_2XL)
            .into()
    })
}

fn picker<'a, T: Clone + PartialEq + fmt::Display + 'a>(
    choices: Vec<T>,
    selected: Option<T>,
    width: f32,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    pick_list(choices, selected, on_select)
        .text_size(TEXT_SM)
        .padding([5, 10])
        .style(styles::pick_list)
        .width(width)
        .into()
}

fn profile_bar<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let editable = !load.is_running();
    let form = &load.form;
    let kind = picker(ProfileKind::ALL.to_vec(), Some(form.kind), PICKER, |k| {
        send(LoadMsg::ProfileChosen(k))
    });
    let mut bar = row![labelled(t, "Profile", kind)];
    bar = match form.kind {
        ProfileKind::Constant => bar
            .push(labelled(
                t,
                "Users",
                input(
                    t,
                    "10",
                    &form.vus,
                    SMALL_FIELD,
                    editable,
                    LoadMsg::UsersChanged,
                ),
            ))
            .push(labelled(
                t,
                "Duration",
                input(
                    t,
                    "30s",
                    &form.duration,
                    SMALL_FIELD,
                    editable,
                    LoadMsg::DurationChanged,
                ),
            )),
        ProfileKind::Ramp => bar.push(labelled(
            t,
            "Stages (users:duration)",
            input(
                t,
                "10:30s, 50:1m, 0:30s",
                &form.stages,
                STAGES_FIELD,
                editable,
                LoadMsg::StagesChanged,
            ),
        )),
        ProfileKind::Rate => bar
            .push(labelled(
                t,
                "Requests per second",
                input(
                    t,
                    "50",
                    &form.rps,
                    SMALL_FIELD,
                    editable,
                    LoadMsg::RateChanged,
                ),
            ))
            .push(labelled(
                t,
                "Duration",
                input(
                    t,
                    "30s",
                    &form.duration,
                    SMALL_FIELD,
                    editable,
                    LoadMsg::DurationChanged,
                ),
            ))
            .push(labelled(
                t,
                "Most users",
                input(
                    t,
                    "100",
                    &form.max_vus,
                    SMALL_FIELD,
                    editable,
                    LoadMsg::MaxUsersChanged,
                ),
            )),
    };
    let none = Choice {
        id: String::new(),
        label: "No environment".to_owned(),
    };
    let mut choices = vec![none.clone()];
    choices.extend(state.environments.iter().map(|e| Choice {
        id: e.id.clone(),
        label: e.name.clone(),
    }));
    let selected = choices
        .iter()
        .find(|c| form.env_id.as_deref().unwrap_or_default() == c.id)
        .cloned()
        .unwrap_or(none);
    let environment = picker(choices, Some(selected), PICKER, |c: Choice| {
        send(LoadMsg::EnvironmentChosen(c.id))
    });
    bar.push(labelled(t, "Environment", environment))
        .spacing(SPACE_XL)
        .align_y(Alignment::Center)
        .wrap()
        .into()
}

fn limits_bar<'a>(load: &'a LoadState, t: &'static Tokens) -> Element<'a, Message> {
    let editable = !load.is_running();
    let form = &load.form;
    row![
        labelled(
            t,
            "Think time (ms)",
            input(
                t,
                "0",
                &form.think,
                SMALL_FIELD,
                editable,
                LoadMsg::ThinkChanged
            )
        ),
        labelled(
            t,
            "Thresholds",
            input(
                t,
                "p95<500ms, error_rate<1%",
                &form.thresholds,
                THRESHOLDS_FIELD,
                editable,
                LoadMsg::ThresholdsChanged
            ),
        ),
        labelled(
            t,
            "Run scripts",
            switch(t, form.scripts, send(LoadMsg::ScriptsToggled))
        ),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center)
    .wrap()
    .into()
}

fn chosen_env<'a>(state: &'a AppState, load: &LoadState) -> Option<&'a AppEnvironment> {
    let env_id = load.form.env_id.as_ref()?;
    state.environments.iter().find(|e| &e.id == env_id)
}

fn is_allowed(state: &AppState, load: &LoadState) -> bool {
    !chosen_env(state, load)
        .is_some_and(|env| is_unacknowledged(env, load.form.acknowledged_env.as_deref()))
}

fn protection_bar<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Option<Element<'a, Message>> {
    let env = chosen_env(state, load).filter(|env| env.protected)?;
    Some(confirmation_checkbox(
        t,
        acknowledgement_label(&env.name),
        is_allowed(state, load),
        send(LoadMsg::ProtectionAcknowledged),
    ))
}

fn status_line(load: &LoadState) -> String {
    if let Some(error) = &load.error {
        return error.clone();
    }
    let count = load.requests.len();
    match (load.phase, &load.summary) {
        (LoadPhase::Ready, _) => {
            format!("{count} request{} ready", if count == 1 { "" } else { "s" })
        }
        (LoadPhase::Running, _) => {
            format!("Running · {} s", load.series.last().map_or(0, |s| s.second))
        }
        (LoadPhase::Finished, Some(summary)) if summary.stopped_early => "Stopped early".to_owned(),
        (LoadPhase::Finished, Some(summary)) if summary.passed() => {
            "Done · all thresholds passed".to_owned()
        }
        (LoadPhase::Finished, Some(_)) => "Done · a threshold failed".to_owned(),
        (LoadPhase::Finished, None) => "Done".to_owned(),
    }
}

fn actions_bar<'a>(load: &'a LoadState, allowed: bool, t: &'static Tokens) -> Element<'a, Message> {
    let can_export = load.summary.is_some() && !load.is_running();
    let main: Element<'a, Message> = if load.is_running() {
        button_on(
            t,
            Surface::Raised,
            "Stop",
            Variant::Secondary,
            Size::Regular,
        )
        .on_press(send(LoadMsg::Stopped))
        .into()
    } else {
        let label = if load.summary.is_some() {
            "Run again"
        } else {
            "Run"
        };
        button_on(t, Surface::Raised, label, Variant::Primary, Size::Regular)
            .on_press_maybe(allowed.then_some(send(LoadMsg::Started)))
            .into()
    };
    let past: Vec<Choice> = load
        .past_runs
        .iter()
        .map(|run| Choice {
            id: run.id.clone(),
            label: past_run_label(run),
        })
        .collect();
    let past_runs = pick_list(past, None::<Choice>, |c: Choice| {
        send(LoadMsg::PastRunOpened(c.id))
    })
    .placeholder(match load.past_runs.len() {
        0 => "None saved yet".to_owned(),
        count => format!("{count} saved"),
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .style(styles::pick_list)
    .width(PAST_RUNS_PICKER);
    let compare: Element<'a, Message> = match &load.compare {
        Some(run) => row![
            text(format!("Against {}", when(run.started_at)))
                .size(TEXT_SM)
                .color(t.text),
            button_on(t, Surface::Raised, "Clear", Variant::Ghost, Size::Regular)
                .on_press(send(LoadMsg::CompareCleared)),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into(),
        None => {
            let choices: Vec<Choice> = load
                .past_runs
                .iter()
                .map(|run| Choice {
                    id: run.id.clone(),
                    label: past_run_label(run),
                })
                .collect();
            pick_list(choices, None::<Choice>, |c: Choice| {
                send(LoadMsg::CompareChosen(c.id))
            })
            .placeholder("Compare with…".to_owned())
            .text_size(TEXT_SM)
            .padding([5, 10])
            .style(styles::pick_list)
            .width(PAST_RUNS_PICKER)
            .into()
        }
    };
    let failing = load.error.is_some();
    column![
        row![
            text(status_line(load)).size(TEXT_MD).color(if failing {
                t.status.error
            } else {
                t.text
            }),
            Space::new().width(Length::Fill),
            text("Save report")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted),
            button_on(t, Surface::Raised, "JSON", Variant::Ghost, Size::Regular).on_press_maybe(
                can_export.then_some(send(LoadMsg::ExportRequested(ReportFormat::Json)))
            ),
            button_on(t, Surface::Raised, "HTML", Variant::Ghost, Size::Regular).on_press_maybe(
                can_export.then_some(send(LoadMsg::ExportRequested(ReportFormat::Html)))
            ),
            main,
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
        row![
            labelled(t, "Past runs", past_runs),
            labelled(t, "Compare", compare)
        ]
        .spacing(SPACE_XL)
        .align_y(Alignment::Center),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn charts<'a>(load: &LoadState, t: &'static Tokens) -> Element<'a, Message> {
    let make =
        |title: &'static str, unit: &'static str, line, values: Vec<f32>| -> Element<'a, Message> {
            Canvas::new(Chart {
                title,
                values,
                unit,
                line,
                grid: t.border,
                text: t.text,
                muted: t.text_muted,
            })
            .width(Length::FillPortion(1))
            .height(CHART_HEIGHT)
            .into()
        };
    let per_second: Vec<f32> = load.series.iter().map(|s| s.requests as f32).collect();
    let p95: Vec<f32> = load
        .series
        .iter()
        .map(|s| s.p95_us as f32 / 1000.0)
        .collect();
    let errors: Vec<f32> = load
        .series
        .iter()
        .map(|s| {
            if s.requests == 0 {
                0.0
            } else {
                s.errors as f32 * 100.0 / s.requests as f32
            }
        })
        .collect();
    row![
        make("Requests per second", "req/s", t.accent, per_second),
        make("p95 latency", "ms", t.status.client_error, p95),
        make("Errors", "%", t.status.error, errors),
    ]
    .spacing(SPACE_XL)
    .into()
}

fn tile<'a>(t: &'static Tokens, label: &'static str, value: String) -> Element<'a, Message> {
    column![
        text(label).size(TEXT_SM).color(t.on_raised.text_muted),
        text(value).size(TEXT_XL).font(UI_FONT_MEDIUM).color(t.text),
    ]
    .spacing(SPACE_XS)
    .width(Length::FillPortion(1))
    .into()
}

fn tiles<'a>(t: &'static Tokens, summary: &LoadSummary) -> Element<'a, Message> {
    row![
        tile(t, "Requests", summary.requests.to_string()),
        tile(t, "Per second", format!("{:.1}", summary.rps)),
        tile(
            t,
            "Failed",
            format!("{} ({:.2} %)", summary.errors, summary.error_rate * 100.0)
        ),
        tile(t, "p50", micros(summary.latency.p50_us)),
        tile(t, "p95", micros(summary.latency.p95_us)),
        tile(t, "p99", micros(summary.latency.p99_us)),
    ]
    .spacing(SPACE_XL)
    .into()
}

fn cell<'a>(t: &'static Tokens, value: String, width: Length) -> Element<'a, Message> {
    text(value).size(TEXT_SM).color(t.text).width(width).into()
}

fn requests_table<'a>(t: &'static Tokens, summary: &LoadSummary) -> Element<'a, Message> {
    let mut rows = column![
        row![
            text("Request")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(4)),
            text("Count")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(1)),
            text("Failed")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(1)),
            text("p50")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(1)),
            text("p95")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(1)),
            text("p99")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted)
                .width(Length::FillPortion(1)),
        ]
        .spacing(SPACE_MD)
    ]
    .spacing(SPACE_XS);
    for request in &summary.per_request {
        rows = rows.push(
            row![
                cell(t, request.name.clone(), Length::FillPortion(4)),
                cell(t, request.requests.to_string(), Length::FillPortion(1)),
                cell(t, request.errors.to_string(), Length::FillPortion(1)),
                cell(t, micros(request.latency.p50_us), Length::FillPortion(1)),
                cell(t, micros(request.latency.p95_us), Length::FillPortion(1)),
                cell(t, micros(request.latency.p99_us), Length::FillPortion(1)),
            ]
            .spacing(SPACE_MD),
        );
    }
    rows.into()
}

fn thresholds_block<'a>(t: &'static Tokens, summary: &LoadSummary) -> Element<'a, Message> {
    let mut rows = column![].spacing(SPACE_XS);
    for result in &summary.thresholds {
        let (mark, color) = if result.passed {
            ("Passed", t.status.success)
        } else {
            ("Failed", t.status.error)
        };
        rows = rows.push(
            row![
                text(mark).size(TEXT_SM).color(color).width(60),
                text(result.text.clone())
                    .size(TEXT_SM)
                    .color(t.text)
                    .width(Length::FillPortion(2)),
                text(format!("measured {:.2}", result.actual))
                    .size(TEXT_SM)
                    .color(t.text_muted)
                    .width(Length::FillPortion(1)),
            ]
            .spacing(SPACE_MD),
        );
    }
    rows.into()
}

fn comparison<'a>(
    t: &'static Tokens,
    now: &LoadSummary,
    then: &LoadSummary,
) -> Element<'a, Message> {
    let line = |label: &'static str, a: String, b: String| -> Element<'a, Message> {
        row![
            cell(t, label.to_owned(), Length::FillPortion(2)),
            cell(t, a, Length::FillPortion(2)),
            cell(t, b, Length::FillPortion(2)),
        ]
        .spacing(SPACE_MD)
        .into()
    };
    column![
        line("", "This run".to_owned(), "Compared run".to_owned()),
        line(
            "Requests",
            now.requests.to_string(),
            then.requests.to_string()
        ),
        line(
            "Per second",
            format!("{:.1}", now.rps),
            format!("{:.1}", then.rps)
        ),
        line(
            "Failed",
            format!("{:.2} %", now.error_rate * 100.0),
            format!("{:.2} %", then.error_rate * 100.0)
        ),
        line(
            "p50",
            micros(now.latency.p50_us),
            micros(then.latency.p50_us)
        ),
        line(
            "p95",
            micros(now.latency.p95_us),
            micros(then.latency.p95_us)
        ),
        line(
            "p99",
            micros(now.latency.p99_us),
            micros(then.latency.p99_us)
        ),
    ]
    .spacing(SPACE_XS)
    .into()
}

fn heading<'a>(t: &'static Tokens, label: &'static str) -> Element<'a, Message> {
    text(label)
        .size(TEXT_SM)
        .font(UI_FONT_MEDIUM)
        .color(t.on_raised.text_muted)
        .into()
}

fn results<'a>(load: &'a LoadState, t: &'static Tokens) -> Element<'a, Message> {
    let mut body = column![charts(load, t)].spacing(SPACE_LG);
    if let Some(summary) = &load.summary {
        body = body.push(tiles(t, summary));
        if !summary.thresholds.is_empty() {
            body = body.push(
                column![heading(t, "Thresholds"), thresholds_block(t, summary)].spacing(SPACE_XS),
            );
        }
        if let Some(other) = &load.compare {
            body = body.push(
                column![
                    heading(t, "Comparison"),
                    comparison(t, summary, &other.summary)
                ]
                .spacing(SPACE_XS),
            );
        }
        body = body
            .push(column![heading(t, "Requests"), requests_table(t, summary)].spacing(SPACE_XS));
    } else if load.series.is_empty() {
        body = body.push(
            text("Set the profile and press Run. Charts fill in once a second while it runs.")
                .size(TEXT_SM)
                .color(t.text_muted),
        );
    }
    container(scroll::vertical(t, body))
        .height(Length::Fill)
        .into()
}
