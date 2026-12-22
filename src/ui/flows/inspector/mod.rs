//! The selected node's settings and how it last ran, or the flow's problems
//! when no node is selected.

use std::fmt;

use iced::widget::{Space, column, container, pick_list, row, text, text_editor, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::checks::{Check, Op, VariableScope};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::flow::{Assignment, Flow, Node, NodeId, NodeKind, Port, Problem, Severity};

use crate::app::update::flows::NODE_NAME_ID;
use crate::message::{AssignmentEdit, CheckEdit, FlowEdit, FlowMsg, Message, NodeEdit};
use crate::state::flows::{FlowEditor, NodeChoice};
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{field, hairline, scroll, tooltip};
use crate::ui::icons;
use crate::ui::request::checks::{KINDS, op_from_label, op_labels, scope_from_label};
use crate::ui::styles;
use crate::ui::theme::{
    ICON_MD, LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_MD, TEXT_SM, Tokens,
    UI_FONT_MEDIUM, line,
};

use super::{result, toolbar};

const WIDTH: f32 = 330.0;
const LABEL_WIDTH: f32 = 72.0;
const SCRIPT_HEIGHT: f32 = 200.0;

fn edit(edit: NodeEdit) -> Message {
    toolbar::edit(FlowEdit::Node(edit))
}

pub(super) fn view<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    editor: &'a FlowEditor,
    requests: &'a [SavedRequest],
) -> Element<'a, Message> {
    let node = editor.selected.as_ref().and_then(|id| flow.node(id));
    let content = match node {
        Some(node) => inspected(t, flow, editor, requests, node),
        None => overview(t, flow, editor),
    };
    container(scroll::vertical(
        t,
        container(content)
            .padding([SPACE_MD, SPACE_LG])
            .width(Length::Fill),
    ))
    .width(WIDTH)
    .height(Length::Fill)
    .into()
}

fn heading<'a>(t: &'static Tokens, content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content)
        .size(TEXT_MD)
        .font(UI_FONT_MEDIUM)
        .color(t.text)
        .into()
}

fn muted<'a>(t: &'static Tokens, content: &'static str) -> Element<'a, Message> {
    text(content)
        .size(TEXT_CAPTION)
        .line_height(line(LINE_SM))
        .color(t.text_muted)
        .into()
}

fn overview<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    editor: &'a FlowEditor,
) -> Element<'a, Message> {
    let mut content = column![].spacing(SPACE_MD);
    if flow.nodes.is_empty() {
        return content.push(muted(t, "The flow is empty.")).into();
    }
    if editor.problems.is_empty() {
        content = content
            .push(heading(t, "No problems"))
            .push(muted(
                t,
                "Pick a node to see its settings and how it last ran.",
            ))
            .push(muted(
                t,
                "Tab goes through the nodes, the arrow keys move the selected one, Enter opens its settings, and Del deletes it.",
            ));
        return content.into();
    }
    content = content.push(heading(t, "Problems"));
    for problem in &editor.problems {
        let name = problem
            .node
            .as_ref()
            .and_then(|id| flow.node(id))
            .map(|node| node.name.as_str());
        content = content.push(problem_row(t, problem, name));
    }
    content.into()
}

fn problem_row<'a>(
    t: &'static Tokens,
    problem: &'a Problem,
    name: Option<&'a str>,
) -> Element<'a, Message> {
    let color = match problem.severity {
        Severity::Error => t.status.error,
        Severity::Warning => t.status.warning,
    };
    let message = text(problem.message.as_str())
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .color(t.text);
    let name = name.map(|name| text(name).size(TEXT_SM).font(UI_FONT_MEDIUM).color(t.text));
    let content = row![
        icons::alert_triangle().size(ICON_MD).color(color),
        column![].push(name).push(message).width(Length::Fill),
    ]
    .spacing(SPACE_MD);
    let pressed = problem
        .node
        .as_ref()
        .map(|id| Message::Flows(FlowMsg::ProblemPressed(Some(id.clone()))));
    iced::widget::button(content)
        .on_press_maybe(pressed)
        .padding(SPACE_XS)
        .width(Length::Fill)
        .style(move |_, status| {
            use crate::ui::components::button::style;
            let resting = style(t, Variant::Ghost, status);
            iced::widget::button::Style {
                text_color: t.text,
                ..resting
            }
        })
        .into()
}

fn inspected<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    editor: &'a FlowEditor,
    requests: &'a [SavedRequest],
    node: &'a Node,
) -> Element<'a, Message> {
    let delete = icon_button(t, icons::trash(), IconSize::Medium)
        .on_press(toolbar::edit(FlowEdit::NodeDeleted));
    let name = input(t, "Name", &node.name, NodeEdit::Named).id(NODE_NAME_ID);
    let mut content = column![
        row![
            text(NodeChoice::of(&node.kind).to_string())
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text)
                .width(Length::Fill),
            tooltip::tooltip(t, delete, "Delete this node", Some("Del".to_owned())),
        ]
        .align_y(Alignment::Center),
        labelled(t, "Name", name),
        settings(t, editor, requests, node),
    ]
    .spacing(SPACE_MD);
    let problems = editor.problems.iter();
    for problem in problems.filter(|problem| problem.node.as_ref() == Some(&node.id)) {
        content = content.push(problem_row(t, problem, None));
    }
    content = content.push(hairline(t));
    for port in node.kind.ports() {
        content = content.push(connection(t, flow, node, *port));
    }
    content = content.push(if flow.entry == node.id {
        muted(t, "The flow starts here.")
    } else {
        button(t, "Start the flow here", Variant::Secondary, Size::Compact)
            .on_press(toolbar::edit(FlowEdit::StartChosen))
            .into()
    });
    if let Some(step) = editor.run.step_of(&node.id) {
        content = content.push(hairline(t)).push(result::view(t, step));
    }
    content.into()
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
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn input<'a>(
    t: &'static Tokens,
    placeholder: &'static str,
    value: &str,
    on_input: impl Fn(String) -> NodeEdit + 'a,
) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .on_input(move |text| edit(on_input(text)))
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(Length::Fill)
        .style(move |_, status| field::field(t, status))
}

fn settings<'a>(
    t: &'static Tokens,
    editor: &'a FlowEditor,
    requests: &'a [SavedRequest],
    node: &'a Node,
) -> Element<'a, Message> {
    match &node.kind {
        NodeKind::Request { request_id } => labelled(t, "Request", sent(requests, request_id)),
        NodeKind::Condition { check } => condition(t, check),
        NodeKind::Delay { ms } => {
            let ms = input(t, "0", &ms.to_string(), NodeEdit::Delayed);
            labelled(t, "Wait (ms)", ms)
        }
        NodeKind::SetVariables { assignments } => assigned(t, assignments),
        NodeKind::ForEach {
            variable,
            path,
            item_var,
        } => column![
            labelled(
                t,
                "Variable",
                input(t, "ids", variable, NodeEdit::VariableNamed)
            ),
            labelled(
                t,
                "Items",
                input(t, "$", path, NodeEdit::PathChanged).font(MONO)
            ),
            labelled(
                t,
                "Item name",
                input(t, "item", item_var, NodeEdit::ItemNamed)
            ),
            muted(
                t,
                "The variable holds JSON, and Items is a JSONPath into it. Each item is set as an environment variable for the nodes behind the each port, which must lead back here.",
            ),
        ]
        .spacing(SPACE_MD)
        .into(),
        NodeKind::Script { .. } => column![
            text_editor(&editor.script)
                .on_action(|action| Message::Flows(FlowMsg::ScriptEdited(action)))
                .placeholder("pm.environment.set(\"name\", \"value\");")
                .font(MONO)
                .size(TEXT_SM)
                .height(SCRIPT_HEIGHT)
                .style(move |_, status| editor_style(t, status)),
            muted(
                t,
                "JavaScript with pm.environment, pm.collectionVariables and pm.globals.",
            ),
        ]
        .spacing(SPACE_XS)
        .into(),
        NodeKind::Stop => muted(t, "Ends the flow, which counts as finished."),
    }
}

fn editor_style(t: &Tokens, status: text_editor::Status) -> text_editor::Style {
    let is_engaged = !matches!(
        status,
        text_editor::Status::Active | text_editor::Status::Disabled
    );
    let surface = crate::ui::components::Surface::Canvas;
    text_editor::Style {
        background: iced::Background::Color(t.surface),
        border: iced::Border {
            color: field::field_border(t, surface, is_engaged),
            width: crate::ui::theme::HAIRLINE,
            radius: crate::ui::theme::RADIUS_SM.into(),
        },
        placeholder: t.text_subtle,
        value: t.text,
        selection: field::selection(t),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestChoice {
    id: String,
    name: String,
}

impl fmt::Display for RequestChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

fn sent<'a>(requests: &'a [SavedRequest], request_id: &str) -> Element<'a, Message> {
    let choices: Vec<RequestChoice> = requests
        .iter()
        .map(|request| RequestChoice {
            id: request.id.clone(),
            name: request.name.clone(),
        })
        .collect();
    let chosen = choices
        .iter()
        .find(|choice| choice.id == request_id)
        .cloned();
    pick_list(choices, chosen, |RequestChoice { id, name }| {
        edit(NodeEdit::RequestChosen { id, name })
    })
    .placeholder("Pick a request")
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(Length::Fill)
    .style(styles::pick_list)
    .into()
}

fn condition<'a>(t: &'static Tokens, check: &'a Check) -> Element<'a, Message> {
    let on_check = |change| edit(NodeEdit::Check(change));
    let kind = pick_list(&KINDS[..], Some(check.subject.kind()), move |kind: &str| {
        on_check(CheckEdit::Kind(kind.to_owned()))
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(Length::Fill)
    .style(styles::pick_list);
    let op = pick_list(op_labels(), Some(check.op.label()), move |label: &str| {
        on_check(CheckEdit::Op(op_from_label(label).unwrap_or(Op::Equals)))
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(Length::Fill)
    .style(styles::pick_list);
    let argument = check.subject.argument().map(|argument| {
        let (label, hint) = match check.subject {
            rustman_core::checks::Subject::Header(_) => ("Header", "content-type"),
            _ => ("Path", "$.path"),
        };
        let field = input(t, hint, argument, |text| {
            NodeEdit::Check(CheckEdit::Arg(text))
        });
        labelled(t, label, field)
    });
    let expected = check.op.takes_value().then(|| {
        let field = input(t, "Expected", &check.expected, |text| {
            NodeEdit::Check(CheckEdit::Expected(text))
        });
        labelled(t, "Value", field)
    });
    column![
        muted(t, "Looks at the response of the request sent last."),
        labelled(t, "If", kind)
    ]
    .push(argument)
    .push(labelled(t, "", op))
    .push(expected)
    .spacing(SPACE_MD)
    .into()
}

fn assigned<'a>(t: &'static Tokens, assignments: &'a [Assignment]) -> Element<'a, Message> {
    let rows = assignments
        .iter()
        .enumerate()
        .map(|(at, assignment)| assignment_row(t, at, assignment));
    let add = crate::ui::components::button::button_with_icon(
        t,
        icons::plus(),
        "Add variable",
        Variant::Ghost,
        Size::Compact,
    )
    .on_press(edit(NodeEdit::AssignmentAdded));
    column(rows).push(add).spacing(SPACE_MD).into()
}

fn assignment_row<'a>(
    t: &'static Tokens,
    at: usize,
    assignment: &'a Assignment,
) -> Element<'a, Message> {
    let labels: Vec<&'static str> = VariableScope::ALL
        .iter()
        .map(|scope| scope.label())
        .collect();
    let scope = pick_list(
        labels,
        Some(assignment.scope.label()),
        move |label: &str| {
            let scope = scope_from_label(label).unwrap_or(VariableScope::Environment);
            edit(NodeEdit::Assignment(at, AssignmentEdit::Scope(scope)))
        },
    )
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(Length::FillPortion(1))
    .style(styles::pick_list);
    let name = input(t, "Name", &assignment.name, move |text| {
        NodeEdit::Assignment(at, AssignmentEdit::Name(text))
    })
    .width(Length::FillPortion(1));
    let value = input(
        t,
        "Value or {{variable}}",
        &assignment.template,
        move |text| NodeEdit::Assignment(at, AssignmentEdit::Value(text)),
    );
    let remove = icon_button(t, icons::close(), IconSize::Small)
        .on_press(edit(NodeEdit::AssignmentRemoved(at)));
    column![
        row![name, scope].spacing(SPACE_XS),
        row![value, tooltip::tooltip(t, remove, "Remove", None)]
            .spacing(SPACE_XS)
            .align_y(Alignment::Center),
        Space::new().height(SPACE_XS),
    ]
    .spacing(SPACE_XS)
    .into()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    node: Option<NodeId>,
    name: String,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

fn after(port: Port) -> &'static str {
    match port {
        Port::Next => "Then",
        Port::Ok => "If it's ok",
        Port::Fail => "If it fails",
        Port::True => "If true",
        Port::False => "If false",
        Port::Each => "Each item",
        Port::Done => "When done",
    }
}

fn connection<'a>(
    t: &'static Tokens,
    flow: &'a Flow,
    node: &'a Node,
    port: Port,
) -> Element<'a, Message> {
    let nothing = Target {
        node: None,
        name: if port == Port::Fail {
            "End as failed".to_owned()
        } else {
            "End the flow".to_owned()
        },
    };
    let others = flow.nodes.iter().map(|other| Target {
        node: Some(other.id.clone()),
        name: other.name.clone(),
    });
    let choices: Vec<Target> = std::iter::once(nothing.clone()).chain(others).collect();
    let to = flow.target(&node.id, port);
    let chosen = choices
        .iter()
        .find(|choice| choice.node.as_ref() == to)
        .cloned()
        .unwrap_or(nothing);
    let picker = pick_list(choices, Some(chosen), move |target| {
        toolbar::edit(FlowEdit::Connected {
            from: node.id.clone(),
            port,
            to: target.node,
        })
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .width(Length::Fill)
    .style(styles::pick_list);
    labelled(t, after(port), picker)
}
