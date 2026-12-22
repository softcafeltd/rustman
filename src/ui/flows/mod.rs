//! The flow editor: the canvas, the inspector of the selected node and, once
//! the flow ran, its steps and the variables they set.

mod canvas;
mod inspector;
mod result;
mod run;
mod toolbar;

use iced::widget::{Space, column, container, row};
use iced::{Element, Length};

use crate::app::AppState;
use crate::app::update::flows::CANVAS_ID;
use crate::message::Message;
use crate::state::protection::{acknowledgement_label, is_unacknowledged};
use crate::state::sidebar::TreeDrag;
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::components::{hairline, vhairline};
use crate::ui::theme::{SPACE_LG, SPACE_MD, Tokens};

use canvas::FlowCanvas;

const RUN_HEIGHT: f32 = 190.0;

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(editor) = &state.flow_editor else {
        return Space::new().into();
    };
    let Some(flow) = state.flows.iter().find(|flow| flow.id == editor.flow_id) else {
        return Space::new().into();
    };
    let requests = state
        .requests
        .get(&flow.collection_id)
        .map_or(&[][..], Vec::as_slice);
    let canvas = iced::widget::canvas(FlowCanvas {
        t,
        flow,
        editor,
        requests: requests
            .iter()
            .map(|request| (request.id.as_str(), request))
            .collect(),
        has_keys: state.flow_canvas_has_keys(),
        dropping: state.sidebar.drag.as_ref().and_then(dragged),
    })
    .width(Length::Fill)
    .height(Length::Fill);
    let main = row![
        container(canvas).id(CANVAS_ID),
        vhairline(t),
        inspector::view(t, flow, editor, requests)
    ]
    .height(Length::Fill);
    let mut page = column![toolbar::view(state, t, flow, editor), hairline(t)];
    if let Some(tick) = protection(state, t) {
        page = page.push(tick).push(hairline(t));
    }
    page = page.push(main);
    if editor.run.has_run() {
        page = page
            .push(hairline(t))
            .push(container(run::view(t, flow, editor)).height(RUN_HEIGHT));
    }
    page.height(Length::Fill).into()
}

fn dragged(drag: &TreeDrag) -> Option<&str> {
    drag.active.then_some(drag.item.as_str())
}

fn protection<'a>(state: &'a AppState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    let options = &state.flow_editor.as_ref()?.options;
    let env = state
        .environments
        .iter()
        .find(|env| env.protected && options.env_id.as_ref() == Some(&env.id))?;
    let tick = confirmation_checkbox(
        t,
        acknowledgement_label(&env.name),
        !is_unacknowledged(env, options.acknowledged_env.as_deref()),
        toolbar::send(crate::message::FlowRunMsg::ProtectionAcknowledged),
    );
    Some(container(tick).padding([SPACE_MD, SPACE_LG]).into())
}
