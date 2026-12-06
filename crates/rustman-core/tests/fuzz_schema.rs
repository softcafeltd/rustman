use std::time::{Duration, Instant};

use rustman_core::schema::{parse_and_validate, validate};
use serde_json::{Map, Value, json};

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

const KEYWORDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "items",
    "enum",
    "const",
    "minimum",
    "maximum",
    "minLength",
    "maxLength",
    "pattern",
    "format",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "$ref",
    "additionalProperties",
    "minItems",
    "maxItems",
    "uniqueItems",
    "multipleOf",
    "if",
    "then",
    "else",
    "$defs",
    "dependentRequired",
    "patternProperties",
    "$schema",
    "contains",
];

const TYPES: &[&str] = &[
    "string", "number", "integer", "boolean", "null", "array", "object", "nope",
];

const PATTERNS: &[&str] = &[
    "^a+$",
    "(",
    "[",
    "(a+)+$",
    r"\d{3}",
    r"^\p{L}+$",
    r"(?<n>x)\k<n>",
    "*",
];

const REFS: &[&str] = &[
    "#",
    "#/$defs/a",
    "#/nope",
    "http://127.0.0.1:1/x",
    "file:///x",
    "other.json",
    "#/properties/p",
    "",
];

fn scalar(rng: &mut Rng) -> Value {
    match rng.below(8) {
        0 => Value::Null,
        1 => json!(rng.below(100)),
        2 => json!(-(i64::try_from(rng.below(100)).unwrap_or(0))),
        3 => json!(rng.below(1000) as f64 / 7.0),
        4 => json!(rng.below(2) == 0),
        5 => json!(u64::MAX),
        6 => json!("a".repeat(rng.below(20))),
        _ => json!(rng.pick(PATTERNS)),
    }
}

fn instance(rng: &mut Rng, depth: usize) -> Value {
    if depth == 0 || rng.below(3) == 0 {
        return scalar(rng);
    }
    if rng.below(2) == 0 {
        Value::Array(
            (0..rng.below(4))
                .map(|_| instance(rng, depth - 1))
                .collect(),
        )
    } else {
        let mut map = Map::new();
        for _ in 0..rng.below(4) {
            map.insert(
                (*rng.pick(&["p", "a", "id", "x"])).to_owned(),
                instance(rng, depth - 1),
            );
        }
        Value::Object(map)
    }
}

fn keyword_value(rng: &mut Rng, key: &str, depth: usize) -> Value {
    match key {
        "type" => {
            if rng.below(3) == 0 {
                json!([*rng.pick(TYPES), *rng.pick(TYPES)])
            } else {
                json!(*rng.pick(TYPES))
            }
        }
        "pattern" => json!(*rng.pick(PATTERNS)),
        "$ref" => json!(*rng.pick(REFS)),
        "required" | "enum" => Value::Array((0..rng.below(3)).map(|_| scalar(rng)).collect()),
        "properties" | "patternProperties" | "$defs" | "dependentRequired" => {
            let mut map = Map::new();
            for _ in 0..rng.below(3) {
                map.insert(
                    (*rng.pick(&["p", "a", "id", "^a"])).to_owned(),
                    schema(rng, depth.saturating_sub(1)),
                );
            }
            Value::Object(map)
        }
        "allOf" | "anyOf" | "oneOf" => Value::Array(
            (0..rng.below(3))
                .map(|_| schema(rng, depth.saturating_sub(1)))
                .collect(),
        ),
        "items" | "not" | "if" | "then" | "else" | "contains" | "additionalProperties" => {
            schema(rng, depth.saturating_sub(1))
        }
        _ => scalar(rng),
    }
}

fn schema(rng: &mut Rng, depth: usize) -> Value {
    match rng.below(10) {
        0 => return json!(true),
        1 => return json!(false),
        2 => return scalar(rng),
        _ => {}
    }
    let mut map = Map::new();
    for _ in 0..=rng.below(4) {
        let key = *rng.pick(KEYWORDS);
        let value = keyword_value(rng, key, depth);
        map.insert(key.to_owned(), value);
    }
    Value::Object(map)
}

#[test]
fn random_schemas_and_instances_never_panic_or_hang() {
    let mut rng = Rng::new(0x5C4E_3A01);
    let started = Instant::now();
    for _ in 0..cases() {
        let schema = schema(&mut rng, 3);
        let instance = instance(&mut rng, 3);
        let _ = validate(&schema, &instance);
    }
    assert!(
        started.elapsed() < Duration::from_secs(120),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn random_text_never_panics() {
    let mut rng = Rng::new(0xFEED_0002);
    let alphabet = [
        '{', '}', '[', ']', '"', ':', ',', 'a', '1', ' ', '$', '\\', 'é', '\0',
    ];
    for _ in 0..cases() {
        let mut text = || -> String { (0..rng.below(40)).map(|_| *rng.pick(&alphabet)).collect() };
        let (schema_text, body) = (text(), text());
        let _ = parse_and_validate(&schema_text, &body);
    }
}

#[test]
fn a_catastrophic_pattern_is_bounded() {
    let schema = json!({"pattern": "(a+)+$"});
    let started = Instant::now();
    let _ = validate(&schema, &json!(format!("{}!", "a".repeat(40))));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}
