//! `rustman-cli` end to end: the built binary against a local server.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::group::ImportedCollection;
use rustman_core::domain::request::{HttpMethod, KeyValue};
use rustman_core::domain::variable::Variable;
#[cfg(feature = "js-scripts")]
use rustman_core::store::SessionStore;
use rustman_core::store::{Change, WorkspaceStore};
use rustman_formats::import::{ExportOptions, native_export};
use rustman_store::SqliteStore;
use rustman_testkit::TempDir;

/// A local server: `/fail` answers 500 and anything else 200. Each request
/// head is passed on before the reply goes out, so once the CLI has exited,
/// [`heads`] holds everything it sent.
fn serve() -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (sent, heads) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            answer(stream.unwrap(), &sent);
        }
    });
    (base, heads)
}

fn heads(heads: &Receiver<String>) -> Vec<String> {
    heads.try_iter().collect()
}

fn answer(mut stream: TcpStream, heads: &Sender<String>) {
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut raw = Vec::new();
    let mut buf = [0; 4096];
    let head = loop {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0, "the client closed before sending a request head");
        raw.extend_from_slice(&buf[..n]);
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break String::from_utf8_lossy(&raw[..end]).into_owned();
        }
    };
    let status = if head.starts_with("GET /fail ") {
        "500 Internal Server Error"
    } else {
        "200 OK"
    };
    let body = if head.starts_with("GET /token ") {
        r#"{"token":"fetched-1"}"#
    } else {
        "ok"
    };
    heads.send(head).unwrap();
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).unwrap();
}

fn request(collection: &Collection, name: &str, path: &str, order: i64) -> SavedRequest {
    let mut request = SavedRequest::new_in(collection.id.clone(), name.into());
    request.method = HttpMethod::Get;
    request.url = format!("{{{{base}}}}{path}");
    request.sort_order = order;
    request.headers = vec![KeyValue {
        id: "h".into(),
        key: "X-Token".into(),
        value: "{{token}}".into(),
        enabled: true,
        description: String::new(),
    }];
    request
}

fn collection() -> (Collection, Vec<SavedRequest>) {
    let collection = Collection {
        baseline_rules: Default::default(),
        id: "col-cli".into(),
        name: "Shop".into(),
        created_at: 0,
        variables: Vec::new(),
        auth: Default::default(),
        passthrough: Default::default(),
    };
    let requests = vec![
        request(&collection, "Healthy", "/ok", 0),
        request(&collection, "Broken", "/fail", 1),
    ];
    (collection, requests)
}

fn collection_file(dir: &TempDir) -> String {
    let (collection, requests) = collection();
    let path = dir.path().join("shop.json");
    let file = ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rustman-cli"))
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn collection_file_with_variables(dir: &TempDir, base: &str) -> String {
    let (mut collection, requests) = collection();
    collection.variables = [("base", base), ("token", "from-collection")]
        .map(|(key, value)| Variable {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            ..Variable::new_empty()
        })
        .to_vec();
    let path = dir.path().join("shop-with-variables.json");
    let file = ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn collection_variables_fill_in_and_a_var_flag_overrides_them() {
    let dir = TempDir::new("cli-collection-variables");
    let (base, server) = serve();
    let file = collection_file_with_variables(&dir, &base);

    let output = cli(&["run", &file, "--request", "Healthy"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let sent = heads(&server);
    assert!(
        sent[0]
            .to_ascii_lowercase()
            .contains("x-token: from-collection"),
        "{}",
        sent[0]
    );

    let output = cli(&["run", &file, "--request", "Healthy", "--var", "token=cli"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let sent = heads(&server);
    assert!(
        sent[0].to_ascii_lowercase().contains("x-token: cli"),
        "{}",
        sent[0]
    );
}

#[test]
fn a_request_that_inherits_sends_its_folders_auth_and_a_collection_auth_above_it() {
    use rustman_core::domain::group::ImportedGroup;
    use rustman_core::domain::model::{AuthKind, AuthSettings};
    use rustman_core::domain::request::AuthType;

    let dir = TempDir::new("cli-inherit");
    let (base, server) = serve();
    let (mut collection, _) = collection();
    collection.variables = vec![Variable {
        id: "b".into(),
        key: "base".into(),
        value: base,
        ..Variable::new_empty()
    }];
    collection.auth = AuthSettings {
        active: AuthKind::Bearer,
        ..AuthSettings::default()
    };
    collection.auth.bearer.token = "from-collection".into();
    let mut folder_auth = AuthSettings {
        active: AuthKind::Bearer,
        ..AuthSettings::default()
    };
    folder_auth.bearer.token = "from-folder".into();

    let mut at_root = request(&collection, "Root", "/root", 0);
    at_root.auth_type = AuthType::Inherit;
    let mut in_folder = request(&collection, "Folder", "/folder", 0);
    in_folder.auth_type = AuthType::Inherit;
    in_folder.group_id = Some("g".into());
    let mut in_open_folder = request(&collection, "Open", "/open", 0);
    in_open_folder.auth_type = AuthType::Inherit;
    in_open_folder.group_id = Some("open".into());

    let group = |id: &str, auth, requests| ImportedGroup {
        id: id.into(),
        parent_id: collection.id.clone(),
        parent_is_collection: true,
        name: id.into(),
        sort_order: 0,
        auth,
        requests,
        groups: Vec::new(),
    };
    let file = ImportedCollection {
        requests: vec![at_root],
        groups: vec![
            group("g", folder_auth, vec![in_folder]),
            group("open", AuthSettings::inheriting(), vec![in_open_folder]),
        ],
        collection,
        flows: Vec::new(),
    };
    let path = dir.path().join("inherit.json");
    std::fs::write(
        &path,
        native_export(
            &file,
            ExportOptions {
                include_secrets: true,
            },
        ),
    )
    .unwrap();

    let output = cli(&["run", path.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let sent: Vec<String> = heads(&server)
        .iter()
        .map(|h| h.to_ascii_lowercase())
        .collect();
    let auth_of = |path: &str| {
        sent.iter()
            .find(|h| h.starts_with(&format!("get {path} ")))
            .and_then(|h| h.lines().find(|l| l.starts_with("authorization:")))
            .map(str::to_owned)
    };
    assert_eq!(
        auth_of("/root").as_deref(),
        Some("authorization: bearer from-collection")
    );
    assert_eq!(
        auth_of("/folder").as_deref(),
        Some("authorization: bearer from-folder")
    );
    assert_eq!(
        auth_of("/open").as_deref(),
        Some("authorization: bearer from-collection")
    );
}

#[test]
fn a_collection_file_runs_in_order_and_a_failure_sets_the_exit_status() {
    let dir = TempDir::new("cli-file");
    let file = collection_file(&dir);
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &file,
        "--var",
        &format!("base={base}"),
        "--var",
        "token=t1",
    ]);

    let heads = heads(&server);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let printed = stdout(&output);
    let lines: Vec<&str> = printed.lines().collect();
    assert!(
        lines[0].starts_with("200 ") && lines[0].ends_with("GET Healthy"),
        "{printed}"
    );
    assert!(
        lines[1].starts_with("500 ") && lines[1].ends_with("GET Broken"),
        "{printed}"
    );
    assert!(printed.ends_with("2 requests, 1 failed\n"), "{printed}");
    assert!(heads[0].starts_with("GET /ok ") && heads[1].starts_with("GET /fail "));
    assert!(
        heads
            .iter()
            .all(|h| h.to_ascii_lowercase().contains("x-token: t1"))
    );
}

#[test]
fn json_output_reports_every_request() {
    let dir = TempDir::new("cli-json");
    let file = collection_file(&dir);
    let (base, server) = serve();

    let output = cli(&["run", &file, "--json", "--var", &format!("base={base}")]);

    heads(&server);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (report["total"].as_u64(), report["failed"].as_u64()),
        (Some(2), Some(1))
    );
    let requests = report["requests"].as_array().unwrap();
    assert_eq!(requests[0]["status"], 200);
    assert_eq!(requests[0]["url"], format!("{base}/ok"));
    assert_eq!(requests[0]["size"], 2);
    assert_eq!(requests[1]["passed"], false);
}

#[test]
fn one_request_can_be_picked_by_name() {
    let dir = TempDir::new("cli-pick");
    let file = collection_file(&dir);
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &file,
        "--request",
        "Healthy",
        "--var",
        &format!("base={base}"),
    ]);

    assert_eq!(heads(&server).len(), 1);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).ends_with("1 request, 0 failed\n"));
}

fn saved_workspace(data_dir: &Path, base: &str) {
    let (collection, requests) = collection();
    let env = AppEnvironment {
        id: "env-staging".into(),
        name: "Staging".into(),
        variables: [
            ("base".to_owned(), base.to_owned()),
            ("token".to_owned(), "from-env".to_owned()),
        ]
        .into(),
        is_active: false,
        ..Default::default()
    };
    let mut changes = vec![
        Change::PutCollection(collection),
        Change::PutEnvironment(env),
    ];
    changes.extend(
        requests
            .into_iter()
            .map(|r| Change::PutRequest(Box::new(r))),
    );
    SqliteStore::open(data_dir)
        .unwrap()
        .apply(&changes)
        .unwrap();
}

#[test]
fn a_saved_collection_runs_with_a_saved_environment() {
    let dir = TempDir::new("cli-store");
    let (base, server) = serve();
    saved_workspace(dir.path(), &base);
    let data_dir = dir.path().to_string_lossy().into_owned();

    let output = cli(&[
        "run",
        "Shop",
        "--data-dir",
        &data_dir,
        "--env",
        "Staging",
        "--request",
        "Healthy",
    ]);

    let heads = heads(&server);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        heads[0].to_ascii_lowercase().contains("x-token: from-env"),
        "{heads:?}"
    );
}

#[test]
fn a_protected_environment_needs_the_flag_for_runs_and_load_tests() {
    let dir = TempDir::new("cli-protected");
    let (base, server) = serve();
    saved_workspace(dir.path(), &base);
    let mut store = SqliteStore::open(dir.path()).unwrap();
    let mut env = store.load_workspace().unwrap().environments.remove(0);
    env.protected = true;
    store.apply(&[Change::PutEnvironment(env)]).unwrap();
    drop(store);
    let data_dir = dir.path().to_string_lossy().into_owned();
    let target = [
        "Shop",
        "--data-dir",
        &data_dir,
        "--env",
        "Staging",
        "--request",
        "Healthy",
    ];

    let run = cli(&[&["run"][..], &target].concat());
    let load = cli(&[&["load", "--vus", "1", "--duration", "1s"][..], &target].concat());
    for refused in [run, load] {
        assert_eq!(refused.status.code(), Some(2));
        assert!(
            stderr(&refused).contains("'Staging' is protected; pass --allow-protected"),
            "{}",
            stderr(&refused)
        );
    }

    let allowed = cli(&[&["run", "--allow-protected"][..], &target].concat());
    assert_eq!(allowed.status.code(), Some(0), "{}", stderr(&allowed));
    assert_eq!(heads(&server).len(), 1, "the refused runs sent nothing");
}

#[test]
fn encrypted_saved_data_needs_its_key() {
    let dir = TempDir::new("cli-vault");
    let (base, _server) = serve();
    saved_workspace(dir.path(), &base);
    let store = SqliteStore::open(dir.path()).unwrap();
    rustman_store::vault::unlock(
        store.connection(),
        dir.path(),
        &rustman_store::vault::MemoryKeyStore::default(),
        true,
    )
    .unwrap();
    drop(store);
    let data_dir = dir.path().to_string_lossy().into_owned();

    let without_vault = cli(&["run", "Shop", "--data-dir", &data_dir, "--no-vault"]);
    let foreign_key = cli(&["run", "Shop", "--data-dir", &data_dir]);

    assert_eq!(without_vault.status.code(), Some(2));
    assert!(
        stderr(&without_vault).contains("is encrypted; run without --no-vault"),
        "{}",
        stderr(&without_vault)
    );
    assert_eq!(foreign_key.status.code(), Some(2));
    let refusal = stderr(&foreign_key);
    assert!(
        refusal.contains("import the recovery key") || refusal.contains("OS keyring"),
        "{refusal}"
    );
}

#[test]
fn nothing_to_run_is_a_usage_error() {
    let dir = TempDir::new("cli-errors");
    let data_dir = dir.path().to_string_lossy().into_owned();

    let output = cli(&["run", "Shop", "--data-dir", &data_dir]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("no saved Rustman data in"),
        "{}",
        stderr(&output)
    );
    assert!(
        !dir.path().join("rustman.db").exists(),
        "no database is created"
    );

    let output = cli(&["fly"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unknown command 'fly'"));
    assert!(stderr(&output).contains("Usage: rustman-cli run"));

    let file = collection_file(&dir);
    let output = cli(&["run", &file, "--request", "Nope"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("no request is called 'Nope'"));
}

#[test]
fn a_postman_collection_runs_too() {
    let dir = TempDir::new("cli-postman");
    let file = dir.path().join("postman.json");
    std::fs::write(
        &file,
        r#"{
            "info": {
                "name": "PM",
                "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
            },
            "item": [{ "name": "Ping", "request": { "method": "GET", "url": "{{base}}/ok" } }]
        }"#,
    )
    .unwrap();
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &file.to_string_lossy(),
        "--var",
        &format!("base={base}"),
    ]);

    assert!(heads(&server)[0].starts_with("GET /ok "));
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("GET Ping"));
}

#[test]
#[cfg(feature = "js-scripts")]
fn an_imported_collection_runs_its_collection_folder_and_request_scripts_in_order() {
    let dir = TempDir::new("cli-postman-scripts");
    let file = dir.path().join("scripts.json");
    let script = |listen: &str, line: &str| {
        format!(
            r#"{{ "listen": "{listen}", "script": {{ "type": "text/javascript", "exec": [{line:?}] }} }}"#
        )
    };
    let text = format!(
        r#"{{
            "info": {{ "name": "S", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" }},
            "event": [{root}],
            "item": [{{
                "name": "Folder",
                "event": [{folder}],
                "item": [
                    {{ "name": "First",
                       "event": [{own}, {own_test}],
                       "request": {{ "method": "GET", "url": "{{{{base}}}}/first",
                                     "header": [{{ "key": "X-Trace", "value": "{{{{trace}}}}" }}] }} }},
                    {{ "name": "Second",
                       "request": {{ "method": "GET", "url": "{{{{base}}}}/second",
                                     "header": [{{ "key": "X-Seen", "value": "{{{{seen}}}}" }}] }} }}
                ]
            }}]
        }}"#,
        root = script("prerequest", "pm.environment.set('trace', 'c');"),
        folder = script(
            "prerequest",
            "pm.environment.set('trace', pm.environment.get('trace') + 'f');"
        ),
        own = script(
            "prerequest",
            "pm.environment.set('trace', pm.environment.get('trace') + 'r');"
        ),
        own_test = script("test", "pm.collectionVariables.set('seen', 'yes');"),
    );
    std::fs::write(&file, text).unwrap();
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &file.to_string_lossy(),
        "--var",
        &format!("base={base}"),
    ]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let sent: Vec<String> = heads(&server)
        .iter()
        .map(|h| h.to_ascii_lowercase())
        .collect();
    assert!(sent[0].contains("x-trace: cfr"), "{}", sent[0]);
    assert!(sent[1].contains("x-seen: yes"), "{}", sent[1]);
}

/// A file with `Login`, whose test script stores a token, then `Profile`,
/// which sends it, and whose own test fails.
fn scripted_file(dir: &TempDir) -> String {
    let (collection, _) = collection();
    let mut login = request(&collection, "Login", "/login", 0);
    login.headers.clear();
    login.test_script =
        "pm.environment.set(\"token\", \"from-login\");\npm.test(\"logged in\", () => pm.response.to.have.status(200));".into();
    let mut profile = request(&collection, "Profile", "/profile", 1);
    profile.test_script = "pm.test(\"is created\", () => pm.response.to.have.status(201));".into();
    let path = dir.path().join("scripted.json");
    let file = ImportedCollection {
        collection,
        requests: vec![login, profile],
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
#[cfg(feature = "js-scripts")]
fn a_script_sets_a_variable_the_next_request_sends_and_a_failed_test_fails_the_run() {
    let dir = TempDir::new("cli-scripts");
    let file = scripted_file(&dir);
    let (base, server) = serve();

    let output = cli(&["run", &file, "--var", &format!("base={base}")]);

    let heads = heads(&server);
    assert!(
        heads[1]
            .to_ascii_lowercase()
            .contains("x-token: from-login"),
        "{heads:?}"
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let printed = stdout(&output);
    assert!(printed.contains("failed: is created"), "{printed}");
    assert!(!printed.contains("failed: logged in"), "{printed}");
    assert!(printed.ends_with("2 requests, 1 failed\n"), "{printed}");
}

#[test]
#[cfg(feature = "js-scripts")]
fn json_output_lists_each_test() {
    let dir = TempDir::new("cli-scripts-json");
    let file = scripted_file(&dir);
    let (base, server) = serve();

    let output = cli(&["run", &file, "--json", "--var", &format!("base={base}")]);

    heads(&server);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["requests"][1]["tests"],
        serde_json::json!([{ "name": "is created", "passed": false }])
    );
    assert_eq!(report["requests"][0]["passed"], true);
}

#[test]
fn no_scripts_runs_none() {
    let dir = TempDir::new("cli-no-scripts");
    let file = scripted_file(&dir);
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &file,
        "--no-scripts",
        "--var",
        &format!("base={base}"),
        "--var",
        "token=typed",
    ]);

    let heads = heads(&server);
    assert!(
        heads[1].to_ascii_lowercase().contains("x-token: typed"),
        "{heads:?}"
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
#[cfg(feature = "js-scripts")]
fn a_saved_collection_runs_the_app_s_global_scripts() {
    let dir = TempDir::new("cli-global");
    let (base, server) = serve();
    saved_workspace(dir.path(), &base);
    let mut store = SqliteStore::open(dir.path()).unwrap();
    store
        .save_session(&serde_json::json!({ "global_test_script": "pm.test(\"global\", () => {})" }))
        .unwrap();
    drop(store);
    let data_dir = dir.path().to_string_lossy().into_owned();

    let output = cli(&[
        "run",
        "Shop",
        "--data-dir",
        &data_dir,
        "--request",
        "Healthy",
        "--json",
    ]);

    heads(&server);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["requests"][0]["tests"],
        serde_json::json!([{ "name": "global", "passed": true }])
    );
}

#[test]
fn a_variable_nothing_defines_is_reported_and_fails_the_run_only_under_strict() {
    let dir = TempDir::new("cli-unresolved");
    let file = collection_file(&dir);
    let (base, _server) = serve();
    let base_var = format!("base={base}");

    let lenient = cli(&["run", &file, "--request", "Healthy", "--var", &base_var]);
    assert_eq!(
        lenient.status.code(),
        Some(0),
        "{}{}",
        stdout(&lenient),
        stderr(&lenient)
    );
    assert!(
        stdout(&lenient).contains("not defined: {{token}}"),
        "{}",
        stdout(&lenient)
    );

    let strict = cli(&[
        "run",
        &file,
        "--request",
        "Healthy",
        "--var",
        &base_var,
        "--strict",
    ]);
    assert_eq!(
        strict.status.code(),
        Some(1),
        "{}{}",
        stdout(&strict),
        stderr(&strict)
    );

    let defined = cli(&[
        "run",
        &file,
        "--request",
        "Healthy",
        "--var",
        &base_var,
        "--var",
        "token=t",
        "--strict",
        "--json",
    ]);
    assert_eq!(
        defined.status.code(),
        Some(0),
        "{}{}",
        stdout(&defined),
        stderr(&defined)
    );
    assert!(
        !stdout(&defined).contains("unresolved"),
        "{}",
        stdout(&defined)
    );
}

#[test]
fn a_request_s_own_timeout_beats_the_flag() {
    let dir = TempDir::new("cli-own-timeout");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
    });
    let (collection, mut requests) = collection();
    requests.truncate(1);
    requests[0].timeout_ms = Some(1000);
    let path = dir.path().join("slow.json");
    let file = ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();

    let started = std::time::Instant::now();
    let output = cli(&[
        "run",
        &path.to_string_lossy(),
        "--var",
        &format!("base={base}"),
        "--timeout",
        "60000",
    ]);

    assert!(
        started.elapsed() < Duration::from_secs(30),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(stdout(&output).starts_with("ERR"), "{}", stdout(&output));
    server.join().unwrap();
}

#[test]
fn proxy_and_certificate_flags_shape_the_client() {
    let dir = TempDir::new("cli-proxy");
    let (proxy, heads_seen) = serve();
    let file = collection_file(&dir);

    let output = cli(&[
        "run",
        &file,
        "--request",
        "Healthy",
        "--var",
        "base=http://api.example.invalid",
        "--var",
        "token=t",
        "--proxy",
        &proxy,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let sent = heads(&heads_seen);
    assert!(
        sent[0].starts_with("GET http://api.example.invalid/ok HTTP/1.1"),
        "{}",
        sent[0]
    );

    let half = cli(&["run", &file, "--cert", "client.pem"]);
    assert_eq!(half.status.code(), Some(2));
    assert!(
        stderr(&half).contains("--cert and --key go together"),
        "{}",
        stderr(&half)
    );

    let missing = cli(&["run", &file, "--cacert", "no-such-ca.pem"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("no-such-ca.pem"),
        "{}",
        stderr(&missing)
    );
}

fn checks_collection_file(dir: &TempDir, base: &str, expected_status: &str) -> String {
    use rustman_core::checks::{Check, Extractor, Op, Subject, VariableScope};
    let (mut collection, _) = collection();
    collection.variables = [("base", base)]
        .map(|(key, value)| Variable {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            ..Variable::new_empty()
        })
        .to_vec();
    let mut first = request(&collection, "First", "/ok", 0);
    first.checks.rules = vec![
        Check::new(Subject::Status, Op::Equals, expected_status),
        Check::new(Subject::Body, Op::Equals, "ok"),
    ];
    first.checks.extractors = vec![Extractor::new(
        Subject::Body,
        VariableScope::Collection,
        "token",
    )];
    let second = request(&collection, "Second", "/ok", 1);
    let path = dir.path().join("checks.json");
    let file = ImportedCollection {
        collection,
        requests: vec![first, second],
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn checks_run_without_scripts_and_what_they_extract_reaches_the_next_request() {
    let dir = TempDir::new("cli-checks");
    let (base, sent) = serve();
    let file = checks_collection_file(&dir, &base, "200");
    let output = cli(&["run", &file, "--no-scripts"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let heads = heads(&sent);
    assert_eq!(heads.len(), 2);
    assert!(
        heads[1].to_ascii_lowercase().contains("x-token: ok"),
        "{}",
        heads[1]
    );
}

#[test]
fn a_failed_check_fails_the_run_and_names_the_actual_value() {
    let dir = TempDir::new("cli-checks-fail");
    let (base, _sent) = serve();
    let file = checks_collection_file(&dir, &base, "500");
    let output = cli(&["run", &file, "--no-scripts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("status equals 500 (got 200)"),
        "{}",
        stdout(&output)
    );
}

fn healthy_only(dir: &TempDir, base: &str) -> String {
    let (mut collection, requests) = collection();
    collection.variables = [("base", base)]
        .map(|(key, value)| Variable {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            ..Variable::new_empty()
        })
        .to_vec();
    let path = dir.path().join("healthy.json");
    let file = ImportedCollection {
        collection,
        requests: requests[..1].to_vec(),
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn a_data_file_runs_the_collection_once_per_row_with_its_columns_as_variables() {
    let dir = TempDir::new("cli-data");
    let (base, sent) = serve();
    let file = healthy_only(&dir, &base);
    let data = dir.path().join("rows.csv");
    std::fs::write(&data, "token,note\nalpha,one\n\"be,ta\",two\ngamma,three\n").unwrap();
    let output = cli(&["run", &file, "--data", &data.to_string_lossy()]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let printed = stdout(&output);
    assert!(
        printed.contains("Iteration 1 of 3") && printed.contains("Iteration 3 of 3"),
        "{printed}"
    );
    assert!(printed.ends_with("3 requests, 0 failed\n"), "{printed}");
    let tokens: Vec<String> = heads(&sent)
        .iter()
        .map(|h| {
            h.lines()
                .find(|l| l.to_ascii_lowercase().starts_with("x-token:"))
                .unwrap()[8..]
                .trim()
                .to_owned()
        })
        .collect();
    assert_eq!(tokens, ["alpha", "be,ta", "gamma"]);
}

#[test]
fn n_limits_the_rows_and_json_output_numbers_each_pass() {
    let dir = TempDir::new("cli-data-json");
    let (base, sent) = serve();
    let file = healthy_only(&dir, &base);
    let data = dir.path().join("rows.json");
    std::fs::write(&data, r#"[{"token":"a"},{"token":"b"},{"token":"c"}]"#).unwrap();
    let output = cli(&[
        "run",
        &file,
        "--json",
        "--data",
        &data.to_string_lossy(),
        "-n",
        "2",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(heads(&sent).len(), 2);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let passes: Vec<u64> = report["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["iteration"].as_u64().unwrap())
        .collect();
    assert_eq!(passes, [1, 2]);
}

#[test]
fn n_without_data_repeats_the_run_and_a_failure_anywhere_fails_it() {
    let dir = TempDir::new("cli-repeat");
    let file = collection_file(&dir);
    let (base, sent) = serve();
    let output = cli(&[
        "run",
        &file,
        "-n",
        "2",
        "--var",
        &format!("base={base}"),
        "--var",
        "token=t",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(heads(&sent).len(), 4);
    assert!(
        stdout(&output).ends_with("4 requests, 2 failed\n"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_bad_data_file_is_a_usage_error_and_sends_nothing() {
    let dir = TempDir::new("cli-data-bad");
    let (base, sent) = serve();
    let file = healthy_only(&dir, &base);
    let data = dir.path().join("bad.csv");
    std::fs::write(&data, "a,b\n1,2,3\n").unwrap();
    let output = cli(&["run", &file, "--data", &data.to_string_lossy()]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("row 1"), "{}", stderr(&output));
    let missing = cli(&[
        "run",
        &file,
        "--data",
        &dir.path().join("nope.csv").to_string_lossy(),
    ]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(heads(&sent).is_empty());
}

#[test]
fn output_without_data_has_no_iteration_lines_or_fields() {
    let dir = TempDir::new("cli-golden");
    let file = healthy_only(&dir, &serve().0);
    let text = cli(&["run", &file]);
    assert!(!stdout(&text).contains("Iteration"));
    let json = cli(&["run", &file, "--json"]);
    assert!(!stdout(&json).contains("iteration"));
}

#[cfg(feature = "js-scripts")]
fn flow_file(dir: &TempDir, scripts: [(&str, &str); 3]) -> String {
    let (collection, _) = collection();
    let requests = scripts
        .iter()
        .enumerate()
        .map(|(order, (name, script))| {
            let mut saved = request(
                &collection,
                name,
                &format!("/{name}"),
                i64::try_from(order).unwrap_or(0),
            );
            saved.headers.clear();
            saved.pre_request_script = (*script).into();
            saved
        })
        .collect();
    let path = dir.path().join("flow.json");
    let file = ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
#[cfg(feature = "js-scripts")]
fn set_next_request_jumps_and_null_stops_and_skip_sends_nothing() {
    let dir = TempDir::new("cli-flow");
    let (base, server) = serve();
    let var = format!("base={base}");

    let jump = flow_file(
        &dir,
        [
            ("A", "pm.execution.setNextRequest('C')"),
            ("B", ""),
            ("C", ""),
        ],
    );
    let output = cli(&["run", &jump, "--var", &var]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let sent: Vec<String> = heads(&server)
        .iter()
        .map(|h| h.lines().next().unwrap().to_owned())
        .collect();
    assert!(
        sent[0].starts_with("GET /A ") && sent[1].starts_with("GET /C "),
        "{sent:?}"
    );
    assert_eq!(sent.len(), 2);

    let stop = flow_file(
        &dir,
        [
            ("A", "pm.execution.setNextRequest(null)"),
            ("B", ""),
            ("C", ""),
        ],
    );
    let output = cli(&["run", &stop, "--var", &var]);
    assert!(
        stdout(&output).ends_with(
            "1 request, 0 failed
"
        ),
        "{}",
        stdout(&output)
    );

    let skip = flow_file(
        &dir,
        [("A", "pm.execution.skipRequest()"), ("B", ""), ("C", "")],
    );
    heads(&server);
    let output = cli(&["run", &skip, "--var", &var]);
    let printed = stdout(&output);
    assert!(printed.contains("SKIP"), "{printed}");
    assert_eq!(heads(&server).len(), 2, "A was not sent, B and C were");

    let again = flow_file(
        &dir,
        [
            ("A", "pm.execution.setNextRequest('A')"),
            ("B", ""),
            ("C", ""),
        ],
    );
    let output = cli(&["run", &again, "--var", &var]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("stopped after 30 requests"),
        "{}",
        stderr(&output)
    );
}

#[cfg(feature = "js-scripts")]
#[test]
fn a_pre_request_script_fetches_a_token_with_send_request_and_the_request_sends_it() {
    let dir = TempDir::new("cli-fetch");
    let (collection, _) = collection();
    let mut request = request(&collection, "Needs token", "/ok", 0);
    request.pre_request_script = r#"
        pm.sendRequest(pm.environment.get("base") + "/token", (err, res) => {
            if (err) throw err;
            pm.request.headers.upsert({ key: "X-Fetched", value: res.json().token });
        });
    "#
    .into();
    let path = dir.path().join("fetch.json");
    let file = ImportedCollection {
        collection,
        requests: vec![request],
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    let (base, server) = serve();

    let output = cli(&[
        "run",
        &path.to_string_lossy(),
        "--var",
        &format!("base={base}"),
        "--var",
        "token=t1",
    ]);

    let heads = heads(&server);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(heads[0].starts_with("GET /token "), "{heads:?}");
    assert!(heads[1].starts_with("GET /ok "), "{heads:?}");
    assert!(
        heads[1]
            .to_ascii_lowercase()
            .contains("x-fetched: fetched-1"),
        "{heads:?}"
    );
}

fn spec_file(dir: &TempDir, responses: &str) -> String {
    let path = dir.path().join("spec.json");
    std::fs::write(
        &path,
        format!(r#"{{"openapi":"3.0.0","paths":{{"/ok":{{"get":{{"responses":{responses}}}}}}}}}"#),
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn a_spec_checks_every_response_and_a_mismatch_fails_the_run() {
    let dir = TempDir::new("cli-contract");
    let (collection, _) = collection();
    let requests = vec![request(&collection, "Healthy", "/ok", 0)];
    let path = dir.path().join("c.json");
    let file = ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();
    let path = path.to_string_lossy().into_owned();
    let (base, server) = serve();
    let base_var = format!("base={base}");

    let matching = spec_file(&dir, r#"{"200":{"description":"ok"}}"#);
    let output = cli(&[
        "run", &path, "--var", &base_var, "--var", "token=t", "--spec", &matching,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );

    let wrong_status = spec_file(&dir, r#"{"201":{"description":"made"}}"#);
    let output = cli(&[
        "run",
        &path,
        "--var",
        &base_var,
        "--var",
        "token=t",
        "--spec",
        &wrong_status,
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(
        stdout(&output).contains("contract: GET /ok does not declare status 200"),
        "{}",
        stdout(&output)
    );

    let output = cli(&[
        "run",
        &path,
        "--var",
        &base_var,
        "--var",
        "token=t",
        "--spec",
        &wrong_status,
        "--no-contract",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stdout(&output));

    let output = cli(&["run", &path, "--var", &base_var, "--spec", "missing.json"]);
    assert_eq!(output.status.code(), Some(2));
    heads(&server);
}

fn data_dir_arg(dir: &TempDir) -> String {
    dir.path().to_string_lossy().into_owned()
}

#[test]
fn a_recorded_baseline_passes_unchanged_and_fails_when_the_response_changes() {
    let dir = TempDir::new("cli-baseline");
    let (base, _server) = serve();
    saved_workspace(dir.path(), &base);
    let data_dir = data_dir_arg(&dir);
    let args = |mode: &'static str| {
        [
            "run",
            "Shop",
            "--data-dir",
            data_dir.as_str(),
            "--env",
            "Staging",
            "--request",
            "Healthy",
            "--baseline",
            mode,
        ]
        .map(str::to_owned)
    };
    let run = |mode| {
        let args = args(mode);
        cli(&args.iter().map(String::as_str).collect::<Vec<_>>())
    };

    let unrecorded = run("check");
    assert_eq!(unrecorded.status.code(), Some(1), "{}", stderr(&unrecorded));
    assert!(stdout(&unrecorded).contains("none recorded"));

    let recorded = run("record");
    assert_eq!(recorded.status.code(), Some(0), "{}", stderr(&recorded));
    assert!(stderr(&recorded).contains("recorded 1 baseline"));

    let same = run("check");
    assert_eq!(same.status.code(), Some(0), "{}", stdout(&same));

    let mut store = SqliteStore::open(dir.path()).unwrap();
    let mut moved = store
        .load_workspace()
        .unwrap()
        .requests
        .into_iter()
        .find(|r| r.name == "Healthy")
        .unwrap();
    moved.url = "{{base}}/fail".into();
    store.apply(&[Change::PutRequest(Box::new(moved))]).unwrap();
    let changed = run("check");
    assert_eq!(changed.status.code(), Some(1));
    assert!(
        stdout(&changed).contains("baseline: status 200 became 500"),
        "{}",
        stdout(&changed)
    );
}

#[test]
fn baselines_are_kept_per_environment_with_baseline_env() {
    let dir = TempDir::new("cli-baseline-env");
    let (base, _server) = serve();
    saved_workspace(dir.path(), &base);
    let data_dir = data_dir_arg(&dir);
    let run = |extra: &[&str]| {
        let mut args = vec![
            "run",
            "Shop",
            "--data-dir",
            data_dir.as_str(),
            "--request",
            "Healthy",
            "--var",
            "token=t",
        ];
        args.extend_from_slice(extra);
        cli(&args)
    };
    let record = run(&["--env", "Staging", "--baseline", "record", "--baseline-env"]);
    assert_eq!(record.status.code(), Some(0), "{}", stderr(&record));

    let same_env = run(&["--env", "Staging", "--baseline", "check", "--baseline-env"]);
    assert_eq!(same_env.status.code(), Some(0), "{}", stdout(&same_env));

    let no_env = run(&["--baseline", "check", "--baseline-env"]);
    assert_eq!(no_env.status.code(), Some(1), "{}", stdout(&no_env));
}

#[test]
fn a_baseline_needs_a_collection_saved_in_the_app() {
    let dir = TempDir::new("cli-baseline-file");
    let (base, _server) = serve();
    let file = collection_file_with_variables(&dir, &base);

    let output = cli(&["run", &file, "--baseline", "check"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--baseline needs a collection saved in the app"));
}

#[test]
fn a_bad_baseline_mode_is_a_usage_error() {
    let output = cli(&["run", "Shop", "--baseline", "keep"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--baseline takes record or check"));
}

#[test]
fn reporters_write_junit_html_and_json_files_while_the_table_stays_on_stdout() {
    let dir = TempDir::new("cli-reporters");
    let (base, _server) = serve();
    let file = collection_file_with_variables(&dir, &base);
    let junit = dir.path().join("results.xml");
    let html = dir.path().join("results.html");
    let json = dir.path().join("results.json");

    let output = cli(&[
        "run",
        &file,
        "--reporter",
        "junit",
        "--out",
        junit.to_str().unwrap(),
        "--reporter",
        "html",
        "--out",
        html.to_str().unwrap(),
        "--reporter",
        "json",
        "--out",
        json.to_str().unwrap(),
        "--reporter",
        "table",
    ]);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(stdout(&output).contains("2 requests, 1 failed"));
    let xml = std::fs::read_to_string(&junit).unwrap();
    assert!(xml.contains("<testsuite name=\"Shop\" tests=\"2\" failures=\"1\" errors=\"0\""));
    assert!(xml.contains("<failure message=\"status 500\""));
    let page = std::fs::read_to_string(&html).unwrap();
    assert!(page.contains("2 requests, 1 failed") && !page.contains("<script"));
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(report["failed"], 1);
}

#[test]
fn json_without_out_prints_to_stdout_and_junit_needs_a_file() {
    let dir = TempDir::new("cli-reporters-usage");
    let (base, _server) = serve();
    let file = collection_file_with_variables(&dir, &base);

    let json = cli(&["run", &file, "--reporter", "json", "--request", "Healthy"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    assert!(stdout(&json).trim_start().starts_with('{'));

    let junit = cli(&["run", &file, "--reporter", "junit"]);
    assert_eq!(junit.status.code(), Some(2));
    assert!(stderr(&junit).contains("--reporter junit needs --out FILE"));

    let stray = cli(&["run", &file, "--out", "x.xml"]);
    assert_eq!(stray.status.code(), Some(2));
    assert!(stderr(&stray).contains("--out comes after the --reporter"));

    let unknown = cli(&["run", &file, "--reporter", "xml"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("--reporter takes table, json, junit or html"));
}

fn load_args<'a>(file: &'a str, base_var: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "load",
        file,
        "--request",
        "Healthy",
        "--var",
        base_var,
        "--vus",
        "1",
        "--duration",
        "1s",
    ];
    args.extend_from_slice(extra);
    args
}

#[test]
fn a_load_run_exits_0_when_every_threshold_passes_and_1_when_one_fails() {
    let dir = TempDir::new("cli-load");
    let (base, server) = serve();
    let file = collection_file(&dir);
    let base_var = format!("base={base}");

    let passing = cli(&load_args(
        &file,
        &base_var,
        &["--threshold", "max<30s", "--threshold", "error_rate<1%"],
    ));
    let text = stdout(&passing);
    assert_eq!(passing.status.code(), Some(0), "{text}{}", stderr(&passing));
    assert!(text.contains("pass  max<30s"), "{text}");
    assert!(!heads(&server).is_empty());

    let failing = cli(&load_args(&file, &base_var, &["--threshold", "p50<1us"]));
    let text = stdout(&failing);
    assert_eq!(failing.status.code(), Some(1), "{text}{}", stderr(&failing));
    assert!(text.contains("FAIL  p50<1us"), "{text}");
}

#[test]
fn a_load_junit_report_has_one_case_per_threshold_and_marks_the_failed_one() {
    let dir = TempDir::new("cli-load-junit");
    let (base, _server) = serve();
    let file = collection_file(&dir);
    let base_var = format!("base={base}");
    let report = dir.path().join("load.xml");
    let report_path = report.to_string_lossy().into_owned();

    let output = cli(&load_args(
        &file,
        &base_var,
        &[
            "--threshold",
            "max<30s",
            "--threshold",
            "p50<1us",
            "--reporter",
            "junit",
            "--out",
            &report_path,
        ],
    ));
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}{}",
        stdout(&output),
        stderr(&output)
    );
    let xml = std::fs::read_to_string(&report).unwrap();
    assert_eq!(xml.matches("<testcase ").count(), 2, "{xml}");
    assert_eq!(xml.matches("<failure ").count(), 1, "{xml}");
    assert!(xml.contains("tests=\"2\" failures=\"1\""), "{xml}");
}

#[test]
fn a_load_run_that_cannot_start_exits_2_and_says_why() {
    let dir = TempDir::new("cli-load-setup");
    let file = collection_file(&dir);

    let none = cli(&["load", &file]);
    assert_eq!(none.status.code(), Some(2));
    assert!(
        stderr(&none).contains("exactly one of --vus, --stages or --rps"),
        "{}",
        stderr(&none)
    );

    let bad = cli(&["load", &file, "--vus", "5", "--threshold", "p95 under 5"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(stderr(&bad).contains("--threshold"), "{}", stderr(&bad));

    let missing = cli(&["load", &file, "--vus", "1", "--request", "Nope"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        stderr(&missing).contains("no request is called 'Nope'"),
        "{}",
        stderr(&missing)
    );
}

/// The CLI serving a mock, ended when the test ends, passed or not.
struct MockProcess {
    child: std::process::Child,
    lines: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    address: String,
    prefix: String,
}

impl Drop for MockProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl MockProcess {
    fn start(source: &Path, options: &[&str]) -> Self {
        use std::io::BufRead;

        let mut child = Command::new(env!("CARGO_BIN_EXE_rustman-cli"))
            .arg("mock")
            .arg(source)
            .args(options)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let started = lines.next().unwrap().unwrap();
        let base = started
            .split_whitespace()
            .find_map(|word| word.strip_prefix("http://"))
            .expect("the address is printed");
        let (address, prefix) = base.split_once('/').unwrap_or((base, ""));
        Self {
            address: address.to_owned(),
            prefix: prefix.to_owned(),
            child,
            lines,
        }
    }

    fn line(&mut self) -> String {
        self.lines.next().unwrap().unwrap()
    }

    fn get(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }
}

#[test]
fn a_mock_serves_the_saved_examples_and_logs_each_call() {
    let dir = TempDir::new("cli-mock");
    let (collection, mut requests) = collection();
    requests[0].url = "{{base}}/items/{{id}}".into();
    requests[0].examples = vec![
        rustman_core::example::SavedExample::from_parts("ok", 200, "OK", &[], "{\"a\":1}", 0)
            .unwrap(),
    ];
    let file = dir.path().join("api.json");
    let exported = native_export(
        &ImportedCollection::from_parts(collection, &[], &requests),
        ExportOptions::default(),
    );
    std::fs::write(&file, exported).unwrap();

    let mut mock = MockProcess::start(&file, &["--base-path", "/v1"]);
    assert_eq!(mock.prefix, "v1");
    assert!(mock.get("/v1/items/7").ends_with("{\"a\":1}"));
    assert!(mock.get("/v1/none").starts_with("HTTP/1.1 404 "));
    let hit = mock.line();
    assert!(
        hit.starts_with("GET ") && hit.contains("/v1/items/7  200"),
        "{hit}"
    );
    let miss = mock.line();
    assert!(miss.ends_with("no request matches"), "{miss}");
}

#[test]
fn a_mock_of_an_api_spec_answers_and_validates_without_examples() {
    let dir = TempDir::new("cli-mock-spec");
    let file = dir.path().join("spec.json");
    std::fs::write(
        &file,
        r#"{"openapi":"3.0.0","info":{"title":"t","version":"1"},"paths":{"/pets/{id}":{"get":{
            "parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"integer"}}],
            "responses":{"200":{"description":"ok","content":{"application/json":{"schema":
                {"type":"object","properties":{"id":{"type":"integer"}}}}}}}}}}}"#,
    )
    .unwrap();
    let mock = MockProcess::start(&file, &["--validate"]);
    assert!(mock.get("/pets/7").ends_with(r#"{"id":1}"#));
    assert!(mock.get("/pets/rex").starts_with("HTTP/1.1 400 "));
}

/// Two ids listed, each fetched in turn, after a call whose failure leads on.
fn flow_shop(base: &str, first_path: &str) -> ImportedCollection {
    use rustman_core::checks::VariableScope;
    use rustman_core::flow::{Assignment, Flow, NodeKind, Port};

    let (mut collection, _) = collection();
    collection.variables = vec![Variable {
        key: "base".into(),
        value: base.into(),
        ..Variable::new_empty()
    }];
    let requests = vec![
        request(&collection, "First", first_path, 0),
        request(&collection, "Detail", "/items/{{id}}", 1),
    ];
    let mut flow = Flow::new(collection.id.clone(), "Checkout".into());
    let send = |request: &SavedRequest| NodeKind::Request {
        request_id: request.id.clone(),
    };
    let ids = NodeKind::SetVariables {
        assignments: vec![Assignment {
            scope: VariableScope::Environment,
            name: "ids".into(),
            template: "[4,5]".into(),
        }],
    };
    let each = NodeKind::ForEach {
        variable: "ids".into(),
        path: "$".into(),
        item_var: "id".into(),
    };
    let first = flow.add("First".into(), send(&requests[0]), (0.0, 0.0));
    let ids = flow.add("Ids".into(), ids, (300.0, 0.0));
    let each = flow.add("Each".into(), each, (600.0, 0.0));
    let detail = flow.add("Detail".into(), send(&requests[1]), (900.0, 0.0));
    flow.connect(&first, Port::Ok, &ids);
    flow.connect(&ids, Port::Next, &each);
    flow.connect(&each, Port::Each, &detail);
    flow.connect(&detail, Port::Ok, &each);
    ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: vec![flow],
    }
}

fn shared(dir: &TempDir, shop: &ImportedCollection) -> String {
    let path = dir.path().join("shop.json");
    std::fs::write(&path, native_export(shop, ExportOptions::default())).unwrap();
    path.to_string_lossy().into_owned()
}

fn paths(sent: &Receiver<String>) -> Vec<String> {
    let path = |head: &String| head.split(' ').nth(1).unwrap_or_default().to_owned();
    heads(sent).iter().map(path).collect()
}

#[test]
fn a_flow_runs_from_a_file_and_from_the_saved_data() {
    let dir = TempDir::new("cli-flow");
    let (base, sent) = serve();
    let shop = flow_shop(&base, "/ok");
    let file = shared(&dir, &shop);
    let strict = ["flow", &file, "--flow", "Checkout", "--strict"];
    assert_eq!(cli(&strict).status.code(), Some(1), "{{token}} is missing");
    paths(&sent);
    let output = cli(&[&strict[..], &["--var", "token=x"]].concat());
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(paths(&sent), ["/ok", "/items/4", "/items/5"]);
    let printed = stdout(&output);
    let labels: Vec<&str> = printed
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        labels,
        ["200", "set", "1/2", "200", "2/2", "200", "done", "3"]
    );
    assert!(printed.ends_with("3 requests, 0 failed\n"), "{printed}");

    let data = TempDir::new("cli-flow-data");
    let mut store = SqliteStore::open(data.path()).unwrap();
    let mut changes = vec![Change::PutCollection(shop.collection.clone())];
    for request in &shop.requests {
        changes.push(Change::PutRequest(Box::new(request.clone())));
    }
    changes.push(Change::PutFlow(Box::new(shop.flows[0].clone())));
    store.apply(&changes).unwrap();
    drop(store);
    let id = &shop.flows[0].id;
    let data_dir = data_dir_arg(&data);
    let output = cli(&["flow", "Shop", "--flow", id, "--data-dir", &data_dir]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(paths(&sent).len(), 3);
}

#[test]
fn a_failure_nothing_handles_ends_the_flow_and_a_handled_one_does_not() {
    use rustman_core::flow::Port;

    let dir = TempDir::new("cli-flow-fail");
    let (base, sent) = serve();
    let mut shop = flow_shop(&base, "/fail");
    let junit = dir.path().join("junit.xml");
    let junit_arg = junit.to_string_lossy().into_owned();
    let run = |shop: &ImportedCollection| {
        let file = shared(&dir, shop);
        let reports = ["--reporter", "junit", "--out", &junit_arg];
        cli(&[&["flow", &file, "--flow", "Checkout"][..], &reports].concat())
    };
    let output = run(&shop);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(paths(&sent), ["/fail"]);
    let said = stderr(&output);
    assert!(said.contains("its fail port leads nowhere"), "{said}");
    let report = std::fs::read_to_string(&junit).unwrap();
    assert!(report.contains("failures=\"1\""), "{report}");
    assert!(report.contains("classname=\"Checkout\""), "{report}");

    let nodes = &shop.flows[0].nodes;
    let (first, ids) = (nodes[0].id.clone(), nodes[1].id.clone());
    shop.flows[0].connect(&first, Port::Fail, &ids);
    let output = run(&shop);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(paths(&sent), ["/fail", "/items/4", "/items/5"]);
    let report = std::fs::read_to_string(&junit).unwrap();
    assert!(report.contains("failures=\"0\""), "{report}");
    assert!(
        report.contains("-&gt; 500"),
        "still says what came: {report}"
    );
}

#[test]
fn a_step_that_goes_wrong_fails_the_flow_and_is_in_the_report() {
    use rustman_core::flow::NodeKind;

    let dir = TempDir::new("cli-flow-step");
    let (base, sent) = serve();
    let mut shop = flow_shop(&base, "/ok");
    if let NodeKind::SetVariables { assignments } = &mut shop.flows[0].nodes[1].kind {
        assignments[0].template = "not json".into();
    }
    let file = shared(&dir, &shop);
    let output = cli(&["flow", &file, "--flow", "Checkout", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(paths(&sent), ["/ok"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failed"], 1);
    assert_eq!(report["requests"][1]["name"], "Each");
    assert!(stderr(&output).contains("Each: "), "{}", stderr(&output));
}

#[test]
fn a_flow_that_cannot_run_exits_2_and_sends_nothing() {
    let dir = TempDir::new("cli-flow-usage");
    let (base, sent) = serve();
    let mut shop = flow_shop(&base, "/ok");
    let file = shared(&dir, &shop);
    let output = cli(&["flow", &file, "--flow", "Nope"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("there is Checkout"));
    shop.requests.remove(0);
    let file = shared(&dir, &shop);
    let output = cli(&["flow", &file, "--flow", "Checkout"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("First: The request this node sends no longer exists"));
    let output = cli(&["flow", &collection_file(&dir), "--flow", "Checkout"]);
    assert!(stderr(&output).contains("has no flows"));
    assert!(paths(&sent).is_empty());
}

/// The golden flow: its script node needs the engine.
#[cfg(feature = "js-scripts")]
#[test]
fn the_golden_flow_runs() {
    let dir = TempDir::new("cli-flow-golden");
    let (base, sent) = serve();
    let golden = include_str!("../../../tests/fixtures/golden/flow.json");
    let mut shop = flow_shop(&base, "/ok");
    let mut flow: rustman_core::flow::Flow = serde_json::from_str(golden).unwrap();
    shop.requests[0].id = "req-full".into();
    flow.collection_id = shop.collection.id.clone();
    shop.flows = vec![flow];
    let file = shared(&dir, &shop);
    let output = cli(&["flow", &file, "--flow", "flow-login"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(paths(&sent), ["/ok"]);
    let printed = stdout(&output);
    for (label, count) in [("true", 1), ("waited", 1), ("done", 4), ("stop", 1)] {
        let found = printed.lines().filter(|line| line.starts_with(label));
        assert_eq!(found.count(), count, "{label}: {printed}");
    }
}

#[cfg(feature = "grpc")]
#[test]
fn a_grpc_call_runs_like_any_other_request() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (address, _) = runtime.block_on(rustman_testkit::grpc::shop(rustman_testkit::grpc::V1));
    let dir = TempDir::new("cli-grpc");
    let (collection, _) = collection();
    let call = |name: &str, id: &str| {
        let mut request = SavedRequest::new_in(collection.id.clone(), name.into());
        request.set_protocol(rustman_core::domain::protocol::Protocol::Grpc);
        request.url.clone_from(&address);
        request.protocol_options.grpc.method = "shop.v1.Shop/GetItem".into();
        request.body = format!(r#"{{"id": "{id}"}}"#);
        request
    };
    let requests = vec![call("Found", "a1"), call("Refused", "")];
    let file = ImportedCollection {
        collection: collection.clone(),
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    let path = dir.path().join("grpc.json");
    std::fs::write(&path, native_export(&file, ExportOptions::default())).unwrap();

    let output = cli(&["run", &path.to_string_lossy()]);
    let printed = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{printed}{}",
        stderr(&output)
    );
    let lines: Vec<&str> = printed.lines().collect();
    assert!(lines[0].starts_with("200 "), "{printed}");
    assert!(lines[1].starts_with("400 "), "{printed}");
}
