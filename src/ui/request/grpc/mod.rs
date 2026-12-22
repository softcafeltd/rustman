//! Which method a gRPC request calls, and where its description is from.

use iced::widget::{Space, column, container, pick_list, row, text};
use iced::{Alignment, Element, Length};
use rustman_core::domain::grpc::GrpcSource;
use rustman_http::grpc::GrpcMethod;

use crate::message::{GrpcMsg, Message};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{scroll, tooltip};
use crate::ui::icons;
use crate::ui::live::{hint, input, labelled};
use crate::ui::styles;
use crate::ui::theme::{LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_SM, Tokens, line};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Source(GrpcSource);

const SOURCES: [Source; 2] = [Source(GrpcSource::Reflection), Source(GrpcSource::Files)];

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            GrpcSource::Reflection => "The server (reflection)",
            GrpcSource::Files => ".proto files",
        })
    }
}

pub fn view<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let options = &tab.protocol_options.grpc;
    let source = pick_list(&SOURCES[..], Some(Source(options.source)), |source| {
        Message::Grpc(GrpcMsg::SourceSelected(source.0))
    })
    .text_size(TEXT_SM)
    .padding([SPACE_XS, SPACE_MD])
    .style(styles::pick_list);
    let mut form = column![labelled("Described by", source, t)].spacing(SPACE_MD);
    if options.source == GrpcSource::Files {
        form = form
            .push(paths("Files", &options.files, GrpcMsg::FileRemoved, t))
            .push(paths(
                "Import folders",
                &options.import_paths,
                GrpcMsg::ImportPathRemoved,
                t,
            ))
            .push(
                row![
                    button(t, "Add files", Variant::Secondary, Size::Compact)
                        .on_press(Message::Grpc(GrpcMsg::PickFiles)),
                    button(t, "Add import folder", Variant::Ghost, Size::Compact)
                        .on_press(Message::Grpc(GrpcMsg::PickImportPath)),
                ]
                .spacing(SPACE_MD),
            );
    }
    let method = input(
        "package.Service/Method",
        &options.method,
        |typed| Message::Grpc(GrpcMsg::MethodTyped(typed)),
        t,
    )
    .font(MONO);
    form = form
        .push(labelled("Method", method, t))
        .push(actions(tab, t))
        .push(problem(tab, t))
        .push(methods(tab, t));
    scroll::vertical(t, container(form).padding([SPACE_MD, SPACE_LG]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn paths<'a>(
    label: &'static str,
    paths: &'a [String],
    removed: fn(usize) -> GrpcMsg,
    t: &'a Tokens,
) -> Option<Element<'a, Message>> {
    let rows = paths.iter().enumerate().map(|(index, path)| {
        let remove =
            icon_button(t, icons::close(), IconSize::Small).on_press(Message::Grpc(removed(index)));
        row![
            text(path).size(TEXT_SM).color(t.text).width(Length::Fill),
            tooltip::tooltip(t, remove, "Remove", None),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into()
    });
    (!paths.is_empty()).then(|| labelled(label, column(rows).spacing(SPACE_XS), t))
}

fn actions<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let panel = &tab.grpc;
    let load = if panel.is_loading {
        button(t, "Loading…", Variant::Secondary, Size::Compact)
    } else if panel.methods.is_empty() {
        button(t, "Load methods", Variant::Secondary, Size::Compact)
            .on_press(Message::Grpc(GrpcMsg::Load))
    } else {
        button(t, "Reload methods", Variant::Secondary, Size::Compact)
            .on_press(Message::Grpc(GrpcMsg::Load))
    };
    let example = panel
        .method(&tab.protocol_options.grpc.method)
        .map(|_| Message::Grpc(GrpcMsg::FillExample));
    row![
        load,
        button(t, "Fill in example message", Variant::Ghost, Size::Compact).on_press_maybe(example),
    ]
    .spacing(SPACE_MD)
    .into()
}

fn problem<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let words = tab.grpc.problem.as_deref()?;
    Some(
        text(words)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.status.error)
            .into(),
    )
}

fn methods<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    if tab.grpc.methods.is_empty() {
        return hint(
            "Load the methods to pick one and get an example message, or type its name.",
            t,
        );
    }
    let chosen = &tab.protocol_options.grpc.method;
    let rows: Vec<_> = tab
        .grpc
        .listed(chosen)
        .map(|method| method_row(method, method.path == *chosen, t))
        .collect();
    if rows.is_empty() {
        return hint("No method has this in its name.", t);
    }
    column(rows).spacing(SPACE_XS).into()
}

fn method_row<'a>(method: &'a GrpcMethod, is_chosen: bool, t: &'a Tokens) -> Element<'a, Message> {
    let streams = match (method.is_client_streaming, method.is_server_streaming) {
        (false, false) => None,
        (false, true) => Some("replies stream"),
        (true, false) => Some("requests stream"),
        (true, true) => Some("both stream"),
    };
    let variant = if is_chosen {
        Variant::Secondary
    } else {
        Variant::Ghost
    };
    let pick = button(t, &method.path, variant, Size::Compact)
        .on_press(Message::Grpc(GrpcMsg::MethodPicked(method.path.clone())));
    row![pick, Space::new().width(Length::Fill)]
        .push(streams.map(|words| text(words).size(TEXT_SM).color(t.text_muted)))
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into()
}
