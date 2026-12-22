use std::sync::Arc;
use std::time::Duration;

use iced::Task;
use iced::futures::SinkExt;
use rustman_core::store::StoreError;
use rustman_serve::{CertificateAuthority, ProxyEvent, ProxyServer};
use rustman_store::{Connection, load_proxy_ca};
use tokio_util::sync::CancellationToken;

use super::{follow_end, rules, show_detail};
use crate::app::AppState;
use crate::message::{CaptureMsg, Message};
use crate::state::capture::RunningProxy;

/// Events are shown together this often, however many arrive.
const SHOWN_EVERY: Duration = Duration::from_millis(50);
const EVENTS_AT_ONCE: usize = 1_000;

type Authority = Option<Arc<CertificateAuthority>>;

pub(super) fn start(state: &mut AppState) -> Task<Message> {
    let panel = &mut state.capture;
    if panel.running.is_some() {
        return Task::none();
    }
    panel.problem = None;
    panel.refused.clear();
    if panel.settings.decrypts() && panel.authority.is_none() {
        return load_authority(state, true);
    }
    run(state)
}

fn run(state: &mut AppState) -> Task<Message> {
    let started = state
        .capture
        .settings
        .port_number()
        .and_then(|port| Ok((port, forwarding_client(state, port)?)));
    let panel = &mut state.capture;
    let (port, client) = match started {
        Ok(started) => started,
        Err(problem) => {
            panel.problem = Some(problem);
            return Task::none();
        }
    };
    let server = ProxyServer::new(client, panel.settings.filter()).continuing_after(panel.last_id);
    let cancel = CancellationToken::new();
    let generation = panel.next_generation();
    panel.running = Some(RunningProxy {
        generation,
        server: server.clone(),
        cancel: cancel.clone(),
        port: None,
    });
    panel.apply();
    rules::apply(state);
    let stream = iced::stream::channel(
        16,
        async move |mut out: iced::futures::channel::mpsc::Sender<CaptureMsg>| {
            let _stop_when_dropped = cancel.clone().drop_guard();
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let serving = tokio::spawn(server.run(port, sender, cancel));
            let mut events = Vec::new();
            while receiver.recv_many(&mut events, EVENTS_AT_ONCE).await > 0 {
                let events = std::mem::take(&mut events);
                let message = CaptureMsg::Events { generation, events };
                if out.send(message).await.is_err() {
                    return;
                }
                tokio::time::sleep(SHOWN_EVERY).await;
            }
            let _ = serving.await;
        },
    );
    Task::run(stream, Message::Capture)
}

/// The client captured calls go out with: the app's own network settings.
fn forwarding_client(state: &AppState, port: u16) -> Result<reqwest::Client, String> {
    let options = state.network.client_options(state.tls_options.clone())?;
    if let Some(proxy) = &options.proxy
        && leads_to(&proxy.url, port)
    {
        return Err(format!(
            "Settings > Network sends requests through {}, which is this proxy",
            proxy.url
        ));
    }
    rustman_http::try_build_forwarding_client(&options)
}

fn leads_to(proxy_url: &str, port: u16) -> bool {
    let address = proxy_url
        .rsplit_once("://")
        .map_or(proxy_url, |(_, rest)| rest);
    let address = address.trim_end_matches('/');
    let address = address.rsplit_once('@').map_or(address, |(_, host)| host);
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|host| address.eq_ignore_ascii_case(&format!("{host}:{port}")))
}

pub(super) fn settings_changed(state: &mut AppState) -> Task<Message> {
    let panel = &state.capture;
    if panel.running.is_some() && panel.settings.decrypts() && panel.authority.is_none() {
        return load_authority(state, false);
    }
    panel.apply();
    Task::none()
}

/// The certificate was replaced: what signs for decrypted hosts is read
/// again when it is next needed.
pub(in crate::app::update) fn authority_changed(state: &mut AppState) -> Task<Message> {
    state.capture.authority = None;
    state.capture.problem = None;
    settings_changed(state)
}

fn load_authority(state: &mut AppState, then_start: bool) -> Task<Message> {
    let Some(store) = &state.store else {
        let result = Err("the database isn't open".to_owned());
        return authority_loaded(state, result, then_start);
    };
    let read = store.read(|store| authority(store.connection()).map_err(StoreError::new));
    Task::perform(read, move |result| {
        Message::Capture(CaptureMsg::AuthorityLoaded { result, then_start })
    })
}

fn authority(conn: &Connection) -> Result<Authority, String> {
    load_proxy_ca(conn)?
        .map(|ca| CertificateAuthority::load(&ca).map(Arc::new))
        .transpose()
}

/// The proxy runs without an authority too, passing every host through.
pub(super) fn authority_loaded(
    state: &mut AppState,
    result: Result<Authority, String>,
    then_start: bool,
) -> Task<Message> {
    let panel = &mut state.capture;
    match result {
        Ok(Some(authority)) => {
            panel.authority = Some(authority);
            panel.problem = None;
        }
        Ok(None) => {
            panel.problem = Some(
                "HTTPS isn't decrypted yet: export the capture certificate in Settings > Security and trust it in the program you capture.".to_owned(),
            );
        }
        Err(e) => panel.problem = Some(format!("HTTPS isn't decrypted: {e}")),
    }
    if then_start {
        return run(state);
    }
    panel.apply();
    Task::none()
}

pub(super) fn on_events(
    state: &mut AppState,
    generation: u64,
    events: Vec<ProxyEvent>,
) -> Task<Message> {
    let running = state.capture.running.as_ref();
    if running.map(|running| running.generation) != Some(generation) {
        return Task::none();
    }
    let mut detail_changed = false;
    for event in events {
        let panel = &mut state.capture;
        match event {
            ProxyEvent::Started { port } => {
                if let Some(running) = &mut panel.running {
                    running.port = Some(port);
                }
            }
            ProxyEvent::Captured(capture) => {
                detail_changed |= panel.focused == Some(capture.id);
                panel.put(*capture);
            }
            ProxyEvent::InterceptionRefused { host, reason } => {
                panel.refused.insert(host, reason);
            }
            ProxyEvent::Paused(call) => rules::paused(state, *call),
            ProxyEvent::Resumed(id) => panel.paused.retain(|paused| paused.call.id != id),
            ProxyEvent::Stopped => {
                panel.running = None;
                panel.paused.clear();
            }
            ProxyEvent::Failed(reason) => {
                panel.running = None;
                panel.problem = Some(reason);
            }
        }
    }
    state.capture.refresh();
    let detail = if detail_changed {
        show_detail(state)
    } else {
        Task::none()
    };
    Task::batch([detail, follow_end(state)])
}

#[cfg(test)]
mod tests {
    use super::leads_to;

    #[test]
    fn a_proxy_setting_that_leads_back_is_recognized() {
        assert!(leads_to("http://127.0.0.1:8899", 8899));
        assert!(leads_to("http://user:pw@LOCALHOST:8899/", 8899));
        assert!(!leads_to("http://127.0.0.1:8080", 8899));
        assert!(!leads_to("http://proxy.test:8899", 8899));
    }
}
