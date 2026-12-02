use rustman_core::json_path::{JsonPath, MAX_SELECTED, filter_body};
use serde_json::Value;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next_u64() % n as u64).expect("below n")
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

fn cases() -> usize {
    std::env::var("RUSTMAN_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2_000)
}

const PIECES: &[&str] = &[
    "$",
    ".",
    "..",
    "[",
    "]",
    "*",
    "a",
    "b",
    "0",
    "-1",
    "1",
    ":",
    "?",
    "(",
    ")",
    "@",
    "==",
    "!=",
    "<",
    ">=",
    "'",
    "\"",
    "x y",
    " ",
    "true",
    "null",
    "3.5",
    "\\",
    "é",
    "日",
    "[*]",
    ".a",
    "['b']",
    "[?(@.a > 1)]",
    "[0:2]",
    "..a",
];

fn random_path(rng: &mut Rng) -> String {
    let mut path = String::new();
    if rng.below(10) < 8 {
        path.push('$');
    }
    for _ in 0..rng.below(12) {
        path.push_str(rng.pick(PIECES));
    }
    path
}

fn random_json(rng: &mut Rng, depth: usize) -> Value {
    match rng.below(if depth > 4 { 5 } else { 7 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.below(2) == 0),
        2 => Value::from(i64::try_from(rng.below(100)).unwrap() - 50),
        3 => Value::from(f64::from(u32::try_from(rng.below(1000)).unwrap()) / 10.0),
        4 => Value::String(rng.pick(PIECES).to_string()),
        5 => Value::Array(
            (0..rng.below(5))
                .map(|_| random_json(rng, depth + 1))
                .collect(),
        ),
        _ => Value::Object(
            (0..rng.below(5))
                .map(|_| (rng.pick(PIECES).to_string(), random_json(rng, depth + 1)))
                .collect(),
        ),
    }
}

#[test]
fn random_paths_over_random_json_never_panic() {
    let mut rng = Rng::new(0xC0FFEE);
    for _ in 0..cases() {
        let path = random_path(&mut rng);
        let json = random_json(&mut rng, 0);
        if let Ok(parsed) = JsonPath::parse(&path) {
            let selection = parsed.select(&json);
            assert!(selection.items.len() <= MAX_SELECTED);
        }
        let _ = filter_body(&json.to_string(), &path);
    }
}

#[test]
fn arbitrary_bytes_as_a_path_never_panic() {
    let mut rng = Rng::new(7);
    for _ in 0..cases() {
        let bytes: Vec<u8> = (0..rng.below(40))
            .map(|_| u8::try_from(rng.below(256)).unwrap())
            .collect();
        let text = String::from_utf8_lossy(&bytes);
        let _ = JsonPath::parse(&text);
    }
}

#[test]
fn a_wide_recursive_query_stays_capped() {
    let wide = Value::Array(
        (0..200)
            .map(|_| Value::Array((0..200).map(Value::from).collect()))
            .collect(),
    );
    let selection = JsonPath::parse("$..*").unwrap().select(&wide);
    assert!(selection.items.len() <= MAX_SELECTED);
    assert!(selection.truncated);
}
