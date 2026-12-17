//! The Cookies dialog over the jar every request shares.

use crate::app::AppState;
use crate::message::CookiesMsg;
use crate::state::cookies::{CookieDraft, CookiesDialog};

pub(super) fn handle(state: &mut AppState, msg: CookiesMsg) {
    if let CookiesMsg::Opened = msg {
        state.chrome.open_menu = None;
        state.cookies_dialog = Some(CookiesDialog::default());
        refresh(state);
        return;
    }
    let jar = state.cookie_jar.clone();
    let Some(dialog) = state.cookies_dialog.as_mut() else {
        return;
    };
    match msg {
        CookiesMsg::Opened => {}
        CookiesMsg::Closed => state.cookies_dialog = None,
        CookiesMsg::Added(domain) => {
            dialog.draft = Some(CookieDraft::new(domain.unwrap_or_default()));
            dialog.error = None;
        }
        CookiesMsg::Edited(index) => {
            dialog.draft = dialog.cookies.get(index).map(CookieDraft::editing);
            dialog.error = None;
        }
        CookiesMsg::FieldChanged(field, text) => {
            if let Some(draft) = dialog.draft.as_mut() {
                *draft.field_mut(field) = text;
            }
        }
        CookiesMsg::FlagToggled(flag) => {
            if let Some(draft) = dialog.draft.as_mut() {
                let value = draft.flag_mut(flag);
                *value = !*value;
            }
        }
        CookiesMsg::DraftCancelled => {
            dialog.draft = None;
            dialog.error = None;
        }
        CookiesMsg::DraftSaved => {
            let Some(draft) = &dialog.draft else { return };
            // An edit replaces the cookie it started from, which comes back
            // if the edited one is refused.
            let saved = draft.cookie().and_then(|cookie| {
                let now = rustman_core::time::now_millis() / 1000;
                if let Some(old) = &draft.original {
                    jar.remove(&old.domain, &old.path, &old.name);
                }
                jar.put(&cookie, now).inspect_err(|_| {
                    if let Some(old) = &draft.original {
                        let _ = jar.put(old, now);
                    }
                })
            });
            match saved {
                Ok(()) => {
                    dialog.draft = None;
                    dialog.error = None;
                    refresh(state);
                }
                Err(error) => dialog.error = Some(error),
            }
        }
        CookiesMsg::Deleted(index) => {
            if let Some(cookie) = dialog.cookies.get(index) {
                jar.remove(&cookie.domain, &cookie.path, &cookie.name);
            }
            refresh(state);
        }
        CookiesMsg::DomainDeleted(domain) => {
            jar.remove_domain(&domain);
            refresh(state);
        }
        CookiesMsg::AllCleared => {
            jar.clear();
            refresh(state);
            state.status_message =
                Some("Cookies cleared: the next request starts without any".to_owned());
        }
    }
}

fn refresh(state: &mut AppState) {
    let cookies = state.cookie_jar.list();
    if let Some(dialog) = state.cookies_dialog.as_mut() {
        dialog.cookies = cookies;
    }
}

#[cfg(test)]
mod tests {
    use crate::message::{CookiesMsg, Message};
    use crate::services::http::StoredCookie;
    use crate::state::cookies::{CookieField, CookieFlag};

    fn send(state: &mut crate::app::AppState, msg: CookiesMsg) {
        let _ = crate::app::update::update(state, Message::Cookies(msg));
    }

    fn cookie(domain: &str, name: &str, value: &str) -> StoredCookie {
        StoredCookie {
            domain: domain.into(),
            host_only: true,
            path: "/".into(),
            name: name.into(),
            value: value.into(),
            ..StoredCookie::default()
        }
    }

    #[test]
    fn cookies_are_added_edited_and_deleted_through_the_dialog() {
        let dir = crate::test_support::TempDir::new("cookies-dialog");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state
            .cookie_jar
            .put(&cookie("api.test", "session", "abc"), 0)
            .unwrap();
        state
            .cookie_jar
            .put(&cookie("other.test", "theme", "dark"), 0)
            .unwrap();
        send(&mut state, CookiesMsg::Opened);
        assert_eq!(state.cookies_dialog.as_ref().unwrap().cookies.len(), 2);
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, CookiesMsg::Edited(0));
        send(
            &mut state,
            CookiesMsg::FieldChanged(CookieField::Name, "sid".into()),
        );
        send(
            &mut state,
            CookiesMsg::FieldChanged(CookieField::Value, "xyz".into()),
        );
        send(&mut state, CookiesMsg::FlagToggled(CookieFlag::HttpOnly));
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, CookiesMsg::DraftSaved);
        let names: Vec<(String, String, bool)> = state
            .cookie_jar
            .list()
            .into_iter()
            .map(|c| (c.name, c.value, c.http_only))
            .collect();
        assert_eq!(
            names,
            [
                ("sid".into(), "xyz".into(), true),
                ("theme".into(), "dark".into(), false)
            ],
            "a renamed cookie replaces the old one"
        );

        send(&mut state, CookiesMsg::Added(Some("api.test".into())));
        send(
            &mut state,
            CookiesMsg::FieldChanged(CookieField::Name, "bad name".into()),
        );
        send(&mut state, CookiesMsg::DraftSaved);
        let dialog = state.cookies_dialog.as_ref().unwrap();
        assert!(
            dialog.error.is_some() && dialog.draft.is_some(),
            "a refused cookie keeps the editor open with the reason"
        );
        send(
            &mut state,
            CookiesMsg::FieldChanged(CookieField::Name, "lang".into()),
        );
        send(
            &mut state,
            CookiesMsg::FieldChanged(CookieField::Expires, "2999-01-01".into()),
        );
        send(&mut state, CookiesMsg::DraftSaved);
        assert_eq!(state.cookie_jar.list().len(), 3);

        send(&mut state, CookiesMsg::Deleted(0));
        assert!(
            state.cookie_jar.list().iter().all(|c| c.name != "lang"),
            "the list is by domain, then name"
        );
        assert_eq!(state.cookie_jar.list().len(), 2);
        send(&mut state, CookiesMsg::DomainDeleted("api.test".into()));
        assert_eq!(state.cookie_jar.list().len(), 1);
        send(&mut state, CookiesMsg::AllCleared);
        assert!(state.cookie_jar.list().is_empty());
        assert!(state.cookies_dialog.as_ref().unwrap().cookies.is_empty());
    }

    #[test]
    fn the_jar_survives_a_new_client() {
        let dir = crate::test_support::TempDir::new("cookies-client");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state
            .cookie_jar
            .put(&cookie("api.test", "session", "abc"), 0)
            .unwrap();
        state.invalidate_http_client();
        let _ = state.http().unwrap();
        assert_eq!(
            state.cookie_jar.list().len(),
            1,
            "changing network settings keeps the cookies"
        );
    }
}
