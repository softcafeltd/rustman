//! The route matcher takes any URL a user saved and any path a caller
//! sends: it must not panic, and a request must match its own path. Seeded;
//! `RUSTMAN_FUZZ_CASES` scales the case count.

use rustman_core::domain::collection::SavedRequest;
use rustman_core::example::SavedExample;
use rustman_core::mock::{Incoming, MockEngine, MockOptions, RouteTable, Routed};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16;
        usize::try_from(value % n as u64).expect("below n")
    }

    fn text(&mut self, pieces: &[&str], most: usize) -> String {
        (0..self.below(most + 1))
            .map(|_| pieces[self.below(pieces.len())])
            .collect()
    }
}

fn cases() -> usize {
    std::env::var("RUSTMAN_FUZZ_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(20_000)
}

#[test]
fn any_url_and_any_path_are_matched_without_panicking() {
    const PIECES: &[&str] = &[
        "/", "//", "{{", "}}", "{", "}", ":", "?", "#", "%", "%2F", "%C3", "é", "漢", "a", "b-",
        "://", "http", " ", "\u{0}", "\\", "$", "..", "{{id}}", ":id", "{x}",
    ];
    let mut rng = Rng(0x51ED_270B_9F3C_A11D);
    for _ in 0..cases() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = rng.text(PIECES, 12);
        let options = MockOptions {
            base_path: rng.text(PIECES, 3),
            ..MockOptions::default()
        };
        let call = Incoming {
            method: "GET".into(),
            path: rng.text(PIECES, 12),
            ..Incoming::default()
        };
        let _ = MockEngine::new(&[request], options).answer(&call, 7);
    }
}

#[test]
fn any_template_and_any_call_render_without_panicking() {
    const PIECES: &[&str] = &[
        "{{", "}}", "{", "}", "\"", "\\", "request.", "path.", "query.", "body", "body.", "$.",
        "[0]", "[", "header.", "$guid", "a", "é", ":", ",", " ", "[?(@.a)]", "..", "*",
    ];
    let mut rng = Rng(0x7E3A_91C4_22D0_F00D);
    for _ in 0..cases() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = "{{base}}/{{a}}".into();
        let body = rng.text(PIECES, 14);
        let example = SavedExample::from_parts("e", 200, "", &[], &body, 0).unwrap();
        request.examples = vec![example];
        let call = Incoming {
            method: "GET".into(),
            path: "/a".into(),
            body: rng.text(PIECES, 10).into_bytes(),
            ..Incoming::default()
        };
        let _ = MockEngine::new(&[request], MockOptions::default()).answer(&call, 0);
    }
}

#[test]
fn a_literal_path_always_matches_itself() {
    const PIECES: &[&str] = &["a", "b", "-", "_", ".", "~", "%20", "%C3%A9", "0", "/"];
    let mut rng = Rng(0x0DDB_1A5E_5BAD_5EED);
    for _ in 0..cases() {
        let path = format!("/{}", rng.text(PIECES, 10));
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = format!("{{{{base}}}}{path}");
        let table = RouteTable::new(&[request], &MockOptions::default());
        let call = Incoming {
            method: "GET".into(),
            path: path.clone(),
            ..Incoming::default()
        };
        assert!(matches!(table.route(&call), Routed::To { .. }), "{path}");
    }
}
