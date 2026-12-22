//! Keeps credentials out of history, and puts them back from the saved
//! request when a masked entry is opened again.

use crate::domain::collection::SavedRequest;
use crate::domain::request::KeyValue;
use crate::leaks::MASK;
use crate::secrets::{auth_credentials, is_secret_value, request_credentials};

/// Replaces every credential of `request` with [`MASK`]. `{{variable}}`
/// references stay, since they name a secret rather than hold it.
pub fn mask_credentials(request: &mut SavedRequest) {
    for value in request_credentials(request) {
        if is_secret_value(value) {
            MASK.clone_into(value);
        }
    }
}

/// Fills the masked credentials of `request` from `live`, the saved request
/// it was sent from with its inherited auth filled in. One without a match is
/// blanked, so a mask is never sent. Returns how many were blanked.
pub fn restore_credentials(request: &mut SavedRequest, live: Option<&SavedRequest>) -> usize {
    if let Some(live) = live {
        let mut auth = request.auth_settings();
        let mut live_auth = live.auth_settings();
        for (masked, live) in auth_credentials(&mut auth).zip(auth_credentials(&mut live_auth)) {
            if masked == MASK && !live.is_empty() {
                masked.clone_from(live);
            }
        }
        request.apply_auth(auth);
        let mut live_options = live.protocol_options.clone();
        for (masked, live) in request
            .protocol_options
            .credentials()
            .zip(live_options.credentials())
        {
            if masked == MASK {
                masked.clone_from(live);
            }
        }
        restore_rows(&mut request.headers, &live.headers);
        restore_rows(&mut request.cookies, &live.cookies);
    }
    request_credentials(request)
        .filter(|value| *value == MASK)
        .map(String::clear)
        .count()
}

fn restore_rows(masked: &mut [KeyValue], live: &[KeyValue]) {
    let mut used = vec![false; live.len()];
    for row in masked.iter_mut().filter(|row| row.value == MASK) {
        let found = live.iter().enumerate().find(|(index, candidate)| {
            !used[*index] && candidate.key.trim().eq_ignore_ascii_case(row.key.trim())
        });
        if let Some((index, candidate)) = found {
            used[index] = true;
            row.value.clone_from(&candidate.value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, value: &str) -> KeyValue {
        KeyValue {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            enabled: true,
            description: String::new(),
        }
    }

    fn live() -> SavedRequest {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.bearer_token = "t0ken-value".into();
        request.basic_pass = "{{password}}".into();
        request.headers = vec![
            row("X-Api-Key", "first"),
            row("X-Tag", "plain"),
            row("x-api-key", "second"),
        ];
        request.cookies = vec![row("sid", "cookie-value")];
        request
    }

    #[test]
    fn masking_hides_credentials_and_keeps_references_and_plain_rows() {
        let mut masked = live();
        mask_credentials(&mut masked);
        assert_eq!(masked.bearer_token, MASK);
        assert_eq!(masked.basic_pass, "{{password}}");
        assert_eq!(masked.api_key_value, "", "an empty value stays empty");
        assert_eq!(masked.headers[1].value, "plain");
        let json = serde_json::to_string(&masked).unwrap();
        for secret in ["t0ken-value", "first", "second", "cookie-value"] {
            assert!(!json.contains(secret), "{secret}");
        }
    }

    #[test]
    fn a_masked_request_gets_its_values_back_from_the_live_one() {
        let live = live();
        let mut masked = live.clone();
        mask_credentials(&mut masked);
        assert_eq!(restore_credentials(&mut masked, Some(&live)), 0);
        assert_eq!(
            serde_json::to_value(&masked).unwrap(),
            serde_json::to_value(&live).unwrap()
        );
    }

    #[test]
    fn a_mask_without_a_live_value_is_blanked_and_counted() {
        let mut masked = live();
        mask_credentials(&mut masked);
        let mut changed = live();
        changed.headers.pop();
        let mut partly = masked.clone();
        assert_eq!(restore_credentials(&mut partly, Some(&changed)), 1);
        assert_eq!(partly.headers[2].value, "");

        assert_eq!(restore_credentials(&mut masked, None), 4);
        assert_eq!(masked.bearer_token, "");
        assert!(!serde_json::to_string(&masked).unwrap().contains(MASK));
    }
}
