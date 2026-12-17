use iced::Task;

use crate::app::AppState;
use crate::message::{Message, SettingsMsg, TlsOption};
use crate::services::http::TlsPin;

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

fn apply_theme(state: &mut AppState, idx: usize) {
    state.theme_idx = idx;
    crate::ui::theme::Palette::set_theme_idx(idx);
    for tab in &mut state.tabs.tabs {
        tab.sync_editor_themes();
    }
    state
        .curl_modal_editor
        .set_theme(crate::ui::theme::Palette::code_editor_style());
}

fn theme_for_mode(mode: iced::theme::Mode) -> usize {
    match mode {
        iced::theme::Mode::Dark => crate::ui::theme::APPLE_DARK,
        iced::theme::Mode::Light | iced::theme::Mode::None => crate::ui::theme::APPLE_LIGHT,
    }
}

pub(super) fn handle(state: &mut AppState, msg: SettingsMsg) -> Task<Message> {
    match msg {
        SettingsMsg::PageSelected(page) => state.settings_page = Some(page),
        SettingsMsg::Closed => state.settings_page = None,
        SettingsMsg::ThemeChanged(idx) => {
            state.appearance_auto = false;
            apply_theme(state, idx);
        }
        SettingsMsg::AppearanceAutomatic => {
            state.appearance_auto = true;
            return iced::system::theme()
                .map(|mode| Message::Settings(SettingsMsg::SystemThemeChanged(mode)));
        }
        SettingsMsg::SystemThemeChanged(mode) => {
            if state.appearance_auto {
                apply_theme(state, theme_for_mode(mode));
            }
        }
        SettingsMsg::LayoutDirectionToggled => state.horizontal_layout = !state.horizontal_layout,
        SettingsMsg::ZoomSelected(scale) => state.ui_scale = scale.clamp(MIN_ZOOM, MAX_ZOOM),
        SettingsMsg::DefaultTimeoutChanged(v) => {
            state.default_timeout_ms = v.trim().parse().unwrap_or(0);
            state.default_timeout_text = v;
        }
        SettingsMsg::GitNameChanged(name) => state.git_user_name = name,
        SettingsMsg::GitEmailChanged(email) => state.git_user_email = email,
        SettingsMsg::GlobalPreRequestScriptEdited(action) => {
            state.global_pre_request_editor.perform(action)
        }
        SettingsMsg::GlobalTestScriptEdited(action) => state.global_test_editor.perform(action),
        SettingsMsg::TlsOptionToggled(option) => toggle_tls(state, option),
        SettingsMsg::NetworkEdited(field, text) => {
            *state.network_draft.field_mut(field) = text;
            state.network_error = None;
        }
        SettingsMsg::NetworkBrowse(field) => return browse(field),
        SettingsMsg::NetworkApplied => apply_network(state),
        SettingsMsg::NetworkReverted => {
            state.network_draft = state.network.clone();
            state.network_error = None;
        }
    }
    Task::none()
}

/// Uses the edited network settings once a client builds with them; a
/// refusal keeps the settings and client in use and says why.
fn apply_network(state: &mut AppState) {
    match state.build_http_client(&state.network_draft) {
        Ok(client) => {
            state.network = state.network_draft.clone();
            state.network_error = None;
            state.http_client = std::cell::OnceCell::from(client);
        }
        Err(error) => state.network_error = Some(error),
    }
}

fn browse(field: crate::state::network::NetworkField) -> Task<Message> {
    Task::perform(
        async {
            rfd::AsyncFileDialog::new()
                .add_filter("PEM", &["pem", "crt", "cer", "key"])
                .add_filter("All files", &["*"])
                .set_title("Choose a PEM file")
                .pick_file()
                .await
                .map(|file| file.path().display().to_string())
        },
        move |picked| match picked {
            Some(path) => Message::Settings(SettingsMsg::NetworkEdited(field, path)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

fn toggle_tls(state: &mut AppState, option: TlsOption) {
    let tls = &mut state.tls_options;
    match option {
        TlsOption::AcceptInvalidCerts => tls.accept_invalid_certs = !tls.accept_invalid_certs,
        TlsOption::Http1Only => tls.http1_only = !tls.http1_only,
        TlsOption::ForceTls12 => tls.pin = toggled_pin(tls.pin, TlsPin::Tls12),
        TlsOption::ForceTls13 => tls.pin = toggled_pin(tls.pin, TlsPin::Tls13),
    }
    // The client owns its TLS config and pool, so a change needs a new one.
    state.invalidate_http_client();
}

/// Selecting the active pin clears it; selecting another replaces it.
fn toggled_pin(current: TlsPin, selected: TlsPin) -> TlsPin {
    if current == selected {
        TlsPin::Any
    } else {
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings::Page;

    fn app() -> (AppState, crate::test_support::TempDir) {
        let dir = crate::test_support::TempDir::new("settings");
        (crate::app::boot::load(dir.path().to_path_buf()), dir)
    }

    fn send(state: &mut AppState, msg: SettingsMsg) -> Task<Message> {
        crate::app::update::update(state, Message::Settings(msg))
    }

    #[test]
    fn automatic_appearance_follows_the_system_until_a_theme_is_picked() {
        use crate::ui::theme::{APPLE_DARK, APPLE_LIGHT};
        use iced::theme::Mode;
        let (mut state, dir) = app();
        assert!(state.appearance_auto, "a first launch follows the system");
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::Dark));
        assert_eq!(state.theme_idx, APPLE_DARK);
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::None));
        assert_eq!(state.theme_idx, APPLE_LIGHT, "no preference reads as light");

        crate::app::session::persist_session(&mut state);
        drop(state);
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(state.appearance_auto, "Automatic survives a restart");

        let _ = send(&mut state, SettingsMsg::ThemeChanged(2));
        assert!(!state.appearance_auto);
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::Dark));
        assert_eq!(state.theme_idx, 2, "a picked theme ignores the system");
        let _ = send(&mut state, SettingsMsg::AppearanceAutomatic);
        assert!(state.appearance_auto);
        crate::ui::theme::Palette::set_theme_idx(crate::ui::theme::DEFAULT_THEME);
    }

    #[test]
    fn settings_open_on_a_page_and_close() {
        let (mut state, _dir) = app();
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::General));
        assert_eq!(state.settings_page, Some(Page::General));
        assert!(
            state.any_visible_code_editor_focused(),
            "app undo stands down for the script editors"
        );
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::Appearance));
        assert!(!state.any_visible_code_editor_focused());
        let _ = send(&mut state, SettingsMsg::Closed);
        assert_eq!(state.settings_page, None);
    }

    #[test]
    fn zoom_choices_are_clamped_like_the_shortcuts() {
        let (mut state, _dir) = app();
        let _ = send(&mut state, SettingsMsg::ZoomSelected(1.25));
        assert!((state.ui_scale - 1.25).abs() < f64::EPSILON);
        let _ = send(&mut state, SettingsMsg::ZoomSelected(9.0));
        assert!((state.ui_scale - MAX_ZOOM).abs() < f64::EPSILON);
    }

    #[test]
    fn the_identity_is_kept_in_settings_and_never_written_to_git_config() {
        let (mut state, _dir) = app();
        assert_eq!(
            send(&mut state, SettingsMsg::GitNameChanged("Ada".into())).units(),
            0
        );
        assert_eq!(
            send(
                &mut state,
                SettingsMsg::GitEmailChanged("ada@example.invalid".into())
            )
            .units(),
            0
        );
        assert_eq!(
            (state.git_user_name.as_str(), state.git_user_email.as_str()),
            ("Ada", "ada@example.invalid")
        );
    }

    #[test]
    fn the_tls_version_pins_exclude_each_other() {
        let (mut state, _dir) = app();
        let _ = send(
            &mut state,
            SettingsMsg::TlsOptionToggled(TlsOption::ForceTls12),
        );
        let _ = send(
            &mut state,
            SettingsMsg::TlsOptionToggled(TlsOption::ForceTls13),
        );
        assert_eq!(state.tls_options.pin, TlsPin::Tls13);
    }
}
