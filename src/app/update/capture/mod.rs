//! The capture view: the proxy that records other programs' traffic, the
//! list of what it recorded, and what can be done with a capture.

mod open;
mod proxy;
mod rules;

pub(super) use proxy::authority_changed;
pub(super) use rules::apply as apply_rules;

use std::sync::Arc;

use iced::Task;
use iced::widget::operation::snap_to_end;
use rustman_core::capture::Capture;

use crate::app::AppState;
use crate::message::{CaptureMsg, Message};
use crate::state::capture::{CaptureField, CaptureMenu, ReadableCapture, Side};
use crate::ui::capture::LIST_ID;

pub(super) fn handle(state: &mut AppState, msg: CaptureMsg) -> Task<Message> {
    let panel = &mut state.capture;
    match msg {
        CaptureMsg::Toggled => {
            panel.is_open = !panel.is_open;
            if let Some(editor) = &mut state.flow_editor {
                editor.is_open = false;
            }
            panel.is_scrolled_back = false;
            panel.scroll_offset = 0.0;
            return follow_end(state);
        }
        CaptureMsg::Closed => panel.is_open = false,
        CaptureMsg::Started => return proxy::start(state),
        CaptureMsg::Stopped => {
            if let Some(running) = &panel.running {
                running.cancel.cancel();
            }
        }
        CaptureMsg::AuthorityLoaded { result, then_start } => {
            return proxy::authority_loaded(state, result, then_start);
        }
        CaptureMsg::Events { generation, events } => {
            return proxy::on_events(state, generation, events);
        }
        CaptureMsg::FieldEdited(field, text) => {
            if field == CaptureField::Port && !text.bytes().all(|b| b.is_ascii_digit()) {
                return Task::none();
            }
            *panel.settings.field_mut(field) = text;
            return proxy::settings_changed(state);
        }
        CaptureMsg::HostsToggled => panel.hosts_open = !panel.hosts_open,
        CaptureMsg::HostDecrypted(host) => {
            let list = &mut panel.settings.decrypt;
            if !list.trim().is_empty() {
                list.push_str(", ");
            }
            list.push_str(host.rsplit_once(':').map_or(&*host, |(name, _)| name));
            panel.hosts_open = true;
            return proxy::settings_changed(state);
        }
        CaptureMsg::RefusedRetried => {
            panel.refused.clear();
            panel.apply();
        }
        CaptureMsg::SearchEdited(text) => {
            panel.search.text = text;
            return search_changed(state);
        }
        CaptureMsg::KindSelected(kind) => {
            panel.search.kind = kind;
            return search_changed(state);
        }
        CaptureMsg::Scrolled { offset, is_at_end } => panel.scrolled(offset, is_at_end),
        CaptureMsg::RowPressed(id) => return press_row(state, id),
        CaptureMsg::DetailClosed => {
            panel.selected.clear();
            panel.focused = None;
            panel.detail = None;
        }
        CaptureMsg::DetailReady(detail) => {
            if panel.focused == Some(detail.capture.id) {
                panel.detail = Some(*detail);
            }
        }
        CaptureMsg::SideSelected(side) => panel.side = side,
        CaptureMsg::CredentialsToggled => panel.credentials_shown = !panel.credentials_shown,
        CaptureMsg::BodyCopied => {
            let text = panel.detail.as_ref().map(|detail| match panel.side {
                Side::Request => detail.capture.request_body.bytes.clone(),
                Side::Response => detail.capture.response_body.bytes.clone(),
            });
            if let Some(text) = text.and_then(|bytes| String::from_utf8(bytes).ok()) {
                state.status_message = Some("Copied the body".to_owned());
                return iced::clipboard::write(text);
            }
        }
        CaptureMsg::Used(id, purpose) => return open::decode(state, id, purpose),
        CaptureMsg::Decoded {
            raw,
            readable,
            purpose,
        } => {
            return open::open(state, &raw, &readable, purpose);
        }
        CaptureMsg::ExamplesListed(id) => open::list_examples(state, id),
        CaptureMsg::ProxySettingsListed => {
            panel.menu = Some(CaptureMenu::ProxySettings);
        }
        CaptureMsg::MenuClosed => panel.menu = None,
        CaptureMsg::ProxySettingsCopied(shell) => {
            if let Some(port) = panel.port() {
                state.status_message = Some(format!(
                    "Copied. Paste it into {} and start the program from there.",
                    shell.label()
                ));
                return iced::clipboard::write(shell.proxy_lines(port));
            }
        }
        CaptureMsg::ExportAsked => {
            let captures: Vec<_> = panel
                .chosen()
                .into_iter()
                .filter(|capture| !capture.tunnel)
                .collect();
            if captures.is_empty() {
                state.status_message =
                    Some("Nothing to export: nothing of these connections was seen".to_owned());
            } else {
                state.har_export = Some(crate::state::export::HarExport {
                    include_secrets: false,
                    captures: Some(captures),
                });
            }
        }
        CaptureMsg::Cleared => panel.clear(),
        CaptureMsg::Rules(msg) => return rules::handle(state, msg),
        CaptureMsg::Paused(msg) => rules::handle_paused(state, msg),
    }
    Task::none()
}

/// Keeps the newest row in view, unless the list was scrolled up.
fn follow_end(state: &AppState) -> Task<Message> {
    if state.capture.is_open && !state.capture.is_scrolled_back {
        snap_to_end(LIST_ID)
    } else {
        Task::none()
    }
}

fn search_changed(state: &mut AppState) -> Task<Message> {
    state.capture.refresh();
    state.capture.is_scrolled_back = false;
    follow_end(state)
}

/// A plain press selects one row, or none when it was the selected one;
/// Ctrl/Cmd adds or removes it; Shift takes every row from the last press.
fn press_row(state: &mut AppState, id: u64) -> Task<Message> {
    let modifiers = state.keyboard_modifiers;
    let panel = &mut state.capture;
    if modifiers.command() {
        if !panel.selected.remove(&id) {
            panel.selected.insert(id);
        }
    } else if modifiers.shift() {
        let place = |id| panel.listed.iter().position(|listed| *listed == id);
        if let (Some(from), Some(to)) = (panel.focused.and_then(place), place(id)) {
            let range = from.min(to)..=from.max(to);
            panel.selected.extend(panel.listed[range].iter().copied());
        }
    } else if panel.selected.len() == 1 && panel.selected.contains(&id) {
        return handle(state, CaptureMsg::DetailClosed);
    } else {
        panel.selected = [id].into();
    }
    panel.focused = Some(id);
    show_detail(state)
}

/// Reads the capture pressed last for the detail pane.
fn show_detail(state: &mut AppState) -> Task<Message> {
    let panel = &mut state.capture;
    let Some(capture) = panel.focused.and_then(|id| panel.buffer.get(id).cloned()) else {
        panel.detail = None;
        return Task::none();
    };
    Task::perform(readable(capture), |detail| {
        Message::Capture(CaptureMsg::DetailReady(Box::new(detail)))
    })
}

async fn readable(capture: Arc<Capture>) -> ReadableCapture {
    ReadableCapture::of(rustman_http::decoded_capture(&capture).await)
}

#[cfg(test)]
mod tests;
