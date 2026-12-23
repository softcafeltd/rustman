//! The collection runner page: options, the requests of the run with how
//! each went, and the details of the selected one.

use std::fmt;

use iced::widget::{Space, button, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding};

use rustman_core::batch::BaselineMode;
use rustman_core::diff::Change;
use rustman_core::past_run::RunHeader;

use crate::app::AppState;
use crate::domain::environment::AppEnvironment;
use crate::message::{Message, ReportFormat, RunnerMsg};
use crate::state::protection::{acknowledgement_label, is_unacknowledged};
use crate::state::runner::{RunItem, RunPhase, RunResult, RunnerState};
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::panel_style;
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::components::{Surface, field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::settings::switch;
use crate::ui::theme::{
    HAIRLINE, LINE_MD, MONO, RADIUS_SM, SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS,
    TEXT_CAPTION, TEXT_MD, TEXT_SM, TEXT_XL, Tokens, UI_FONT_MEDIUM, line,
};

const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 680.0;
const LIST_WIDTH: f32 = 380.0;
const SMALL_FIELD: f32 = 90.0;
const FILTER_FIELD: f32 = 180.0;
const ENV_PICKER: f32 = 180.0;
const BASELINE_PICKER: f32 = 190.0;
const PAST_RUNS_PICKER: f32 = 230.0;
const RULE_FIELD: f32 = 230.0;
const DIFF_LINES_SHOWN: usize = 120;

fn send(msg: RunnerMsg) -> Message {
    Message::Runner(msg)
}

/// An environment in the picker, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EnvChoice {
    id: String,
    name: String,
}

impl fmt::Display for EnvChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// A saved run in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PastRunChoice {
    id: String,
    label: String,
}

impl fmt::Display for PastRunChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn past_run_label(run: &RunHeader) -> String {
    let when =
        chrono::DateTime::from_timestamp_millis(run.started_at).map_or_else(String::new, |at| {
            at.with_timezone(&chrono::Local)
                .format("%b %-d, %H:%M")
                .to_string()
        });
    let summary = &run.summary;
    if summary.failed == 0 {
        format!("{when} · all {} passed", summary.total)
    } else {
        format!("{when} · {} of {} failed", summary.failed, summary.total)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BaselineChoice(BaselineMode);

impl fmt::Display for BaselineChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            BaselineMode::Off => "Off",
            BaselineMode::Record => "Record responses",
            BaselineMode::Check => "Compare with recorded",
        })
    }
}

const BASELINE_CHOICES: [BaselineChoice; 3] = [
    BaselineChoice(BaselineMode::Off),
    BaselineChoice(BaselineMode::Record),
    BaselineChoice(BaselineMode::Check),
];

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(runner) = &state.runner else {
        return Space::new().into();
    };
    let close = icon_button(t, icons::close(), IconSize::Medium).on_press(send(RunnerMsg::Closed));
    let head = row![
        text(format!("Run {}", runner.title))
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
            options_bar(state, runner, t),
            baseline_rules_bar(state, runner, t),
            protection_bar(state, runner, t),
            actions_bar(runner, protected_env(state, runner).is_none(), t),
            row![list(runner, t), detail(runner, t)]
                .spacing(SPACE_LG)
                .height(Length::Fill),
        ]
        .spacing(SPACE_LG),
    )
    .padding(SPACE_XL)
    .width(Length::Fill)
    .max_width(WIDTH)
    .height(Length::Fill)
    .max_height(HEIGHT)
    .style(move |_| panel_style(t));
    crate::ui::widgets::overlay::modal_layer(card, send(RunnerMsg::Closed), t.scrim, move |card| {
        container(card)
            .center(Length::Fill)
            .padding(SPACE_2XL)
            .into()
    })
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

fn options_bar<'a>(
    state: &'a AppState,
    runner: &'a RunnerState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let editable = !runner.is_running();
    let none = EnvChoice {
        id: String::new(),
        name: "No environment".to_owned(),
    };
    let mut choices = vec![none.clone()];
    choices.extend(state.environments.iter().map(|e| EnvChoice {
        id: e.id.clone(),
        name: e.name.clone(),
    }));
    let selected = choices
        .iter()
        .find(|c| runner.options.env_id.as_deref().unwrap_or_default() == c.id)
        .cloned()
        .unwrap_or(none);
    let environment = pick_list(choices, Some(selected), |c: EnvChoice| {
        send(RunnerMsg::EnvironmentChosen(c.id))
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .style(move |_, s| field::picker(t, s))
    .width(ENV_PICKER);
    let baseline = pick_list(
        BASELINE_CHOICES,
        Some(BaselineChoice(runner.options.baseline)),
        |c: BaselineChoice| send(RunnerMsg::BaselineChosen(c.0)),
    )
    .text_size(TEXT_SM)
    .padding([5, 10])
    .style(move |_, s| field::picker(t, s))
    .width(BASELINE_PICKER);
    let past_choices: Vec<PastRunChoice> = runner
        .past_runs
        .iter()
        .map(|run| PastRunChoice {
            id: run.id.clone(),
            label: past_run_label(run),
        })
        .collect();
    let past_runs = pick_list(past_choices, None::<PastRunChoice>, |c: PastRunChoice| {
        send(RunnerMsg::PastRunOpened(c.id))
    })
    .placeholder(match runner.past_runs.len() {
        0 => "None saved yet".to_owned(),
        count => format!("{count} saved"),
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .style(move |_, s| field::picker(t, s))
    .width(PAST_RUNS_PICKER);
    let field_style = move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised);
    let delay = text_input("0", &runner.options.delay_text)
        .on_input_maybe(editable.then_some(|v| send(RunnerMsg::DelayChanged(v))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(SMALL_FIELD)
        .style(field_style);
    let filter = text_input("Name contains", &runner.options.filter)
        .on_input_maybe(editable.then_some(|v| send(RunnerMsg::FilterChanged(v))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(FILTER_FIELD)
        .style(field_style);
    let data: Element<'a, Message> = match &runner.options.data {
        None => button_on(
            t,
            Surface::Raised,
            "Choose file…",
            Variant::Secondary,
            Size::Regular,
        )
        .on_press_maybe(editable.then_some(send(RunnerMsg::DataPick)))
        .into(),
        Some(file) => row![
            text(format!("{} · {} rows", file.name, file.rows.len()))
                .size(TEXT_SM)
                .color(t.text),
            button_on(t, Surface::Raised, "Clear", Variant::Ghost, Size::Regular)
                .on_press_maybe(editable.then_some(send(RunnerMsg::DataCleared))),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into(),
    };
    row![
        labelled(t, "Past runs", past_runs),
        labelled(t, "Environment", environment),
        labelled(t, "Baseline", baseline),
        labelled(t, "Data file (CSV or JSON)", data),
        labelled(t, "Delay (ms)", delay),
        labelled(t, "Only", filter),
        labelled(
            t,
            "Stop at first failure",
            switch(
                t,
                runner.options.stop_on_failure,
                send(RunnerMsg::StopOnFailureToggled)
            )
        ),
        labelled(
            t,
            "Keep variable changes",
            switch(
                t,
                runner.options.keep_changes,
                send(RunnerMsg::KeepChangesToggled)
            )
        ),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center)
    .wrap()
    .into()
}

fn baseline_rules_bar<'a>(
    state: &'a AppState,
    runner: &'a RunnerState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    if runner.options.baseline == BaselineMode::Off {
        return Space::new().into();
    }
    let editable = !runner.is_running();
    let field_style = move |_: &iced::Theme, s| field::field_on(t, s, Surface::Raised);
    let paths = text_input("$.id, $.items[*].createdAt", &runner.ignore_paths_text)
        .on_input_maybe(editable.then_some(|v| send(RunnerMsg::IgnorePathsChanged(v))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(RULE_FIELD)
        .style(field_style);
    let headers = text_input("x-trace-id, etag", &runner.ignore_headers_text)
        .on_input_maybe(editable.then_some(|v| send(RunnerMsg::IgnoreHeadersChanged(v))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(RULE_FIELD)
        .style(field_style);
    let compare_headers = state
        .collections
        .iter()
        .find(|c| c.id == runner.collection_id)
        .is_some_and(|c| c.baseline_rules.compare_headers);
    row![
        labelled(t, "Ignore body paths", paths),
        labelled(t, "Ignore headers", headers),
        labelled(
            t,
            "Compare headers",
            switch(t, compare_headers, send(RunnerMsg::CompareHeadersToggled))
        ),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center)
    .wrap()
    .into()
}

fn protected_env<'a>(state: &'a AppState, runner: &RunnerState) -> Option<&'a AppEnvironment> {
    let env_id = runner.options.env_id.as_ref()?;
    let env = state.environments.iter().find(|e| &e.id == env_id)?;
    is_unacknowledged(env, runner.options.acknowledged_env.as_deref()).then_some(env)
}

fn protection_bar<'a>(
    state: &'a AppState,
    runner: &'a RunnerState,
    t: &'static Tokens,
) -> Option<Element<'a, Message>> {
    let env = state
        .environments
        .iter()
        .find(|e| e.protected && runner.options.env_id.as_ref() == Some(&e.id))?;
    Some(confirmation_checkbox(
        t,
        acknowledgement_label(&env.name),
        !is_unacknowledged(env, runner.options.acknowledged_env.as_deref()),
        send(RunnerMsg::ProtectionAcknowledged),
    ))
}

fn summary(runner: &RunnerState) -> String {
    let shown = runner.shown().len();
    let (sent, failed) = runner.counts();
    let state = match runner.phase {
        RunPhase::Ready => {
            return format!(
                "{shown} request{} ready to run",
                if shown == 1 { "" } else { "s" }
            );
        }
        RunPhase::Running => "Running",
        RunPhase::Stopped => "Stopped",
        RunPhase::Finished => "Done",
    };
    let note = runner
        .note
        .as_ref()
        .map_or_else(String::new, |note| format!(" · {note}"));
    format!("{state}: {sent} sent, {failed} failed{note}")
}

fn actions_bar<'a>(
    runner: &'a RunnerState,
    allowed: bool,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let (_, failed) = runner.counts();
    let has_results = runner.items.iter().any(|i| i.result.is_some());
    let can_export = has_results && !runner.is_running();
    let main: Element<'a, Message> = if runner.is_running() {
        button_on(
            t,
            Surface::Raised,
            "Stop",
            Variant::Secondary,
            Size::Regular,
        )
        .on_press(send(RunnerMsg::Stopped))
        .into()
    } else {
        let label = if has_results { "Run again" } else { "Run" };
        button_on(t, Surface::Raised, label, Variant::Primary, Size::Regular)
            .on_press_maybe(
                (allowed && !runner.shown().is_empty()).then_some(send(RunnerMsg::Started)),
            )
            .into()
    };
    row![
        text(summary(runner)).size(TEXT_MD).color(t.text),
        Space::new().width(Length::Fill),
        text("Save report")
            .size(TEXT_SM)
            .color(t.on_raised.text_muted),
        button_on(t, Surface::Raised, "JSON", Variant::Ghost, Size::Regular).on_press_maybe(
            can_export.then_some(send(RunnerMsg::ExportRequested(ReportFormat::Json)))
        ),
        button_on(t, Surface::Raised, "JUnit", Variant::Ghost, Size::Regular).on_press_maybe(
            can_export.then_some(send(RunnerMsg::ExportRequested(ReportFormat::Junit)))
        ),
        button_on(t, Surface::Raised, "HTML", Variant::Ghost, Size::Regular).on_press_maybe(
            can_export.then_some(send(RunnerMsg::ExportRequested(ReportFormat::Html)))
        ),
        button_on(t, Surface::Raised, "HAR", Variant::Ghost, Size::Regular).on_press_maybe(
            can_export.then_some(send(RunnerMsg::ExportRequested(ReportFormat::Har)))
        ),
        button_on(
            t,
            Surface::Raised,
            "Run failed again",
            Variant::Secondary,
            Size::Regular
        )
        .on_press_maybe(
            (allowed && failed > 0 && !runner.is_running()).then_some(send(RunnerMsg::FailedRerun))
        ),
        main,
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn status_color(t: &Tokens, result: Option<&RunResult>, running: bool) -> iced::Color {
    match result {
        _ if running => t.accent_text,
        None => t.text_subtle,
        Some(r) if r.outcome.skipped => t.text_subtle,
        Some(r) if r.outcome.passed => t.status.success,
        Some(r) if r.outcome.status >= 400 && r.outcome.status < 500 => t.status.client_error,
        Some(_) => t.status.error,
    }
}

fn baseline_color(t: &Tokens, item: &RunItem) -> iced::Color {
    match item
        .result
        .as_ref()
        .and_then(|r| r.baseline.as_ref())
        .map(|step| &step.result)
    {
        Some(Some(result)) if result.is_match() => t.status.success,
        Some(Some(_) | None) if baseline_badge(item) == "≠" => t.status.error,
        _ => t.text_muted,
    }
}

fn item_name(item: &RunItem) -> String {
    match item.iteration {
        Some(row) => format!("#{} {}", row + 1, item.name),
        None => item.name.clone(),
    }
}

fn baseline_badge(item: &RunItem) -> &'static str {
    match item.result.as_ref().and_then(|r| r.baseline.as_ref()) {
        Some(step) => match &step.result {
            Some(result) if result.is_match() => "=",
            Some(_) => "≠",
            None => "·",
        },
        None => "",
    }
}

fn status_label(item: &RunItem) -> String {
    match &item.result {
        _ if item.running => "…".to_owned(),
        None => "–".to_owned(),
        Some(r) if r.outcome.skipped => "Skipped by script".to_owned(),
        Some(r) if r.outcome.status == 0 => "ERR".to_owned(),
        Some(r) => r.outcome.status.to_string(),
    }
}

fn list<'a>(runner: &'a RunnerState, t: &'static Tokens) -> Element<'a, Message> {
    let mut rows = column![].spacing(HAIRLINE);
    for index in runner.shown() {
        let item = &runner.items[index];
        let color = status_color(t, item.result.as_deref(), item.running);
        let tests = item.result.as_ref().map(|r| {
            let passed = r.outcome.tests.iter().filter(|t| t.passed).count();
            (passed, r.outcome.tests.len())
        });
        let tries = item
            .result
            .as_ref()
            .filter(|r| r.outcome.attempts > 1)
            .map_or_else(String::new, |r| {
                format!(
                    " · {}/{} tries",
                    r.outcome.attempts,
                    item.attempts_allowed.max(r.outcome.attempts)
                )
            });
        let meta = match (&item.result, tests) {
            (Some(r), Some((passed, total))) if total > 0 => {
                format!(
                    "{} ms · {passed}/{total} tests{tries}",
                    r.outcome.duration_ms
                )
            }
            (Some(r), _) => format!("{} ms{tries}", r.outcome.duration_ms),
            (None, _) => String::new(),
        };
        let selected = runner.selected == Some(index);
        let line_row = row![
            container(
                text(status_label(item))
                    .size(TEXT_SM)
                    .font(MONO)
                    .color(color)
            )
            .width(36),
            text(item.method)
                .size(TEXT_CAPTION)
                .font(MONO)
                .color(t.text_muted)
                .width(52),
            text(item_name(item))
                .size(TEXT_SM)
                .color(t.text)
                .width(Length::Fill),
            text(baseline_badge(item))
                .size(TEXT_SM)
                .font(MONO)
                .color(baseline_color(t, item)),
            text(meta).size(TEXT_CAPTION).color(t.text_muted),
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center);
        rows = rows.push(
            button(line_row)
                .padding([SPACE_XS + 1.0, SPACE_MD])
                .width(Length::Fill)
                .on_press(send(RunnerMsg::Selected(index)))
                .style(move |_, status| button::Style {
                    background: (selected || matches!(status, button::Status::Hovered))
                        .then_some(Background::Color(t.surface)),
                    text_color: t.text,
                    border: Border {
                        radius: RADIUS_SM.into(),
                        ..Border::default()
                    },
                    ..Default::default()
                }),
        );
    }
    if runner.items.is_empty() {
        rows = rows.push(
            text("This has no requests to run.")
                .size(TEXT_SM)
                .color(t.text_muted),
        );
    }
    container(scroll::vertical(t, rows))
        .width(LIST_WIDTH)
        .height(Length::Fill)
        .into()
}

fn block<'a>(
    t: &'static Tokens,
    heading: &'static str,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    column![
        text(heading)
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(t.on_raised.text_muted),
        body
    ]
    .spacing(SPACE_XS)
    .into()
}

fn mono<'a>(t: &'static Tokens, s: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(s)
        .size(TEXT_SM)
        .line_height(line(LINE_MD))
        .font(MONO)
        .color(t.text)
        .into()
}

fn baseline_block<'a>(
    t: &'static Tokens,
    index: usize,
    result: &'a RunResult,
) -> Option<Element<'a, Message>> {
    let step = result.baseline.as_ref()?;
    let Some(found) = &step.result else {
        return Some(block(
            t,
            "Baseline",
            text("Recorded as the baseline for this request.")
                .size(TEXT_SM)
                .color(t.text)
                .into(),
        ));
    };
    if found.is_match() {
        return Some(block(
            t,
            "Baseline",
            text("Matches the recorded response.")
                .size(TEXT_SM)
                .color(t.status.success)
                .into(),
        ));
    }
    let mut body =
        column![text(found.summary()).size(TEXT_SM).color(t.status.error)].spacing(SPACE_XS);
    for diff in &found.header_diffs {
        let was = diff.expected.as_deref().unwrap_or("(missing)");
        let now = diff.actual.as_deref().unwrap_or("(missing)");
        body = body.push(mono(t, format!("{}: {was} -> {now}", diff.name)));
    }
    if let Some(diff) = &found.body_diff {
        let mut lines = column![].spacing(0);
        let changed = diff.lines.iter().filter(|l| l.change != Change::Equal);
        for line in changed.take(DIFF_LINES_SHOWN) {
            let (mark, color) = match line.change {
                Change::Insert => ('+', t.status.success),
                _ => ('-', t.status.error),
            };
            lines = lines.push(
                text(format!("{mark} {}", line.text))
                    .size(TEXT_SM)
                    .font(MONO)
                    .color(color),
            );
        }
        let hidden = diff.added + diff.removed;
        if hidden > DIFF_LINES_SHOWN {
            lines = lines.push(
                text(format!(
                    "… {} more changed lines",
                    hidden - DIFF_LINES_SHOWN
                ))
                .size(TEXT_SM)
                .color(t.text_muted),
            );
        }
        body = body.push(lines);
    }
    body = body.push(
        button_on(
            t,
            Surface::Raised,
            "Accept this response as the baseline",
            Variant::Secondary,
            Size::Regular,
        )
        .on_press(send(RunnerMsg::BaselineAccepted(index))),
    );
    Some(block(t, "Baseline", body.into()))
}

fn detail<'a>(runner: &'a RunnerState, t: &'static Tokens) -> Element<'a, Message> {
    let Some(item) = runner.selected.and_then(|i| runner.items.get(i)) else {
        let hint = if runner.items.iter().any(|i| i.result.is_some()) {
            "Pick a request on the left to see how it went."
        } else {
            "Run the requests to see their status, tests and responses here."
        };
        return container(text(hint).size(TEXT_SM).color(t.text_muted))
            .center(Length::Fill)
            .into();
    };
    let Some(result) = &item.result else {
        let note = if item.running {
            "Sending…"
        } else {
            "Not sent in this run."
        };
        return container(text(note).size(TEXT_SM).color(t.text_muted))
            .center(Length::Fill)
            .into();
    };
    let outcome = &result.outcome;
    let status = if outcome.status == 0 {
        "No response".to_owned()
    } else {
        format!("{} · {} ms", outcome.status, outcome.duration_ms)
    };
    let mut content = column![
        text(item_name(item))
            .size(TEXT_MD)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        mono(t, format!("{} {}", outcome.method, outcome.url)),
        text(status)
            .size(TEXT_SM)
            .color(status_color(t, Some(result), false)),
    ]
    .spacing(SPACE_MD);
    if let Some(error) = &outcome.error {
        content = content.push(text(error.as_str()).size(TEXT_SM).color(t.status.error));
    }
    if !outcome.unresolved.is_empty() {
        let names = outcome
            .unresolved
            .iter()
            .map(|n| format!("{{{{{n}}}}}"))
            .collect::<Vec<_>>()
            .join(", ");
        content = content.push(
            text(format!("Sent as written, not defined: {names}"))
                .size(TEXT_SM)
                .color(t.status.warning),
        );
    }
    if !outcome.tests.is_empty() {
        let mut tests = column![].spacing(2);
        for test in &outcome.tests {
            let (mark, color) = if test.passed {
                ("Pass", t.status.success)
            } else {
                ("Fail", t.status.error)
            };
            tests = tests.push(
                row![
                    text(mark).size(TEXT_SM).color(color).width(40),
                    text(test.name.as_str()).size(TEXT_SM).color(t.text)
                ]
                .spacing(SPACE_XS),
            );
        }
        content = content.push(block(t, "Tests", tests.into()));
    }
    if let Some(selected) = runner.selected
        && let Some(section) = baseline_block(t, selected, result)
    {
        content = content.push(section);
    }
    if !result.logs.is_empty() {
        content = content.push(block(t, "Console", mono(t, result.logs.join("\n"))));
    }
    if !result.body.is_empty() {
        let heading = if result.body_cut {
            "Response body (first 64 KB)"
        } else {
            "Response body"
        };
        content = content.push(block(t, heading, mono(t, result.body.as_str())));
    }
    container(scroll::vertical(
        t,
        content.padding(Padding {
            right: SPACE_LG,
            ..Padding::ZERO
        }),
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
