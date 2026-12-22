//! Fuzz tests for the event stream parser: no input makes it panic, where a
//! stream is cut never matters, and what is written reads back.
//!
//! Runs are seeded, so failures reproduce. `RUSTMAN_FUZZ_CASES` scales the
//! case counts up for long runs.

use rustman_core::sse::{SseEvent, SseParser, parse, to_text};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let wide = usize::try_from(x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33).unwrap();
        wide % n
    }

    fn bytes(&mut self) -> Vec<u8> {
        const PIECES: [&[u8]; 16] = [
            b"data:",
            b"data: ",
            b"event: ",
            b"id: ",
            b"retry: ",
            b"99999999999999999999999",
            b"\n",
            b"\r",
            b"\r\n",
            b"\n\n",
            b":",
            b"\0",
            b"\xEF\xBB\xBF",
            b"\xC3",
            b"\xA9",
            b"{\"a\":1}",
        ];
        (0..self.below(40))
            .flat_map(|_| PIECES[self.below(PIECES.len())])
            .copied()
            .collect()
    }
}

fn cases() -> u64 {
    std::env::var("RUSTMAN_FUZZ_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(5_000)
}

#[test]
fn where_a_stream_is_cut_never_changes_its_events() {
    for seed in 0..cases() {
        let mut rng = Rng::new(seed);
        let stream = rng.bytes();
        let whole = SseParser::default().push(&stream);
        let mut parser = SseParser::default();
        let mut events = Vec::new();
        let mut rest = stream.as_slice();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(1 + rng.below(rest.len()));
            events.extend(parser.push(piece));
            rest = after;
        }
        assert_eq!(events, whole, "seed {seed}: {stream:?}");
        assert_eq!(parse(&to_text(&whole)), whole, "seed {seed}: {stream:?}");
    }
}

#[test]
fn an_event_never_outgrows_the_limit() {
    for seed in 0..cases() {
        let mut rng = Rng::new(seed);
        let limit = rng.below(64);
        let stream = rng.bytes();
        for event in SseParser::with_limit(limit).push(&stream) {
            let SseEvent { event, data, .. } = event;
            assert!(event.len() + data.len() <= 3 * limit, "seed {seed}");
        }
    }
}
