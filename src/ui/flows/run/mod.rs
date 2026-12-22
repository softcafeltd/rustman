//! The steps the run went through, and the variables after the one picked.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length};
use rustman_core::flow::{Flow, FlowEnd, NodeResult};

use crate::message::{FlowMsg, Message};
use crate::state::flows::{FlowEditor, FlowRun, ShownVariable, Step};
use crate::ui::components::{scroll, vhairline};
use crate::ui::theme::{
    LINE_SM, MONO, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens,
    UI_FONT_MEDIUM, line,
};

const NUMBER_WIDTH: f32 = 36.0;
const SCOPE_WIDTH: f32 = 84.0;
const NAME_WIDTH: f32 = 130.0;
const VALUE_SHOWN: usize = 200;
const MASK: &str = "••••••";

pub(super) fn view<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    editor: &'a FlowEditor,
) -> Element<'a, Message> {
    let run = &editor.run;
    let summary = text(summary(flow, run))
        .size(TEXT_SM)
        .color(if failed(run) { t.status.error } else { t.text });
    let steps = column(
        run.steps
            .iter()
            .enumerate()
            .map(|(offset, step)| step_row(t, flow, run, run.dropped + offset, step)),
    );
    let steps = scroll::vertical(t, steps)
        .anchor_bottom()
        .width(Length::Fill)
        .height(Length::Fill);
    let variables = column(
        run.variables()
            .into_iter()
            .map(|variable| variable_row(t, variable)),
    )
    .spacing(SPACE_XS);
    let heading = match run.shown {
        Some(number) => format!("Variables after step {}", number + 1),
        None => "Variables the run changed".to_owned(),
    };
    let heading = text(heading)
        .size(TEXT_SM)
        .font(UI_FONT_MEDIUM)
        .color(t.text_muted);
    row![
        column![container(summary).padding([0.0, SPACE_MD]), steps]
            .spacing(SPACE_XS)
            .padding([SPACE_MD, SPACE_XS])
            .width(Length::FillPortion(1)),
        vhairline(t),
        column![
            heading,
            scroll::vertical(t, variables)
                .width(Length::Fill)
                .height(Length::Fill)
        ]
        .spacing(SPACE_XS)
        .padding([SPACE_MD, SPACE_LG])
        .width(Length::FillPortion(1)),
    ]
    .into()
}

fn failed(run: &FlowRun) -> bool {
    run.summary
        .as_ref()
        .is_some_and(|summary| !summary.passed())
}

fn node_name<'a>(flow: &'a Flow, id: &str) -> &'a str {
    flow.node(id).map_or("Deleted node", |node| &node.name)
}

fn summary(flow: &Flow, run: &FlowRun) -> String {
    let count = run.dropped + run.steps.len();
    let steps = if count == 1 { "step" } else { "steps" };
    let Some(summary) = &run.summary else {
        let state = if run.stopped { "Stopped" } else { "Running" };
        return format!("{state} after {count} {steps}");
    };
    match &summary.end {
        FlowEnd::Finished | FlowEnd::Stopped => format!("Finished after {count} {steps}"),
        FlowEnd::UnhandledFailure { node } => format!(
            "{} failed, and its fail port leads nowhere",
            node_name(flow, node)
        ),
        FlowEnd::Error {
            node: Some(node),
            message,
        } => format!("{}: {message}", node_name(flow, node)),
        FlowEnd::Error { message, .. } => message.clone(),
        FlowEnd::StepCap => format!("Ended after {count} steps, the most a flow may take"),
    }
}

/// How a step went, in a word or two.
pub(super) fn result_label(step: &Step) -> String {
    match &step.result {
        NodeResult::Request(sent) if sent.outcome.skipped => "skipped".to_owned(),
        NodeResult::Request(sent) if sent.outcome.status == 0 => "no answer".to_owned(),
        NodeResult::Request(sent) => sent.outcome.status.to_string(),
        NodeResult::Condition(verdict) => verdict.to_string(),
        NodeResult::Each { index, total } => format!("{} of {total}", index + 1),
        NodeResult::Failed(_) => "failed".to_owned(),
        NodeResult::Delay
        | NodeResult::Variables
        | NodeResult::Done
        | NodeResult::Script
        | NodeResult::Stop => "done".to_owned(),
    }
}

fn step_row<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    run: &FlowRun,
    number: usize,
    step: &'a Step,
) -> Element<'a, Message> {
    let is_shown = run.shown == Some(number);
    let color = if step.failed() {
        t.status.error
    } else {
        t.status.success
    };
    let took = match &step.result {
        NodeResult::Request(sent) => format!("{} ms", sent.outcome.duration_ms),
        _ => String::new(),
    };
    let content = row![
        text((number + 1).to_string())
            .size(TEXT_CAPTION)
            .font(MONO)
            .color(t.text_subtle)
            .width(NUMBER_WIDTH),
        text(node_name(flow, &step.node))
            .size(TEXT_SM)
            .color(t.text)
            .wrapping(text::Wrapping::None),
        text(result_label(step))
            .size(TEXT_CAPTION)
            .font(MONO)
            .color(color),
        Space::new().width(Length::Fill),
        text(took).size(TEXT_CAPTION).color(t.text_muted),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    button(content)
        .padding([SPACE_XS / 2.0, SPACE_MD])
        .width(Length::Fill)
        .on_press(Message::Flows(FlowMsg::StepShown(number)))
        .style(move |_, status| button::Style {
            background: match (is_shown, status) {
                (true, _) => Some(Background::Color(t.accent_soft)),
                (false, button::Status::Hovered) => Some(Background::Color(t.hover)),
                _ => None,
            },
            text_color: t.text,
            border: Border {
                radius: RADIUS_SM.into(),
                ..Border::default()
            },
            ..Default::default()
        })
        .into()
}

fn variable_row<'a>(t: &'static Tokens, variable: ShownVariable<'a>) -> Element<'a, Message> {
    let change = variable.change;
    let value = match &change.value {
        None => "removed".to_owned(),
        Some(_) if change.secret => MASK.to_owned(),
        Some(value) => {
            let kept = rustman_core::text::head_capped(value, VALUE_SHOWN);
            let end = if kept.len() < value.len() { "…" } else { "" };
            format!("{}{end}", kept.replace('\n', " "))
        }
    };
    let color = if variable.is_new {
        t.text
    } else {
        t.text_muted
    };
    let font = if variable.is_new {
        UI_FONT_MEDIUM
    } else {
        crate::ui::theme::UI_FONT
    };
    row![
        text(change.scope.label())
            .size(TEXT_CAPTION)
            .line_height(line(LINE_SM))
            .color(t.text_subtle)
            .width(SCOPE_WIDTH),
        text(change.name.as_str())
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .font(font)
            .color(color)
            .width(NAME_WIDTH),
        text(value)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .font(MONO)
            .color(color)
            .width(Length::Fill),
    ]
    .spacing(SPACE_MD)
    .into()
}
