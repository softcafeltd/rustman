use std::sync::Arc;

use iced::Task;
use rustman_core::capture::{CallMatch, MessageSide, PausedCall, ProxyRule, RuleAction, Verdict};
use rustman_core::store::Change;
use rustman_serve::Rewrites;

use crate::app::AppState;
use crate::app::update::mocks::engine_of;
use crate::message::{AppMsg, CaptureMsg, Message, PausedMsg, RulesMsg};
use crate::state::capture::rules::{PausedForm, RuleForm};

pub(super) fn handle(state: &mut AppState, msg: RulesMsg) -> Task<Message> {
    let panel = &mut state.capture;
    match msg {
        RulesMsg::Toggled => panel.rules_open = !panel.rules_open,
        RulesMsg::Added => panel.rule_form = Some(RuleForm::new(CallMatch::default())),
        RulesMsg::AddedFor(id) => {
            if let Some(capture) = panel.buffer.get(id) {
                let path = capture.target().split('?').next().unwrap_or_default();
                panel.rule_form = Some(RuleForm::new(CallMatch {
                    hosts: capture.host().to_owned(),
                    path: path.to_owned(),
                    method: capture.method.clone(),
                }));
                panel.rules_open = true;
            }
        }
        RulesMsg::Edited(id) => {
            panel.rule_form = panel
                .rules
                .iter()
                .find(|rule| rule.id == id)
                .map(RuleForm::of);
        }
        RulesMsg::FormClosed => panel.rule_form = None,
        RulesMsg::Saved => save(state),
        RulesMsg::EnabledToggled(id) => {
            if let Some(rule) = panel.rules.iter_mut().find(|rule| rule.id == id) {
                rule.enabled = !rule.enabled;
                changed(state);
            }
        }
        RulesMsg::MovedUp(id) => {
            let place = panel.rules.iter().position(|rule| rule.id == id);
            if let Some(place) = place.filter(|place| *place > 0) {
                panel.rules.swap(place - 1, place);
                changed(state);
            }
        }
        RulesMsg::Deleted(id) => {
            panel.rules.retain(|rule| rule.id != id);
            changed(state);
        }
        RulesMsg::FilePicked => return pick_file(),
        edit => edit_form(state, edit),
    }
    Task::none()
}

fn edit_form(state: &mut AppState, msg: RulesMsg) {
    let Some(form) = &mut state.capture.rule_form else {
        return;
    };
    form.problem = None;
    match msg {
        RulesMsg::KindSelected(kind) => form.kind = kind,
        RulesMsg::FieldEdited(field, text) => *form.field_mut(field) = text,
        RulesMsg::FileChosen(path) => form.file = path,
        RulesMsg::MockSelected(collection_id) => form.collection_id = Some(collection_id),
        RulesMsg::SideSelected(side) => form.side = side,
        RulesMsg::PauseToggled(MessageSide::Request) => form.pauses_request ^= true,
        RulesMsg::PauseToggled(MessageSide::Response) => form.pauses_response ^= true,
        _ => {}
    }
}

fn pick_file() -> Task<Message> {
    Task::perform(
        async {
            let file = rfd::AsyncFileDialog::new()
                .set_title("Choose the file to answer with")
                .pick_file()
                .await?;
            Some(file.path().display().to_string())
        },
        |picked| match picked {
            Some(path) => Message::Capture(CaptureMsg::Rules(RulesMsg::FileChosen(path))),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn save(state: &mut AppState) {
    let panel = &mut state.capture;
    let Some(form) = &mut panel.rule_form else {
        return;
    };
    let action = match form.action() {
        Ok(action) => action,
        Err(problem) => {
            form.problem = Some(problem);
            return;
        }
    };
    let calls = form.calls.clone();
    let known = form
        .id
        .as_ref()
        .and_then(|id| panel.rules.iter_mut().find(|rule| rule.id == *id));
    match known {
        Some(rule) => {
            rule.calls = calls;
            rule.action = action;
        }
        None => panel.rules.push(ProxyRule {
            id: uuid::Uuid::new_v4().to_string(),
            enabled: true,
            calls,
            action,
        }),
    }
    panel.rule_form = None;
    changed(state);
}

fn changed(state: &mut AppState) {
    state.write(vec![Change::SetProxyRules(state.capture.rules.clone())]);
    apply(state);
}

/// Hands a running proxy the rules, with the mocks they answer from as the
/// collections are now.
pub(in crate::app::update) fn apply(state: &AppState) {
    let Some(running) = &state.capture.running else {
        return;
    };
    let rules = state.capture.rules.clone();
    let mocks = rules
        .iter()
        .filter_map(|rule| match &rule.action {
            RuleAction::MapMock { collection_id } => Some(collection_id),
            _ => None,
        })
        .filter_map(|id| Some((id.clone(), Arc::new(engine_of(state, id)?))))
        .collect();
    running.server.set_rewrites(Rewrites { rules, mocks });
}

pub(super) fn paused(state: &mut AppState, call: PausedCall) {
    state.capture.paused.push(PausedForm::new(call));
    if !state.capture.is_open {
        state.status_message = Some("A call waits at a breakpoint: open Capture".to_owned());
    }
}

pub(super) fn handle_paused(state: &mut AppState, msg: PausedMsg) {
    let panel = &mut state.capture;
    let Some(form) = panel.paused.first_mut() else {
        return;
    };
    form.problem = None;
    let verdict = match msg {
        PausedMsg::MethodEdited(text) => {
            form.method = text;
            return;
        }
        PausedMsg::UrlEdited(text) => {
            form.url = text;
            return;
        }
        PausedMsg::StatusEdited(text) => {
            form.status = text;
            return;
        }
        PausedMsg::HeadersEdited(action) => {
            form.headers.perform(action);
            return;
        }
        PausedMsg::BodyEdited(action) => {
            if let Some(body) = &mut form.body {
                body.perform(action);
            }
            return;
        }
        PausedMsg::Aborted => Verdict::Abort,
        PausedMsg::Continued => match form.edited() {
            Ok(message) if message == form.call.message => Verdict::Continue,
            Ok(message) => Verdict::ContinueWith(Box::new(message)),
            Err(problem) => {
                form.problem = Some(problem);
                return;
            }
        },
    };
    let id = panel.paused.remove(0).call.id;
    if let Some(running) = &panel.running {
        running.server.resume(id, verdict);
    }
}
