//! Fuzz and property tests for the script engine.
//!
//! Scripts arrive inside shared collections and run in the host app's
//! process, whose release build aborts on panic. So `run` must return
//! `Ok` or `Err` for any source text and any host input: no panic, no
//! stack overflow, no unbounded allocation.
//!
//! Runs are seeded, so failures reproduce. `RUSTMAN_FUZZ_CASES` scales the
//! case counts up for long runs.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::process::Command;
use std::sync::Once;
use std::time::Instant;

use rustman_engine::{Effect, HostInput, ResponseInput, run};

// ── Support ──────────────────────────────────────────────────────────────────

/// xorshift64*: small, fast and good enough to drive input generators.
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
        (self.next_u64() % n as u64) as usize
    }

    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next_u64() as u8).collect()
    }

    fn char(&mut self) -> char {
        const TRICKY: &[char] = &[
            '\0',
            '\t',
            '\n',
            '\r',
            '"',
            '\\',
            '/',
            '{',
            '}',
            '.',
            'é',
            '\u{301}',
            '\u{202e}',
            '€',
            '中',
            '😀',
            '\u{10ffff}',
            '٣',
        ];
        match self.below(4) {
            0 | 1 => char::from(self.range(0x20, 0x7e) as u8),
            2 => *self.pick(TRICKY),
            _ => char::from_u32(self.range(0xa0, 0xd7ff) as u32).expect("below the surrogates"),
        }
    }

    fn text(&mut self, max_len: usize) -> String {
        let len = self.below(max_len + 1);
        (0..len).map(|_| self.char()).collect()
    }
}

fn cases(default: usize) -> usize {
    std::env::var("RUSTMAN_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn panic_message<R>(f: impl FnOnce() -> R) -> Option<String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let default = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !QUIET.with(Cell::get) {
                default(info);
            }
        }));
    });
    QUIET.with(|q| q.set(true));
    let result = panic::catch_unwind(AssertUnwindSafe(f));
    QUIET.with(|q| q.set(false));
    let payload = result.err()?;
    Some(
        payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic payload>".to_owned()),
    )
}

fn shrink(input: &str, fails: impl Fn(&str) -> bool) -> String {
    let mut current: Vec<char> = input.chars().collect();
    let mut chunk = (current.len() / 2).max(1);
    loop {
        let mut i = 0;
        while i + chunk <= current.len() {
            let candidate: String = current[..i].iter().chain(&current[i + chunk..]).collect();
            if fails(&candidate) {
                current = candidate.chars().collect();
            } else {
                i += chunk;
            }
        }
        if chunk == 1 {
            break;
        }
        chunk /= 2;
    }
    current.into_iter().collect()
}

/// Runs `script` on `cases` generated sources and fails with a shrunk
/// reproducer on the first panic or message-less error.
fn fuzz(seed: u64, cases: usize, mut generate: impl FnMut(&mut Rng) -> String) {
    let mut rng = Rng::new(seed);
    for case in 0..cases {
        let source = generate(&mut rng);
        let input = host_input(&mut rng);
        let check = |source: &str| {
            if let Err(e) = run(source, input.clone()) {
                assert!(!e.message.is_empty(), "an error without a message");
            }
        };
        if let Some(message) = panic_message(|| check(&source)) {
            let small = shrink(&source, |s| panic_message(|| check(s)).is_some());
            panic!(
                "case {case} of seed {seed:#x} panicked: {message}\n  minimal script: {small:?}"
            );
        }
    }
}

// ── Generators ───────────────────────────────────────────────────────────────

/// `text` as a string literal of the language: only `\` and `"` need
/// escaping; newlines may stay literal.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn base64ish(rng: &mut Rng) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/-_=";
    let len = rng.below(48);
    (0..len).map(|_| char::from(*rng.pick(ALPHABET))).collect()
}

fn json_text(rng: &mut Rng, depth: usize) -> String {
    match rng.below(if depth == 0 { 5 } else { 8 }) {
        0 => "null".into(),
        1 => (*rng.pick(&[
            "true",
            "false",
            "0",
            "-0",
            "1e309",
            "-1e309",
            "1.5e-400",
            "18446744073709551616",
            "9007199254740993",
            "0.1",
        ]))
        .into(),
        2 => serde_json_string(&rng.text(8)),
        3 => (*rng.pick(&["{", "[1,", "\"\\uD800\"", "\"\\u", "nul", "", "  "])).into(),
        4 => rng.text(6),
        5 => format!(
            "[{}]",
            (0..rng.below(4))
                .map(|_| json_text(rng, depth - 1))
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => format!(
            "{{{}}}",
            (0..rng.below(4))
                .map(|_| format!(
                    "{}:{}",
                    serde_json_string(&rng.text(4)),
                    json_text(rng, depth - 1)
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

fn serde_json_string(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

fn jwtish(rng: &mut Rng) -> String {
    use base64::Engine as _;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let segment = |rng: &mut Rng| match rng.below(3) {
        0 => engine.encode(json_text(rng, 2)),
        1 => engine.encode(rng.bytes(12)),
        _ => base64ish(rng),
    };
    let parts = rng.range(0, 4);
    let joined = (0..parts)
        .map(|_| segment(rng))
        .collect::<Vec<_>>()
        .join(".");
    if rng.chance(30) {
        format!("Bearer {joined}")
    } else {
        joined
    }
}

fn host_input(rng: &mut Rng) -> HostInput {
    let pairs = |rng: &mut Rng| -> Vec<(String, String)> {
        (0..rng.below(4))
            .map(|_| {
                let key = (*rng.pick(&["Authorization", "token", "x", "", "ü"])).to_owned();
                let value = match rng.below(3) {
                    0 => jwtish(rng),
                    1 => json_text(rng, 2),
                    _ => rng.text(10),
                };
                (key, value)
            })
            .collect()
    };
    HostInput {
        env_vars: pairs(rng),
        headers: pairs(rng),
        cookies: pairs(rng),
        body: json_text(rng, 3),
        url: rng.text(12),
        response: rng.chance(50).then(|| ResponseInput {
            status: rng.below(65536) as u16,
            body: json_text(rng, 3),
        }),
    }
}

const BUILTINS: &[&str] = &[
    "env",
    "set_env",
    "header",
    "headers",
    "set_header",
    "cookie",
    "body",
    "set_body",
    "url",
    "test",
    "print",
    "base64_decode",
    "base64_encode",
    "jwt_decode",
    "json_parse",
    "json_stringify",
    "aes_encrypt",
    "aes_decrypt",
    "contains",
    "nope",
];

fn expr(rng: &mut Rng, depth: usize) -> String {
    if depth == 0 {
        return atom(rng);
    }
    match rng.below(9) {
        0 | 1 => atom(rng),
        2 => format!("({})", expr(rng, depth - 1)),
        3 => format!("!{}", expr(rng, depth - 1)),
        4 => {
            let op = *rng.pick(&["+", "-", "==", "!=", "<", ">", "<=", ">=", "&&", "||"]);
            format!("{} {op} {}", expr(rng, depth - 1), expr(rng, depth - 1))
        }
        5 => {
            let args: Vec<String> = (0..rng.below(4)).map(|_| expr(rng, depth - 1)).collect();
            format!("{}({})", rng.pick(BUILTINS), args.join(", "))
        }
        6 => format!(
            "{}.{}",
            expr(rng, depth - 1),
            rng.pick(&["payload", "header", "sub", "status", "a", "length"])
        ),
        7 => format!(
            "{}.{}({})",
            expr(rng, depth - 1),
            rng.pick(&["json", "text", "contains", "nope"]),
            if rng.chance(50) {
                expr(rng, depth - 1)
            } else {
                String::new()
            }
        ),
        _ => atom(rng),
    }
}

fn atom(rng: &mut Rng) -> String {
    match rng.below(10) {
        0 => (*rng.pick(&[
            "0",
            "1",
            "1.5",
            "1.",
            "007",
            "0.1",
            "99999999999999999999999",
            "1e309",
            "200",
        ]))
        .into(),
        1 => "9".repeat(rng.range(300, 400)),
        2 => (*rng.pick(&["true", "false", "null", "x", "y", "response", "status"])).into(),
        3 => literal(&rng.text(12)),
        4 => literal(&base64ish(rng)),
        5 => literal(&jwtish(rng)),
        6 => literal(&json_text(rng, 3)),
        7 => "response".into(),
        _ => literal(""),
    }
}

fn statement(rng: &mut Rng, depth: usize) -> String {
    match rng.below(if depth == 0 { 2 } else { 3 }) {
        0 => format!(
            "let {} = {}\n",
            rng.pick(&["x", "y", "response", "_", "é"]),
            expr(rng, 3)
        ),
        1 => format!(
            "{}{}\n",
            expr(rng, 3),
            if rng.chance(50) { ";" } else { "" }
        ),
        _ => {
            let then: String = (0..rng.below(3))
                .map(|_| statement(rng, depth - 1))
                .collect();
            let otherwise = if rng.chance(50) {
                let body: String = (0..rng.below(3))
                    .map(|_| statement(rng, depth - 1))
                    .collect();
                format!(" else {{\n{body}}}")
            } else {
                String::new()
            };
            format!("if {} {{\n{then}}}{otherwise}\n", expr(rng, 2))
        }
    }
}

fn program(rng: &mut Rng) -> String {
    (0..rng.range(1, 6)).map(|_| statement(rng, 2)).collect()
}

const TOKENS: &[&str] = &[
    "let",
    "if",
    "else",
    "true",
    "false",
    "null",
    "x",
    "response",
    "env",
    "test",
    "(",
    ")",
    "{",
    "}",
    ",",
    ".",
    ";",
    "+",
    "-",
    "!",
    "=",
    "==",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "&&",
    "||",
    "&",
    "|",
    "0",
    "1.5",
    "1.",
    "1..2",
    "\"s\"",
    "\"\\q\"",
    "\"unterminated",
    "\"\\\"",
    "// c\n",
    "\n",
    " ",
    "@",
    "#",
    "'",
    "`",
    "é",
    "٣",
    "😀",
    "\u{0}",
];

// ── No panics ────────────────────────────────────────────────────────────────

#[test]
fn random_text_never_panics() {
    fuzz(0xE_0001, cases(20_000), |rng| rng.text(60));
}

#[test]
fn random_bytes_never_panic() {
    fuzz(0xE_0002, cases(10_000), |rng| {
        let len = rng.below(80);
        String::from_utf8_lossy(&rng.bytes(len)).into_owned()
    });
}

#[test]
fn token_soup_never_panics() {
    fuzz(0xE_0003, cases(20_000), |rng| {
        (0..rng.range(1, 30))
            .map(|_| format!("{} ", rng.pick(TOKENS)))
            .collect()
    });
}

#[test]
fn generated_programs_never_panic() {
    fuzz(0xE_0004, cases(20_000), program);
}

#[test]
fn mutated_programs_never_panic() {
    fuzz(0xE_0005, cases(10_000), |rng| {
        let mut chars: Vec<char> = program(rng).chars().collect();
        for _ in 0..rng.range(1, 4) {
            let at = rng.below(chars.len() + 1);
            if at < chars.len() && rng.chance(50) {
                chars.remove(at);
            } else {
                let c = *rng.pick(&['(', ')', '{', '}', '"', '\\', '.', ',', '!', '=', ' ', '\n']);
                chars.insert(at, c);
            }
        }
        chars.into_iter().collect()
    });
}

/// Every built-in on random input of the shape it expects.
#[test]
fn builtins_on_random_input_never_panic() {
    fuzz(0xE_0006, cases(20_000), |rng| {
        let arg = |rng: &mut Rng| match rng.below(6) {
            0 => literal(&base64ish(rng)),
            1 => literal(&jwtish(rng)),
            2 => literal(&json_text(rng, 4)),
            3 => literal(&rng.text(16)),
            4 => {
                use base64::Engine as _;
                let len = rng.range(0, 64);
                literal(&base64::engine::general_purpose::STANDARD.encode(rng.bytes(len)))
            }
            _ => atom(rng),
        };
        let name = *rng.pick(BUILTINS);
        let args: Vec<String> = (0..rng.range(0, 3)).map(|_| arg(rng)).collect();
        format!(
            "let r = {name}({})\nprint(r)\nset_env(\"r\", r)\nprint(json_stringify(r))\n",
            args.join(", ")
        )
    });
}

// ── Properties ───────────────────────────────────────────────────────────────

fn logs(source: &str, input: HostInput) -> Vec<String> {
    run(source, input)
        .unwrap_or_else(|e| panic!("{source}: {e}"))
        .effects
        .into_iter()
        .filter_map(|e| match e {
            Effect::Log(text) => Some(text),
            _ => None,
        })
        .collect()
}

fn passed(source: &str) -> bool {
    run(source, HostInput::default())
        .unwrap_or_else(|e| panic!("{source}: {e}"))
        .effects
        .iter()
        .all(|e| !matches!(e, Effect::Test { passed: false, .. }))
}

#[test]
fn encodings_round_trip() {
    let mut rng = Rng::new(0xE_0010);
    for _ in 0..cases(3000) {
        let plain = literal(&rng.text(40));
        let key = literal(&rng.text(10));
        let source = format!(
            "test(\"b64\", base64_decode(base64_encode({plain})) == {plain})\n\
             test(\"aes\", aes_decrypt(aes_encrypt({plain}, {key}), {key}) == {plain})\n\
             test(\"json\", json_parse(json_stringify({plain})) == {plain})\n"
        );
        assert!(passed(&source), "{source}");
    }
}

#[test]
fn literals_survive_the_lexer() {
    let mut rng = Rng::new(0xE_0011);
    for _ in 0..cases(3000) {
        let text = rng.text(40);
        let printed = logs(&format!("print({})", literal(&text)), HostInput::default());
        assert_eq!(printed, [text]);
    }
}

#[test]
fn numeric_edge_cases_print_without_panicking() {
    for source in [
        "print(1.)",
        "print(007)",
        "print(0.1 + 0.2)",
        "print(99999999999999999999999)",
        &format!("print({})", "9".repeat(400)),
        &format!("print({} - {})", "9".repeat(400), "9".repeat(400)),
        &format!("print({} + 1 == {})", "9".repeat(400), "9".repeat(400)),
        "print(1000000000000000)",
        "print(0 - 1000000000000000)",
        "print(json_parse(\"1e309\"))",
        "print(json_parse(\"18446744073709551616\"))",
        "print(json_stringify(json_parse(\"[1.5e300, -0.0, 9007199254740993]\")))",
        &format!("set_env(\"n\", {} - {})", "9".repeat(400), "9".repeat(400)),
        &format!(
            "print(json_stringify({} - {}))",
            "9".repeat(400),
            "9".repeat(400)
        ),
    ] {
        if let Some(message) = panic_message(|| run(source, HostInput::default())) {
            panic!("{source} panicked: {message}");
        }
    }
}

#[test]
fn huge_strings_are_handled_in_linear_time() {
    let mut timings = Vec::new();
    for len in [250_000, 1_000_000] {
        let source = format!(
            "let s = {}\nlet t = s + s\ntest(\"c\", contains(t, \"b\"))\nprint(base64_decode(base64_encode(s)) == s)\nprint(jwt_decode(s))\nprint(json_parse(s))",
            literal(&"a".repeat(len))
        );
        let start = Instant::now();
        run(&source, HostInput::default()).expect("runs");
        timings.push(start.elapsed());
    }
    eprintln!("huge strings: {timings:?}");
    let ratio = timings[1].as_secs_f64() / timings[0].as_secs_f64();
    assert!(ratio < 10.0, "4x the string took {ratio:.1}x as long");
}

// ── Deep nesting, in a child process ─────────────────────────────────────────
//
// A stack overflow aborts the whole process, so these run the script in a
// child copy of this test binary and look at how it exited.

const CHILD_CASE: &str = "RUSTMAN_ENGINE_FUZZ_CHILD";

/// A script `depth` levels deep in one construct.
fn deep_script(shape: &str, depth: usize) -> String {
    match shape {
        "parens" => format!("let x = {}1{}", "(".repeat(depth), ")".repeat(depth)),
        "not" => format!("let x = {}true", "!".repeat(depth)),
        "plus_chain" => format!("let x = 1{}", " + 1".repeat(depth)),
        "and_chain" => format!("let x = true{}", " && true".repeat(depth)),
        "field_chain" => format!("let x = response{}", ".a".repeat(depth)),
        "calls" => format!("let x = {}1{}", "print(".repeat(depth), ")".repeat(depth)),
        "ifs" => format!(
            "{}test(\"t\", true){}",
            "if true { ".repeat(depth),
            " }".repeat(depth)
        ),
        "unclosed_parens" => format!("let x = {}", "(".repeat(depth)),
        other => panic!("unknown shape {other}"),
    }
}

/// Runs in the child: parses `shape:depth:stack_kib` from the environment
/// and runs that script on a thread with that much stack.
#[test]
#[ignore = "child process of the deep-nesting tests"]
fn deep_nesting_child() {
    let Ok(case) = std::env::var(CHILD_CASE) else {
        return;
    };
    let mut parts = case.split(':');
    let shape = parts.next().expect("shape").to_owned();
    let depth: usize = parts.next().expect("depth").parse().expect("a depth");
    let stack_kib: usize = parts.next().expect("stack").parse().expect("a stack size");
    let script = deep_script(&shape, depth);
    let outcome = std::thread::Builder::new()
        .stack_size(stack_kib * 1024)
        .spawn(move || match run(&script, HostInput::default()) {
            Ok(_) => "Ok".to_owned(),
            Err(e) => format!("Err({})", e.message),
        })
        .expect("spawn")
        .join()
        .expect("no panic");
    println!("OUTCOME {outcome}");
}

/// This test binary, running only the ignored `test` in it. On Unix it goes
/// through `sh` to apply `limits` and to turn off core dumps, which a
/// crashing child would otherwise leave behind.
fn child_command(test: &str, limits: &str) -> Command {
    let exe = std::env::current_exe().expect("test binary");
    let args = [
        test,
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ];
    if cfg!(unix) {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(format!("ulimit -c 0 && {limits} exec \"$0\" \"$@\""))
            .arg(exe)
            .args(args);
        command
    } else {
        let mut command = Command::new(exe);
        command.args(args);
        command
    }
}

/// The child's outcome line, or `None` when it crashed.
fn run_child(case: &str) -> Option<String> {
    let output = child_command("deep_nesting_child", "")
        .env(CHILD_CASE, case)
        .output()
        .expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let outcome = stdout
        .lines()
        .find_map(|line| line.split_once("OUTCOME "))
        .map(|(_, outcome)| outcome.to_owned());
    if output.status.success() {
        outcome
    } else {
        None
    }
}

const SHAPES: &[&str] = &[
    "parens",
    "not",
    "plus_chain",
    "and_chain",
    "field_chain",
    "calls",
    "ifs",
    "unclosed_parens",
];

/// The shallowest depth, of a doubling ladder, that crashes `shape` with
/// `stack_kib` of stack.
fn crash_depth(shape: &str, stack_kib: usize) -> Option<usize> {
    let mut depth = 1_000;
    while depth <= 256_000 {
        if run_child(&format!("{shape}:{depth}:{stack_kib}")).is_none() {
            return Some(depth);
        }
        depth *= 2;
    }
    None
}

/// Shallow nesting, as real scripts have, always works.
#[test]
fn moderate_nesting_runs() {
    for shape in SHAPES {
        let outcome = run_child(&format!("{shape}:200:8192"));
        assert!(outcome.is_some(), "{shape} at depth 200 crashed");
    }
}

/// Any depth must end in `Ok` or `Err`. 8 MiB is the main-thread stack on
/// Linux and macOS, where the app runs scripts; Windows gives it 1 MiB.
#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    let mut crashes = Vec::new();
    for shape in SHAPES {
        if let Some(depth) = crash_depth(shape, 8 * 1024) {
            crashes.push(format!("{shape} crashes at depth {depth}"));
        }
    }
    assert!(
        crashes.is_empty(),
        "stack overflows with 8 MiB:\n{}",
        crashes.join("\n")
    );
}

// ── Memory ───────────────────────────────────────────────────────────────────

/// Each `let s = s + s` doubles the string. Without loops the language can
/// still grow memory exponentially in the length of the script.
fn doubling_script(doublings: usize) -> String {
    format!(
        "let s = \"0123456789abcdef\"\n{}set_env(\"s\", s)\n",
        "let s = s + s\n".repeat(doublings)
    )
}

#[test]
fn string_growth_by_doubling_is_exponential() {
    for doublings in [10, 16, 20] {
        let source = doubling_script(doublings);
        let start = Instant::now();
        let outcome = run(&source, HostInput::default()).expect("runs");
        let Some(Effect::SetEnv(_, s)) = outcome.effects.first() else {
            panic!("set_env ran");
        };
        eprintln!(
            "{} bytes of script -> {} byte string in {:?}",
            source.len(),
            s.len(),
            start.elapsed()
        );
        assert_eq!(s.len(), 16 << doublings);
    }
}

/// 40 doublings ask for 16 TiB. Run in a child capped at 1 GiB of address
/// space, so the machine is safe either way: the run must return an error
/// instead of aborting on a failed allocation.
#[test]
#[cfg(target_os = "linux")]
fn runaway_string_growth_is_an_error_not_an_abort() {
    let output = child_command("string_growth_child", "ulimit -v 1048576 &&")
        .env(CHILD_CASE, "40")
        .output()
        .expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("OUTCOME Err"),
        "status {:?}\n{stdout}\n{stderr}",
        output.status
    );
}

#[test]
#[ignore = "child process of runaway_string_growth_is_an_error_not_an_abort"]
fn string_growth_child() {
    let Ok(doublings) = std::env::var(CHILD_CASE) else {
        return;
    };
    let source = doubling_script(doublings.parse().expect("a count"));
    match run(&source, HostInput::default()) {
        Ok(_) => println!("OUTCOME Ok"),
        Err(e) => println!("OUTCOME Err({})", e.message),
    }
}
