//! The certificate authority of HTTPS capture: made, exported and replaced
//! only when the user asks.

use iced::Task;
use rustman_core::store::StoreError;
use rustman_core::time::now_millis;
use rustman_store::{Connection, load_proxy_ca, proxy_ca_name, save_proxy_ca};

use crate::app::AppState;
use crate::message::{Message, SettingsMsg};
use crate::state::capture::CaInfo;

const FILE_NAME: &str = "rustman-ca.pem";

/// Saves the certificate as a file, making the authority first when there
/// is none.
pub(super) fn export(state: &mut AppState) -> Task<Message> {
    on_store(
        state,
        |conn, name| match load_proxy_ca(conn)? {
            Some(ca) => CaInfo::of(&ca),
            None => replaced(conn, name),
        },
        |result| SettingsMsg::ProxyCaReadyToExport(result),
    )
}

pub(super) fn replace(state: &mut AppState) -> Task<Message> {
    on_store(state, replaced, |result| {
        SettingsMsg::ProxyCaReplaced(result)
    })
}

fn replaced(conn: &Connection, name: &str) -> Result<CaInfo, String> {
    let ca = rustman_serve::generate_ca(name, now_millis())?;
    save_proxy_ca(conn, &ca)?;
    CaInfo::of(&ca)
}

fn on_store(
    state: &mut AppState,
    job: impl FnOnce(&Connection, &str) -> Result<CaInfo, String> + Send + 'static,
    done: impl Fn(Result<CaInfo, String>) -> SettingsMsg + Send + 'static,
) -> Task<Message> {
    state.capture.ca_outcome = None;
    let Some(store) = &state.store else {
        state.capture.ca_outcome = Some(Err("The database isn't open".to_owned()));
        return Task::none();
    };
    let name = proxy_ca_name(&state.data_dir);
    let running = store.read(move |store| job(store.connection(), &name).map_err(StoreError::new));
    Task::perform(running, move |result| Message::Settings(done(result)))
}

pub(super) fn ready_to_export(
    state: &mut AppState,
    result: Result<CaInfo, String>,
) -> Task<Message> {
    match result {
        Ok(info) => {
            let pem = info.cert_pem.clone();
            state.capture.ca = Some(info);
            Task::batch([
                super::capture::authority_changed(state),
                super::import::save_text(FILE_NAME.to_owned(), "Export Certificate", pem),
            ])
        }
        Err(e) => {
            state.capture.ca_outcome = Some(Err(e));
            Task::none()
        }
    }
}

pub(super) fn finish_replacing(state: &mut AppState, result: Result<CaInfo, String>) {
    state.capture.ca_outcome = Some(result.map(|info| {
        let old = state.capture.ca.replace(info);
        match old {
            Some(old) => format!(
                "New certificate created. Remove the old one wherever you trusted it. Its SHA-256 starts with {}.",
                old.fingerprint.get(..23).unwrap_or(&old.fingerprint)
            ),
            None => "Certificate created.".to_owned(),
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn info(fingerprint: &str) -> CaInfo {
        CaInfo {
            name: "n".into(),
            fingerprint: fingerprint.into(),
            cert_pem: "pem".into(),
            created_at: 0,
        }
    }

    #[test]
    fn replacing_names_the_certificate_to_remove() {
        let dir = TempDir::new("capture-ca");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        finish_replacing(&mut state, Ok(info("AA:BB")));
        finish_replacing(&mut state, Ok(info("CC:DD")));
        assert_eq!(state.capture.ca, Some(info("CC:DD")));
        let Some(Ok(message)) = &state.capture.ca_outcome else {
            panic!("the outcome is shown")
        };
        assert!(message.contains("AA:BB"), "{message}");

        finish_replacing(&mut state, Err("no".into()));
        assert_eq!(state.capture.ca, Some(info("CC:DD")), "a failure keeps it");
    }

    #[test]
    fn an_authority_is_made_once_and_only_with_a_vault() {
        let dir = TempDir::new("capture-ca-store");
        let conn = rustman_store::open(dir.path()).unwrap();
        assert!(replaced(&conn, "n").is_err());
        let keys = rustman_store::vault::MemoryKeyStore::default();
        rustman_store::vault::unlock(&conn, dir.path(), &keys, true).unwrap();
        let made = replaced(&conn, "n").unwrap();
        let stored = load_proxy_ca(&conn).unwrap().unwrap();
        assert_eq!(CaInfo::of(&stored).unwrap(), made);
        assert!(!format!("{stored:?}").contains("PRIVATE"));
    }
}
