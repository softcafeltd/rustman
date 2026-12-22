# Rustman

A free and open source alternative to Postman, built in Rust with iced. Native, no webview, no account, no telemetry.

API clients should not need an account, hundreds of megabytes, or a whole browser to send an HTTP request. Rustman is a small native app that keeps everything you do on your machine, and it opens the Postman collections, cURL commands and OpenAPI specs you already have.

Rustman is maintained by [SoftCafe IT Solution Ltd](https://softcafesolution.com/) and the community. It began as a fork of [rust-man-org/rustman](https://github.com/rust-man-org/rustman); see [NOTICE.md](NOTICE.md) for the history and credits.

**[Download](https://github.com/softcafeltd/rustman/releases/latest)** · **[Documentation](docs/DEVELOPMENT.md)** · **[Roadmap](ROADMAP.md)** · **[Discussions](https://github.com/softcafeltd/rustman/discussions)** · **[Contributing](CONTRIBUTING.md)**

---

## What's new

The full list is in [CHANGELOG.md](CHANGELOG.md). Since the fork, Rustman has gained:

- **JavaScript scripting** with the Postman `pm.*` API, on a pure Rust engine with no file or network access.
- **Lossless Postman v2.1 import and export**, with collection variables, scripts at every level, inherited auth, and environments.
- **Variables everywhere.** Globals, collection variables, dynamic values like `{{$guid}}`, colour, hover, in-place editing and inline creation in every field, and warnings for names nothing defines.
- **A collection runner** in the app and in `rustman-cli run`.
- **Network options:** a per-request timeout, a private certificate authority, mutual TLS and a proxy.
- **Auth parity with Postman:** OAuth 2.0, JWT and inheritance from folders and collections.
- **A locked-down offline build.** No self-update, no outside hosts, and a test that keeps it that way.

## Free, and staying that way

Rustman is free and open source, and it will stay that way.

- No paid plans or subscriptions.
- No account.
- No telemetry or analytics.
- Your collections, history and environments live on your machine.

The app makes no network call you didn't ask for. There is no update check and no link that opens a browser. The only traffic is on demand: the requests you send, an OAuth 2.0 token you ask for with **Get token**, and whatever you sync with Git. [docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md) lists what was reviewed, and a test (`tests/offline_guard.rs`) fails if an outside host or a telemetry crate is added.

## Why Rustman

| | Rustman | Postman | Bruno |
|---|---|---|---|
| Price | Free forever | Freemium / $14mo | Free |
| Install size | ~30 MB | ~350 MB | ~100 MB |
| No account | Yes | No | Yes |
| Zero telemetry | Yes | No | Yes |
| Native GUI (no webview) | Yes | No | No |
| Native HTTP (no CORS) | Yes | No | No |
| WebSocket support | Yes | Yes | No |
| Git for collections | Yes (local + remote) | No | Yes |
| Command palette | Yes | Yes | Yes |
| Pre/post scripts | Yes (JavaScript, `pm.*` subset) | Yes | Yes |
| Command line runner | Yes (`rustman-cli`) | Yes (Newman) | Yes (Bruno CLI) |
| Large response viewer | Yes | No | No |

## Features

### Interface

- **Native GUI.** Built with [iced](https://github.com/iced-rs/iced) and drawn with wgpu. No webview, no Electron, no JavaScript runtime.
- **The 0.4.0 layout.** Underline tabs, one URL field with the method inside it, and the response status, time and size in the response tab bar. Loading and error states have a Retry button. The title bar has a search box; **Use system title bar** in Settings → General switches to your desktop's window frame.
- **Command palette.** Ctrl/Cmd+K (or Ctrl/Cmd+P) searches open tabs, saved requests, history and commands, shown in groups.
- **Settings pages.** General (title bar, request timeout, global scripts), Appearance (theme, layout, zoom), Network & TLS, Git, Shortcuts, and About (version and a note that nothing leaves the machine).
- **Themes.** Violet, Amber, Midnight, Nord, Dracula, Kanagawa, Solarized and Light, picked from preview cards in Settings → Appearance.
- **Sessions.** Open tabs, unsaved edits included, are saved in the background 1.5 s after you stop typing and come back on the next launch, with the layout, split, zoom and sidebar.
- **Portable Linux build.** No WebKitGTK, GTK or pdfium dependency, so one binary runs on Debian, Arch, NixOS, immutable distros and minimal systems. HTML responses show as readable text.

### Requests and responses

- **HTTP through reqwest.** No browser CORS limits. gzip, deflate, brotli and zstd responses are decoded, and the response keeps its real `Content-Encoding`, `Content-Length` and size on the wire. The response header shows how many redirects were followed.
- **JSONPath filter.** Ctrl/Cmd+J (or the filter button in the response header) opens a filter bar over a complete JSON response. `$.items[?(@.price > 10)].name`, `$..id`, `[0:2]`, `[-1]`, `[*]` and `['a b']` are supported; one match shows its value and can copy its path, several show an array.
- **Examples and diff.** **Save as example** (response header) keeps a response with its request, up to 20 per request and 1 MB each. The Examples tab opens one in the response pane or compares it with the current response; the compare button in the response header compares with the previous response. The Diff tab shows added and removed lines, with a **JSON normalised** switch that ignores key order. Examples are stored with the request, so they go into Git commits and exports (and Postman `response` entries); Set-Cookie and Authorization headers are dropped and token-like values are blanked first.
- **Checks.** A request's Checks tab holds no-code assertions (status, time, a header, a JSONPath value, the body or its size, with equals, contains, less than, exists and their opposites) and "save from response" rows that copy a value into the environment, the collection or the globals. They run in the app, the collection runner and `rustman-cli run`, with or without scripts, show in the Tests tab, and fail the request when one fails. A Postman export writes them as a test script. The JSONPath filter has a button that adds the matched value as a check.
- **Large responses.** Bodies up to 10 MB are kept; past that, the first 10 MB is shown. The viewer pages through the body, and search covers all of it.
- **Network & TLS.** Send HTTP/1.1 only, ignore certificate errors (the status bar shows a **TLS checks off** chip while that is on), or force TLS 1.2 or 1.3. Trust a private certificate authority, send a client certificate for mutual TLS, set a proxy with a skip list, and clear cookies. Settings that can't be loaded are refused with the reason, and the ones in use stay.
- **Timeout.** Settings → General → Request timeout applies to every request; a request's own Settings tab can set its own. The default is 30 s.
- **Auth.** Bearer, Basic, API key (header or query), Cookie, JWT (HS256) and OAuth 2.0 (an access token, or **Get token** for the client credentials and password grants). Digest (the request is sent, and sent again with the answer when the server challenges it with 401) and AWS Signature Version 4 (signed with the time of sending; a file upload is signed only for s3). A request, folder or collection can **inherit** from its parent. Hawk and NTLM are not supported.
- **Bodies.** JSON, Text, GraphQL (query and variables), and forms. A form goes out URL-encoded, or as multipart once a field holds a file; the file gets a Content-Type guessed from its extension. A text body is sent as `text/plain` unless you set a `Content-Type`.
- **Variables.** `{{variable}}` works in the URL, params, headers, auth fields, form fields, the body and WebSocket URLs, from the active environment, then the collection's variables, then the global variables (Environments → Globals). The URL bar shows the expanded URL, names nothing defines, and completes a `{{` as you type it. Every `{{variable}}` in the URL, param and header names and values, auth fields (a masked password too), form fields and the JSON, text and GraphQL body is coloured by whether it is defined. Hover one to see its value and where it comes from, change it in place, or add a missing one to the environment, the collection or globals (as a secret for the last two).
- **Server-Sent Events.** Send a request to a `text/event-stream` endpoint and watch the events arrive, filter or pause them, and stop when you have seen enough. Test scripts then read `pm.response.events`.
- **gRPC.** Read the methods from the server by reflection or from `.proto` files, start from an example message, and see the reply as JSON with its status and trailers. Copy a call as `grpcurl`. When a method streams, send messages one at a time and watch the replies arrive; test scripts then read `pm.response.messages`.
- **MQTT.** Connect to a 3.1.1 or 5 broker, with TLS if it asks for it, subscribe to topics and publish text, JSON or hex.
- **Socket.IO.** Connect to a namespace with an auth payload, listen to the events you name and emit your own, with acknowledgements.
- **WebSocket.** Choose **New WebSocket request**, or type a `ws://` or `wss://` URL and the panel switches to WebSocket mode. Binary frames show as size and hex, and the message list keeps the newest 1,000.
- **Code editor.** Syntax highlighting and line numbers for the request body and the response, with full text selection.
- **Scripting.** Pre-request and test scripts in JavaScript with the Postman `pm.*` API. See [Scripting](#scripting).

### Collection runner

- **Mock servers.** The Mocks panel serves a collection's saved examples, and the rest of its API spec, on `127.0.0.1`, with dynamic values, conditions on the body, a delay and a live list of calls. `rustman-cli mock <SOURCE> --port 4010` does the same in a terminal. Any program on your computer can call a running mock, and with **Allow calls from web pages** on (the default) so can any page open in your browser, so keep real secrets out of examples.
- **Capture.** A proxy on `127.0.0.1` records what other programs on this computer send. Open any call in a tab, replay it, save it to a collection or as an example, or export a selection as HAR. Rules pause calls for editing, send them to another server, answer from a file or a mock, change headers or add a delay. HTTPS is decrypted only for the hosts you choose ([guide](docs/https-capture.md)).
- **Flows.** Draw how a collection's requests follow each other: branches on the response, loops over a list, delays, variables and scripts. Run the flow and look at every step's request, response and variables. Flows are saved with the collection and in its git repository, and `rustman-cli flow <SOURCE> --flow <NAME>` runs one in a terminal or CI.
- **Leak warnings.** A request that would put a secret variable in the URL's query, or send an environment's secret to a host outside its **Secrets go only to** list, waits for "Send anyway". Runs, load tests, WebSocket, Socket.IO and MQTT connections and calls a script makes itself are not checked.
- **Protected environments.** Switch on **Protected** for an environment such as production and give it a color: a band names it while it is active, requests other than GET, HEAD and OPTIONS ask before they are sent, and runs and load tests wait until you tick that you mean it. Calls a script makes itself with `pm.sendRequest`, OAuth token requests, WebSocket, Socket.IO and MQTT connections are not asked about.
- **Run…** in a collection's or folder's menu sends its requests in order, with the chosen environment, an optional delay, stop at first failure and a name filter. Each request shows its status, time and tests, and the selected one its response, console and undefined variables. Stop, run the failed ones again, and save the results as the same JSON `rustman-cli run --json` prints. What scripts set carries over to the next request and is kept after the run unless you turn that off.
- **Data-driven runs.** Pick a CSV (header row, quoted fields) or a JSON array of objects as the data file and the runner sends the requests once per row, each column a variable for that pass that wins over the environment. Scripts read it with `pm.iterationData` and `pm.info.iteration`. The runner lists up to 1000 rows. `rustman-cli run --data rows.csv` has no row limit, and `-n 3` runs only the first three rows (or repeats the run three times without `--data`).

### Import and export

- **cURL import.** Paste a command into the URL bar, or press Ctrl/Cmd+I to import one from the clipboard. "Copy as cURL" from Chrome, Firefox and Edge works in its bash, Windows cmd and PowerShell forms. Anything that can't be imported, such as a `-d @file` body, `-k`, digest auth or a proxy, is listed in a note rather than dropped. HTTPie commands import the same way.
- **cURL export.** Ctrl/Cmd+E copies the request as a cURL command, with `{{variables}}` filled in, or kept as written with **Keep {{variables}}**.
- **Code generation.** Ctrl/Cmd+Shift+E opens Generate code: the same request as JavaScript (fetch, axios), Python (requests), Go (net/http), Rust (reqwest), Java (HttpClient), C# (HttpClient), PHP (cURL) or cURL. Auth, form and multipart bodies, and **Keep {{variables}}** work in every language.
- **Postman.** Import v2.0 and v2.1 collections with their folders, auth (inherited auth too), text and XML bodies, URL-encoded and form-data bodies with file fields, disabled rows, descriptions, URL path variables, collection variables, and collection, folder and request scripts. Postman environment files import and export. Export a collection as Postman v2.1, or as Rustman JSON, which imports back without loss. **Include secrets** in the export dialog is off by default: passwords, tokens, API keys, cookies and credential headers are left out of the file, and `{{variables}}` are always kept.
- **OpenAPI.** Import a JSON or YAML spec from the file picker.
- **HAR.** Import the calls a browser recorded, and export history or a collection run. Secrets are masked in exports unless you ask for them.
- Import errors and warnings name the item at fault. Importing a collection you already have asks whether to replace it, skip it or import a copy.

### Collections, history and Git

- **Collections.** Folders, drag and drop, and Duplicate from a request's menu. Ctrl/Cmd+S saves a tab to its collection; a new tab asks where. Deleting a collection or folder asks first; deleting a request or an environment shows an Undo toast for 8 seconds. If the database can't be written, the status bar says so and the tab stays marked unsaved.
- **History.** Each entry records the request as it was sent, and opens as a new draft. Credentials are masked in it and taken from the saved request when it is opened; **Settings > Security** can turn that off.
- **Git for collections.** The Source Control panel commits collections as JSON files, shows the log and the working diff, restores any commit, makes and switches branches, and handles several repos. Clone, fetch, pull and push go through your system git, so they use the SSH keys and logins you already have.
  - Tokens, passwords, API keys and cookies are stripped from the files Rustman commits and kept in the local database. A pull, branch switch or restore keeps your local values.
  - Commits use the name and email `git commit` would use in that repo, unless you set both in Settings → Git. Rustman never changes your git config.
  - Switching branches with uncommitted changes asks you to commit or discard them first. After a pull, branch switch or restore, tabs without edits update in place, and edited tabs offer **Reload** or **Keep mine**.
  - Opening a folder that isn't a repo asks before running `git init`.

### Keyboard

Ctrl on Linux and Windows, Cmd on macOS. Settings → Shortcuts has the same list.

| Action | Keys |
|---|---|
| Send request | Ctrl/Cmd+Enter |
| New tab, close tab | Ctrl/Cmd+T, Ctrl/Cmd+W |
| Save request | Ctrl/Cmd+S |
| Command palette | Ctrl/Cmd+K |
| Focus the URL | Ctrl/Cmd+L |
| Find in the response (with the response focused) | Ctrl/Cmd+F |
| Filter a JSON response with JSONPath | Ctrl/Cmd+J |
| Copy as cURL | Ctrl/Cmd+E |
| Generate code | Ctrl/Cmd+Shift+E |
| Import cURL from the clipboard | Ctrl/Cmd+I |
| Next or previous tab | Ctrl/Cmd+Tab and Ctrl/Cmd+Shift+Tab, or Ctrl/Cmd+PageDown and PageUp |
| Go to tab 1–9 | Alt+1 to Alt+9 |
| Zoom in, out, reset | Ctrl/Cmd+=, Ctrl/Cmd+-, Ctrl/Cmd+0 |

## Scripting

![Rustman Scripting](docs/rustman-scripting.png)

Pre-request and test scripts are JavaScript with the Postman `pm.*` API, run by [boa](https://github.com/boa-dev/boa), a pure Rust engine, so a script from a Postman collection runs unchanged and offline. A test script's assertions land in the response's **Tests** tab, with a selectable **Console** for `console.log` and friends. Scripts run in order: **global scripts** (Settings → General), then the collection's, then each folder's from the outermost in, then the request's own. They run off the UI thread, with a loop limit and a 15 second deadline, and have no file or network access.

```js
pm.test("no stack trace leaked", () => pm.expect(pm.response.text()).to.not.include("panicked at"));
pm.test("user is an admin", () => pm.expect(pm.response.json().roles).to.include("admin"));
pm.environment.set("token", pm.response.json().token);
```

A pre-request script's `pm.environment.set` applies to the request it runs for, so a `{{token}}` it sets is the one that is sent. `pm.collectionVariables`, `pm.variables`, `pm.request` and `pm.response` work as in Postman, and `require('crypto-js')` (hashes, HMACs and encoders) and `require('uuid')` are built in. Not available: `pm.sendRequest` (it would be a network call the user didn't enter), `setNextRequest`, lodash, moment and the other libraries Postman bundles, and the CryptoJS ciphers. The full list is in [docs/plan/offline-postman.md](docs/plan/offline-postman.md).

## Command line

`rustman-cli run` sends every request in a collection, in the order the app lists them, and prints one line per request. It is meant for scripts and CI.

```sh
cargo build --release -p rustman-cli
target/release/rustman-cli run api.postman_collection.json --var base_url=https://staging.example.com
```

```
200       12 ms     1.5 KB  GET List items
                             failed: has id

1 request, 1 failed
```

- `SOURCE` is a collection file (Rustman or Postman), or the name or id of a collection saved in the app.
- `--env <NAME>` fills in `{{variables}}` from a saved environment, and `--var KEY=VALUE` sets one on top; repeat it as needed.
- `--allow-protected` is needed when the `--env` environment is marked protected in the app; without it nothing is sent and the exit status is 2.
- `--request <NAME>` sends only the requests with that name or id.
- Pre-request and test scripts run, plus the app's global scripts for a saved collection. What one request's scripts set, the next one reads. `--no-scripts` turns them off.
- `--json` prints the results as JSON. `--timeout <MS>` (default 30000), `--insecure` and `--data-dir <DIR>` cover the rest; `rustman-cli --help` lists everything.
- A request fails when no response came back, its status is 400 or more, or a test failed. The exit status is 0 when nothing failed, 1 when a request failed, and 2 when nothing could be run.

The CLI isn't in the release archives yet; build it from source as above.

## What works and what does not

A few things are still missing.

- **Variable substitution is a single pass.** A `{{variable}}` is replaced once, in the order environment, collection, globals, so a variable whose value contains another `{{variable}}` is not expanded again. A name nothing defines goes out as written, and the app warns about it.
- **Git commits are manual.** Nothing commits on save. Merge conflicts aren't resolved in the app: resolve them with git, and Rustman reads the result back.
- **Query params are not treated as secrets.** Git commits and exports blank auth fields, cookies and credential headers, but a key typed into a query param stays in the file.
- **The CLI doesn't save what scripts change.** `pm.environment.set` in a `rustman-cli` run lasts for that run only.

## Download

Grab the latest build from the [releases page](https://github.com/softcafeltd/rustman/releases/latest).

| Platform | File |
|---|---|
| macOS (Apple Silicon + Intel) | `Rustman-macos-universal.dmg` |
| Windows x86_64 | `rustman-windows-x86_64.zip` |
| Linux x86_64 | `rustman-linux-x86_64.tar.gz` |

Each release lists the SHA-256 hash of every file in its notes, so you can check your download. Releases marked **Pre-release** are automatic builds of the latest `master`; the one marked **Latest** is the current stable version.

Until signed builds ship, Windows may show "Unknown publisher" and macOS may refuse to open the app the first time: on macOS, right-click Rustman and choose **Open**.

The Linux archive holds the binary, its icon and desktop entry, and `install-desktop-entry.sh`, which installs the last two for your user so the app shows its own icon. The binary has no WebKitGTK, GTK or PDF runtime dependency. HTML responses show as readable text, and PDFs as a binary-response summary.

## Build from source

You need:

- [Rust](https://www.rust-lang.org/tools/install) 1.88 or newer. Rustman uses edition 2024 and let chains, and some dependencies need 1.88. The latest stable Rust works.
- A C compiler and CMake. git2 builds vendored libgit2 and OpenSSL, and rusqlite bundles SQLite, all from source.
- On Linux, the system libraries listed below.

The editor fork is vendored in `vendor/` and the script engine comes from crates.io, so there is nothing extra to clone.

```sh
git clone https://github.com/softcafeltd/rustman
cd rustman
cargo build --release
```

The app ends up at `target/release/rustman`. `cargo build --release -p rustman-cli` builds the command line runner at `target/release/rustman-cli`. The longer guide is [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

`cargo build --release --no-default-features` leaves the JavaScript engine out (the `js-scripts` feature): scripts still import and export, but one with code fails with a message saying the build has no engine. It also leaves out MQTT (the `mqtt` feature) and gRPC (the `grpc` feature).

### Linux system dependencies

```sh
sudo apt-get install -y \
  libxkbcommon-dev libxkbcommon-x11-dev libxi-dev libx11-dev \
  libxcb1-dev libxcb-xkb-dev libdbus-1-dev \
  pkg-config cmake build-essential
```

macOS needs the Xcode command line tools and Windows the MSVC build tools, plus CMake on both.

### Development

```sh
cargo run
cargo test --workspace
```

## Tech stack

- **GUI.** [iced](https://github.com/iced-rs/iced) 0.14, drawn with wgpu.
- **HTTP.** reqwest with rustls.
- **WebSocket.** tokio-tungstenite.
- **Storage.** rusqlite with bundled SQLite, the source of truth for your data.
- **Collection version control.** git2 (vendored libgit2 and OpenSSL) for local commits, and your system git for remotes.
- **Code editor and highlighting.** [iced-code-editor](https://github.com/LuDog71FR/iced-code-editor) by LuDog71, vendored in `vendor/` with local patches and backed by syntect.
- **Scripting.** JavaScript on [boa](https://github.com/boa-dev/boa), with the `pm.*` API in a small prelude.

## Documentation

- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): building, the workspace crates, the app's architecture, persistence and testing.
- [docs/plan/offline-postman.md](docs/plan/offline-postman.md): the plan and status of the offline, Postman-compatible work, including which `pm.*` APIs are supported.
- [docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md): the network and data-collection audit.
- [ROADMAP.md](ROADMAP.md): what we are building next.
- [CHANGELOG.md](CHANGELOG.md): what changed in each release.

## Contributing

Contributions are welcome, from bug reports to code. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: new features start with an issue, every commit is signed off under the Developer Certificate of Origin, and every fix comes with a test. Pull requests made with AI tools are welcome and are held to the same bar as any other. Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md). How decisions are made is described in [GOVERNANCE.md](GOVERNANCE.md).

Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md). Ask questions and share ideas in [Discussions](https://github.com/softcafeltd/rustman/discussions).

## Thanks

Rustman exists because of the work it builds on.

- **[rust-man-org/rustman](https://github.com/rust-man-org/rustman)** by **Animesh Chaudhri** and contributors is the project this one was forked from. Its history is kept in this repository and its copyright is kept in [LICENSE](LICENSE).
- **[iced-code-editor](https://github.com/LuDog71FR/iced-code-editor)** by **LuDog71** is the editor behind the request body and the response viewer.

Rustman also stands on [iced](https://github.com/iced-rs/iced), [reqwest](https://github.com/seanmonstar/reqwest), [tokio](https://github.com/tokio-rs/tokio), [boa](https://github.com/boa-dev/boa), [syntect](https://github.com/trishume/syntect), [rusqlite](https://github.com/rusqlite/rusqlite) and [git2-rs](https://github.com/rust-lang/git2-rs). [NOTICE.md](NOTICE.md) lists the bundled third-party material and its licenses.

## License

MIT. Copyright (c) 2026 Animesh Chaudhri and SoftCafe IT Solution Ltd. See [LICENSE](LICENSE).

"Postman" is a trademark of Postman, Inc. Rustman is an independent project and is not affiliated with or endorsed by Postman, Inc.
