use std::path::PathBuf;

use rustman_core::batch::BaselineMode;
use rustman_core::load::{Profile, Stage, parse_duration, parse_stages};
use rustman_core::mock::Latency;
use std::time::Duration;

pub(crate) const USAGE: &str = "\
Usage: rustman-cli run <SOURCE> [OPTIONS]

Sends every request in a collection, in the order the app lists them, and
prints one line per request.

SOURCE is a collection file (Rustman or Postman), or the name or id of a
collection saved in the app.

Options:
  --request <NAME>   Send only the requests with this name or id
  --env <NAME>       Expand {{variables}} from this saved environment (name or id)
  --allow-protected  Run against --env even if it is marked protected in the app
  --var <KEY=VALUE>  Set a variable, over --env; repeatable
  --timeout <MS>     Timeout per request, in milliseconds [default: 30000]
  --insecure         Accept invalid TLS certificates
  --cacert <FILE>    Also trust the certificate authorities in this PEM file
  --cert <FILE>      Send this PEM client certificate (needs --key)
  --key <FILE>       The client certificate's PEM private key
  --proxy <URL>      Send every request through this proxy
  --no-proxy <HOSTS> Comma-separated hosts that skip --proxy
  --no-scripts       Don't run pre-request and test scripts
  --data <FILE>      Run once per row of this CSV or JSON file; columns become variables
  -n <COUNT>         Passes to run: the first COUNT rows of --data, else COUNT repeats
  --strict           Fail a request that sends a {{variable}} nothing defines
  --spec <FILE>      Check every response against this OpenAPI or Swagger file
  --no-contract      Don't check responses against the collection's saved API spec
  --baseline <MODE>  record: save each response as its baseline; check: fail a request
                     whose response differs from its baseline (saved collections only)
  --baseline-env     Keep one baseline per --env environment instead of one for all
  --reporter <KIND>  table (default, stdout), json, junit or html; repeatable. junit and
                     html need --out; json without --out prints to stdout like --json
  --out <FILE>       Write the reporter named just before it to this file
  --json             Print the results as JSON
  --data-dir <DIR>   Where the app keeps its data [default: the app's]
  --no-vault         Don't read the vault key from the OS keyring; fails if the
                     saved data is encrypted
  -h, --help         Print this help
  -V, --version      Print the version

       rustman-cli load <SOURCE> [OPTIONS]

Runs a load test against the requests of a collection. Takes the options
above that pick requests, an environment, TLS and a proxy, plus:
  --vus <N>          Hold N virtual users
  --duration <TIME>  How long to hold --vus or --rps, like 30s, 2m or 1h [default: 30s]
  --stages <LIST>    Ramp users through stages, like 10:30s,50:1m,0:30s
  --rps <N>          Start N iterations a second instead of holding users
  --max-vus <N>      Most users --rps may use [default: 100]
  --think <TIME>     Wait this long between a user's iterations, like 200ms
  --threshold <EXPR> Fail the run when false, like p95<500ms or error_rate<1%; repeatable
  --reporter <KIND>  json, junit or html with --out FILE; a table is always printed
Load exit status: 0 when every threshold passed, 1 when one failed, 2 when
nothing could be run. Ctrl-C stops early and still reports.

       rustman-cli flow <SOURCE> --flow <NAME> [OPTIONS]

Runs a flow (name or id) of a collection and prints one line per step. Takes
the options of run except --request, --data, -n and --baseline. A failed
request whose fail port leads on does not fail the flow. Flow exit status: 0
when the flow went through, 1 when a request failed with nothing on its fail
port or a step went wrong, 2 when nothing could be run.

       rustman-cli mock <SOURCE> [OPTIONS]

Answers calls on 127.0.0.1 with the examples saved in a collection, and
prints one line per call until Ctrl-C. A collection saved in the app starts
with the settings of its mock there. Options:
  --port <N>         Listen on this port [default: the saved one, else any free one]
  --base-path <PATH> Put this before every request's path, like /v1
  --latency <MS>     Wait this long before each answer, or a range like 50-200
  --no-cors          Don't let web pages of other origins read the answers
  --spec <FILE>      Answer calls no example is for from this OpenAPI or Swagger file
  --no-contract      Don't answer from the collection's saved API spec
  --validate         Refuse calls the API spec does not allow, with status 400
  --data-dir <DIR>   As above
  --no-vault         As above

Variables that scripts set carry over to the requests after them. A
{{variable}} nothing defines is sent as written and reported. A request
fails when no response came back, its status is 400 or more, or a test
failed. Exit status: 0 when no request failed, 1 when one did, 2 when
nothing could be run.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Run(Box<RunOptions>),
    Load(Box<LoadOptions>),
    Flow(Box<FlowArgs>),
    Mock(Box<MockArgs>),
    Help,
    Version,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RunOptions {
    pub(crate) source: String,
    pub(crate) request: Option<String>,
    pub(crate) env: Option<String>,
    pub(crate) vars: Vec<(String, String)>,
    pub(crate) timeout: Duration,
    pub(crate) insecure: bool,
    pub(crate) cacert: Option<PathBuf>,
    pub(crate) cert: Option<PathBuf>,
    pub(crate) key: Option<PathBuf>,
    pub(crate) proxy: Option<String>,
    pub(crate) no_proxy: String,
    pub(crate) scripts: bool,
    pub(crate) strict: bool,
    pub(crate) json: bool,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) vault: bool,
    pub(crate) allow_protected: bool,
    pub(crate) data: Option<PathBuf>,
    pub(crate) iterations: Option<usize>,
    pub(crate) spec: Option<PathBuf>,
    pub(crate) contract: bool,
    pub(crate) baseline: BaselineMode,
    pub(crate) baseline_env: bool,
    pub(crate) reporters: Vec<(Reporter, PathBuf)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LoadOptions {
    pub(crate) run: RunOptions,
    pub(crate) profile: Profile,
    pub(crate) think: Duration,
    pub(crate) thresholds: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FlowArgs {
    pub(crate) run: RunOptions,
    pub(crate) flow: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MockArgs {
    pub(crate) run: RunOptions,
    pub(crate) port: Option<u16>,
    pub(crate) base_path: Option<String>,
    pub(crate) latency: Option<Latency>,
    pub(crate) cors: bool,
    pub(crate) validate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reporter {
    Table,
    Json,
    Junit,
    Html,
}

impl Reporter {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "table" => Ok(Self::Table),
            "json" => Ok(Self::Json),
            "junit" => Ok(Self::Junit),
            "html" => Ok(Self::Html),
            other => Err(format!(
                "--reporter takes table, json, junit or html, not '{other}'"
            )),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Json => "json",
            Self::Junit => "junit",
            Self::Html => "html",
        }
    }
}

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("run") => parse_run(args).map(|options| Command::Run(Box::new(options))),
        Some("load") => parse_load(args).map(|options| Command::Load(Box::new(options))),
        Some("flow") => parse_flow(args).map(|args| Command::Flow(Box::new(args))),
        Some("mock") => parse_mock(args).map(|args| Command::Mock(Box::new(args))),
        Some("-h" | "--help" | "help") => Ok(Command::Help),
        Some("-V" | "--version") => Ok(Command::Version),
        Some(other) => Err(format!("unknown command '{other}'")),
        None => Err("missing command".to_owned()),
    }
}

fn parse_baseline(mode: &str) -> Result<BaselineMode, String> {
    match mode {
        "record" => Ok(BaselineMode::Record),
        "check" => Ok(BaselineMode::Check),
        other => Err(format!("--baseline takes record or check, not '{other}'")),
    }
}

fn settle_reporters(
    options: &mut RunOptions,
    chosen: Vec<(Reporter, Option<PathBuf>)>,
) -> Result<(), String> {
    for (reporter, out) in chosen {
        match (reporter, out) {
            (_, Some(path)) => options.reporters.push((reporter, path)),
            (Reporter::Json, None) => options.json = true,
            (Reporter::Table, None) => {}
            (other, None) => return Err(format!("--reporter {} needs --out FILE", other.name())),
        }
    }
    Ok(())
}

fn parse_timeout(text: &str) -> Result<Duration, String> {
    text.parse()
        .map(Duration::from_millis)
        .map_err(|_| format!("--timeout takes milliseconds, not '{text}'"))
}

fn parse_run(mut args: impl Iterator<Item = String>) -> Result<RunOptions, String> {
    let mut source = None;
    let mut options = RunOptions {
        source: String::new(),
        request: None,
        env: None,
        vars: Vec::new(),
        timeout: Duration::from_secs(30),
        insecure: false,
        cacert: None,
        cert: None,
        key: None,
        proxy: None,
        no_proxy: String::new(),
        scripts: true,
        strict: false,
        json: false,
        data_dir: None,
        vault: true,
        allow_protected: false,
        data: None,
        iterations: None,
        spec: None,
        contract: true,
        baseline: BaselineMode::Off,
        baseline_env: false,
        reporters: Vec::new(),
    };
    let mut chosen: Vec<(Reporter, Option<PathBuf>)> = Vec::new();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (arg, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--request" => options.request = Some(value()?),
            "--env" => options.env = Some(value()?),
            "--var" => {
                let var = value()?;
                let (key, value) = var
                    .split_once('=')
                    .ok_or_else(|| format!("--var takes KEY=VALUE, not '{var}'"))?;
                options.vars.push((key.to_owned(), value.to_owned()));
            }
            "--timeout" => options.timeout = parse_timeout(&value()?)?,
            "--data" => options.data = Some(PathBuf::from(value()?)),
            "-n" | "--iterations" => {
                let count = value()?;
                options.iterations = Some(
                    count
                        .parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("{flag} takes a number above 0, not '{count}'"))?,
                );
            }
            "--data-dir" => options.data_dir = Some(PathBuf::from(value()?)),
            "--insecure" => options.insecure = true,
            "--cacert" => options.cacert = Some(PathBuf::from(value()?)),
            "--cert" => options.cert = Some(PathBuf::from(value()?)),
            "--key" => options.key = Some(PathBuf::from(value()?)),
            "--proxy" => options.proxy = Some(value()?),
            "--no-proxy" => options.no_proxy = value()?,
            "--no-scripts" => options.scripts = false,
            "--no-vault" => options.vault = false,
            "--allow-protected" => options.allow_protected = true,
            "--strict" => options.strict = true,
            "--spec" => options.spec = Some(PathBuf::from(value()?)),
            "--no-contract" => options.contract = false,
            "--baseline" => options.baseline = parse_baseline(&value()?)?,
            "--baseline-env" => options.baseline_env = true,
            "--reporter" => chosen.push((Reporter::parse(&value()?)?, None)),
            "--out" => {
                let path = PathBuf::from(value()?);
                match chosen.last_mut() {
                    Some((_, out @ None)) => *out = Some(path),
                    Some(_) => return Err("each --reporter takes one --out".to_owned()),
                    None => return Err("--out comes after the --reporter it is for".to_owned()),
                }
            }
            "--json" => options.json = true,
            flag if flag.starts_with('-') => return Err(format!("unknown option '{flag}'")),
            _ if source.is_none() => source = Some(flag),
            extra => return Err(format!("unexpected argument '{extra}'")),
        }
    }
    options.source = source.ok_or("missing SOURCE")?;
    settle_reporters(&mut options, chosen)?;
    Ok(options)
}

fn parse_flow(mut args: impl Iterator<Item = String>) -> Result<FlowArgs, String> {
    let mut rest = Vec::new();
    let mut flow = None;
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        match flag {
            "--flow" => {
                flow = Some(
                    inline
                        .or_else(|| args.next())
                        .ok_or("--flow needs a value")?,
                );
            }
            "--request" | "--data" | "-n" | "--iterations" | "--baseline" | "--baseline-env" => {
                return Err(format!("flow doesn't take the option '{flag}'"));
            }
            _ => rest.push(arg),
        }
    }
    let run = parse_run(rest.into_iter())?;
    let flow = flow.ok_or("flow needs --flow <NAME>")?;
    Ok(FlowArgs { run, flow })
}

fn parse_mock(mut args: impl Iterator<Item = String>) -> Result<MockArgs, String> {
    let mut rest = Vec::new();
    let (mut port, mut base_path, mut latency) = (None, None, None);
    let (mut cors, mut validate) = (true, false);
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (arg.clone(), None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--port" => {
                let text = value()?;
                port = Some(
                    text.parse::<u16>()
                        .map_err(|_| format!("--port takes a number up to 65535, not '{text}'"))?,
                );
            }
            "--base-path" => base_path = Some(value()?),
            "--latency" => latency = Some(parse_latency(&value()?)?),
            "--no-cors" => cors = false,
            "--validate" => validate = true,
            "--data-dir" | "--spec" => rest.extend([flag.clone(), value()?]),
            "--no-vault" | "--no-contract" => rest.push(arg),
            flag if flag.starts_with('-') => {
                return Err(format!("mock doesn't take the option '{flag}'"));
            }
            _ => rest.push(arg),
        }
    }
    Ok(MockArgs {
        run: parse_run(rest.into_iter())?,
        port,
        base_path,
        latency,
        cors,
        validate,
    })
}

fn parse_latency(text: &str) -> Result<Latency, String> {
    let (min, max) = text.split_once('-').unwrap_or((text, text));
    match (min.trim().parse(), max.trim().parse()) {
        (Ok(min_ms), Ok(max_ms)) => Ok(Latency { min_ms, max_ms }),
        _ => Err(format!(
            "--latency takes milliseconds or a range like 50-200, not '{text}'"
        )),
    }
}

const DEFAULT_LOAD_DURATION: Duration = Duration::from_secs(30);
const DEFAULT_MAX_VUS: u32 = 100;

fn number(flag: &str, text: &str) -> Result<u32, String> {
    text.parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{flag} takes a number above 0, not '{text}'"))
}

fn parse_load(args: impl Iterator<Item = String>) -> Result<LoadOptions, String> {
    let mut args = args;
    let mut rest = Vec::new();
    let (mut vus, mut stages, mut rps) = (None, None, None);
    let (mut duration, mut max_vus, mut think) = (None, None, Duration::ZERO);
    let mut thresholds = Vec::new();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_owned(), Some(value.to_owned()))
            }
            _ => (arg.clone(), None),
        };
        if !matches!(
            flag.as_str(),
            "--vus" | "--duration" | "--stages" | "--rps" | "--max-vus" | "--think" | "--threshold"
        ) {
            rest.push(arg);
            continue;
        }
        let text = inline
            .or_else(|| args.next())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--vus" => vus = Some(number(&flag, &text)?),
            "--duration" => {
                duration = Some(parse_duration(&text).map_err(|e| format!("--duration: {e}"))?);
            }
            "--stages" => stages = Some(parse_stages(&text).map_err(|e| format!("--stages: {e}"))?),
            "--rps" => rps = Some(number(&flag, &text)?),
            "--max-vus" => max_vus = Some(number(&flag, &text)?),
            "--think" => think = parse_duration_ms(&text).map_err(|e| format!("--think: {e}"))?,
            _ => thresholds.push(text),
        }
    }
    let run = parse_run(rest.into_iter())?;
    let profile = pick_profile(vus, stages, rps, duration, max_vus)?;
    profile.validate()?;
    for text in &thresholds {
        rustman_core::load::Threshold::parse(text).map_err(|e| format!("--threshold: {e}"))?;
    }
    Ok(LoadOptions {
        run,
        profile,
        think,
        thresholds,
    })
}

fn parse_duration_ms(text: &str) -> Result<Duration, String> {
    match text.parse::<u64>() {
        Ok(ms) => Ok(Duration::from_millis(ms)),
        Err(_) => parse_duration(text),
    }
}

fn pick_profile(
    vus: Option<u32>,
    stages: Option<Vec<Stage>>,
    rps: Option<u32>,
    duration: Option<Duration>,
    max_vus: Option<u32>,
) -> Result<Profile, String> {
    let chosen =
        usize::from(vus.is_some()) + usize::from(stages.is_some()) + usize::from(rps.is_some());
    if chosen != 1 {
        return Err("load takes exactly one of --vus, --stages or --rps".to_owned());
    }
    let duration_ms = |d: Option<Duration>| {
        u64::try_from(d.unwrap_or(DEFAULT_LOAD_DURATION).as_millis()).unwrap_or(u64::MAX)
    };
    match (vus, stages, rps) {
        (Some(vus), ..) if max_vus.is_none() => Ok(Profile::Constant {
            vus,
            duration_ms: duration_ms(duration),
        }),
        (_, Some(stages), _) if duration.is_none() && max_vus.is_none() => {
            Ok(Profile::Ramp { stages })
        }
        (_, _, Some(rps)) => Ok(Profile::Rate {
            rps,
            duration_ms: duration_ms(duration),
            max_vus: max_vus.unwrap_or(DEFAULT_MAX_VUS),
        }),
        _ => Err(
            "--duration goes with --vus or --rps, --max-vus with --rps, and --stages with neither"
                .to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<RunOptions, String> {
        let args = std::iter::once("run")
            .chain(args.iter().copied())
            .map(str::to_owned);
        match parse(args)? {
            Command::Run(options) => Ok(*options),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_option_is_read_in_either_spelling() {
        let options = run(&[
            "api.json",
            "--env",
            "Staging",
            "--var=host=x.io",
            "--var",
            "token=a=b",
            "--timeout=1500",
            "--request",
            "List",
            "--insecure",
            "--no-scripts",
            "--json",
            "--data-dir",
            "/tmp/rm",
        ])
        .unwrap();
        assert_eq!(options.source, "api.json");
        assert_eq!(options.env.as_deref(), Some("Staging"));
        assert_eq!(
            options.vars,
            [
                ("host".into(), "x.io".into()),
                ("token".into(), "a=b".into())
            ]
        );
        assert_eq!(options.timeout, Duration::from_millis(1500));
        assert_eq!(options.request.as_deref(), Some("List"));
        assert!(options.insecure && options.json && !options.scripts);
        assert_eq!(options.data_dir, Some(PathBuf::from("/tmp/rm")));
    }

    #[test]
    fn data_and_iterations_are_read() {
        let options = run(&["a", "--data", "rows.csv", "-n", "3"]).unwrap();
        assert_eq!(options.data, Some(PathBuf::from("rows.csv")));
        assert_eq!(options.iterations, Some(3));
        let options = run(&["a", "--iterations=2"]).unwrap();
        assert_eq!((options.data, options.iterations), (None, Some(2)));
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(run(&[]).unwrap_err(), "missing SOURCE");
        assert_eq!(run(&["a", "b"]).unwrap_err(), "unexpected argument 'b'");
        assert_eq!(
            run(&["a", "--nope"]).unwrap_err(),
            "unknown option '--nope'"
        );
        assert_eq!(run(&["a", "--env"]).unwrap_err(), "--env needs a value");
        assert_eq!(
            run(&["a", "--var", "x"]).unwrap_err(),
            "--var takes KEY=VALUE, not 'x'"
        );
        assert_eq!(
            run(&["a", "--timeout", "soon"]).unwrap_err(),
            "--timeout takes milliseconds, not 'soon'"
        );
        assert_eq!(
            run(&["a", "-n", "0"]).unwrap_err(),
            "-n takes a number above 0, not '0'"
        );
        assert_eq!(run(&["a", "--data"]).unwrap_err(), "--data needs a value");
        assert_eq!(parse(Vec::new()).unwrap_err(), "missing command");
        assert_eq!(parse(["--help".to_owned()]).unwrap(), Command::Help);
    }

    #[test]
    fn mock_options_and_their_mistakes_are_read() {
        let mock = |args: &[&str]| -> Result<MockArgs, String> {
            let args = std::iter::once("mock").chain(args.iter().copied());
            match parse(args.map(str::to_owned))? {
                Command::Mock(args) => Ok(*args),
                other => panic!("{other:?}"),
            }
        };
        let args = mock(&[
            "Shop",
            "--port=4010",
            "--latency",
            "50-200",
            "--no-cors",
            "--data-dir",
            "/tmp/rm",
        ])
        .unwrap();
        assert_eq!((args.run.source.as_str(), args.port), ("Shop", Some(4010)));
        assert_eq!(
            args.latency,
            Some(Latency {
                min_ms: 50,
                max_ms: 200
            })
        );
        assert!(!args.cors);
        assert_eq!(args.run.data_dir, Some(PathBuf::from("/tmp/rm")));
        for (args, problem) in [
            (&["a", "--port", "70000"][..], "--port takes"),
            (&["a", "--latency", "slow"], "--latency takes"),
            (&["a", "--env", "x"], "'--env'"),
            (&["--port", "1"], "missing SOURCE"),
        ] {
            let error = mock(args).unwrap_err();
            assert!(error.contains(problem), "{error}");
        }
    }

    #[test]
    fn a_flow_is_named_and_takes_no_options_that_pick_requests() {
        let flow = |args: &[&str]| -> Result<FlowArgs, String> {
            let args = std::iter::once("flow").chain(args.iter().copied());
            match parse(args.map(str::to_owned))? {
                Command::Flow(args) => Ok(*args),
                other => panic!("{other:?}"),
            }
        };
        for args in [
            &["Shop", "--flow", "Checkout", "--env=Local"][..],
            &["--flow=Checkout", "--env", "Local", "Shop"],
        ] {
            let args = flow(args).unwrap();
            assert_eq!(
                (args.run.source.as_str(), args.flow.as_str()),
                ("Shop", "Checkout")
            );
            assert_eq!(args.run.env.as_deref(), Some("Local"));
        }
        assert_eq!(flow(&["Shop"]).unwrap_err(), "flow needs --flow <NAME>");
        assert_eq!(
            flow(&["Shop", "--flow"]).unwrap_err(),
            "--flow needs a value"
        );
        assert_eq!(
            flow(&["Shop", "--flow", "a", "--data=x.csv"]).unwrap_err(),
            "flow doesn't take the option '--data'"
        );
    }

    fn load(args: &[&str]) -> Result<LoadOptions, String> {
        let args = std::iter::once("load")
            .chain(args.iter().copied())
            .map(str::to_owned);
        match parse(args)? {
            Command::Load(options) => Ok(*options),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_load_profile_comes_from_exactly_one_of_vus_stages_or_rps() {
        let options = load(&[
            "a",
            "--vus",
            "20",
            "--duration=2m",
            "--think",
            "250",
            "--threshold",
            "p95<500ms",
        ])
        .unwrap();
        assert_eq!(
            options.profile,
            Profile::Constant {
                vus: 20,
                duration_ms: 120_000
            }
        );
        assert_eq!(options.think, Duration::from_millis(250));
        assert_eq!(options.thresholds, ["p95<500ms"]);

        let options = load(&["a", "--stages", "10:30s,50:1m", "--env", "Staging"]).unwrap();
        assert!(matches!(options.profile, Profile::Ramp { ref stages } if stages.len() == 2));
        assert_eq!(options.run.env.as_deref(), Some("Staging"));

        let options = load(&["a", "--rps", "40", "--max-vus", "8"]).unwrap();
        assert_eq!(
            options.profile,
            Profile::Rate {
                rps: 40,
                duration_ms: 30_000,
                max_vus: 8
            }
        );
    }

    #[test]
    fn load_mistakes_are_named() {
        let both = "load takes exactly one of --vus, --stages or --rps";
        assert_eq!(load(&["a"]).unwrap_err(), both);
        assert_eq!(load(&["a", "--vus", "1", "--rps", "2"]).unwrap_err(), both);
        assert_eq!(
            load(&["a", "--vus", "0"]).unwrap_err(),
            "--vus takes a number above 0, not '0'"
        );
        assert!(
            load(&["a", "--vus", "1", "--max-vus", "3"])
                .unwrap_err()
                .contains("--max-vus")
        );
        assert!(
            load(&["a", "--stages", "10:30s", "--duration", "5s"])
                .unwrap_err()
                .contains("--duration")
        );
        assert!(
            load(&["a", "--vus", "1", "--threshold", "fast"])
                .unwrap_err()
                .starts_with("--threshold")
        );
        assert!(load(&["a", "--vus", "99999"]).is_err());
        assert_eq!(load(&["--vus", "1"]).unwrap_err(), "missing SOURCE");
    }
}
