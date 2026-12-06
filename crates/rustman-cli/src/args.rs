use std::path::PathBuf;

use rustman_core::batch::BaselineMode;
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
  -h, --help         Print this help
  -V, --version      Print the version

Variables that scripts set carry over to the requests after them. A
{{variable}} nothing defines is sent as written and reported. A request
fails when no response came back, its status is 400 or more, or a test
failed. Exit status: 0 when no request failed, 1 when one did, 2 when
nothing could be run.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Run(Box<RunOptions>),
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
    pub(crate) data: Option<PathBuf>,
    pub(crate) iterations: Option<usize>,
    pub(crate) spec: Option<PathBuf>,
    pub(crate) contract: bool,
    pub(crate) baseline: BaselineMode,
    pub(crate) baseline_env: bool,
    pub(crate) reporters: Vec<(Reporter, PathBuf)>,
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
            "--timeout" => {
                let ms = value()?;
                let ms: u64 = ms
                    .parse()
                    .map_err(|_| format!("--timeout takes milliseconds, not '{ms}'"))?;
                options.timeout = Duration::from_millis(ms);
            }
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
}
