use crate::services::http::HttpResult;
use rustman_core::domain::grpc::GrpcSource;
use rustman_core::domain::mqtt::{MqttVersion, PayloadFormat, Qos};
use rustman_core::domain::protocol::Protocol;
use rustman_http::grpc::GrpcMethod;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum Message {
    Sidebar(SidebarMsg),
    Request(RequestMsg),
    Response(ResponseMsg),
    WebSocket(WsMsg),
    Log(LogMsg),
    Live(LiveMsg),
    Grpc(GrpcMsg),
    Palette(PaletteMsg),
    SaveDialog(SaveDialogMsg),
    Git(GitMsg),
    Import(ImportMsg),
    App(AppMsg),
    Settings(SettingsMsg),
    Cookies(CookiesMsg),
    Runner(RunnerMsg),
    Load(LoadMsg),
    Mocks(MocksMsg),
    Capture(CaptureMsg),
    Flows(FlowMsg),
    Find(FindMsg),
    Env(EnvMsg),
    Protection(ProtectionMsg),
    VarCard(VarCardMsg),
    Layout(LayoutMsg),
    Window(WindowMsg),
    /// Keyboard modifiers changed. Tracked so a Shift+click in a plain
    /// `text_editor` (URL bar, bulk editors, global scripts) can extend the
    /// selection — iced's editor reports clicks without modifiers.
    ModifiersChanged(iced::keyboard::Modifiers),
}

// ── Sidebar ───────────────────────────────────────────────────────────────────

/// The header's "New folder" dialog.
#[derive(Debug, Clone)]
pub enum FolderDialogMsg {
    Opened,
    NameChanged(String),
    /// A collection or folder id.
    ParentSelected(String),
    NewCollectionToggled,
    NewCollectionNameChanged(String),
    Confirmed,
    Closed,
}

#[derive(Debug, Clone)]
pub enum VariablesDialogMsg {
    Opened(String),
    GlobalsOpened,
    Toggled(String),
    KeyChanged(String, String),
    ValueChanged(String, String),
    /// This machine's own value; empty means use the initial one.
    CurrentChanged(String, String),
    KindToggled(String),
    Removed(String),
    Appended(KvField, String),
    Saved,
    Closed,
}

/// What a run's scripts left behind, to keep when it ends.
#[derive(Debug, Clone)]
pub struct RunChanges {
    pub env: crate::domain::environment::AppEnvironment,
    pub globals: Vec<crate::domain::variable::Variable>,
    /// The run's collection's variables, when a request of it ran.
    pub collection_vars: Option<Vec<crate::domain::variable::Variable>>,
    /// Why the run ended early on a script's word, or the guard's.
    pub note: Option<String>,
    /// What a recording run took.
    pub recorded: Vec<rustman_core::baseline::Snapshot>,
}

#[derive(Debug, Clone)]
pub enum VarCardMsg {
    Opened { field: String, name: String },
    Closed,
    DraftChanged(String),
    TargetChosen(crate::state::var_card::VarTarget),
    SecretToggled,
    RevealToggled,
    Saved,
    EditAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    Json,
    Junit,
    Html,
    Har,
}

impl ReportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "run.json",
            Self::Junit => "xml",
            Self::Html => "html",
            Self::Har => "har",
        }
    }

    pub fn filter_name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Junit => "JUnit XML",
            Self::Html => "HTML",
            Self::Har => "HAR",
        }
    }
}

#[derive(Debug, Clone)]
pub enum RunnerMsg {
    /// Open the runner on a collection or a folder.
    Opened(crate::state::sidebar::AuthTarget),
    OpenedSelected(Vec<String>),
    Closed,
    Started,
    FailedRerun,
    Stopped,
    /// A script jumped back to the request at `index`: it runs again on a
    /// row of its own, appended to the list.
    Repeated {
        generation: u64,
        index: usize,
    },
    StepStarted {
        generation: u64,
        index: usize,
    },
    StepDone {
        generation: u64,
        index: usize,
        result: Box<crate::state::runner::RunResult>,
    },
    Finished {
        generation: u64,
        changes: Box<RunChanges>,
    },
    Selected(usize),
    PastRunsLoaded {
        collection_id: String,
        runs: Result<Vec<rustman_core::past_run::RunHeader>, String>,
    },
    /// A saved run's id, to show in the list.
    PastRunOpened(String),
    PastRunLoaded(Result<Option<Box<rustman_core::past_run::StoredRun>>, String>),
    DelayChanged(String),
    StopOnFailureToggled,
    KeepChangesToggled,
    FilterChanged(String),
    /// An environment id; empty runs without one.
    ProtectionAcknowledged,
    EnvironmentChosen(String),
    ExportRequested(ReportFormat),
    Exported(Result<String, String>),
    DataPick,
    DataLoaded(Result<crate::state::runner::DataFile, String>),
    DataCleared,
    BaselineChosen(rustman_core::batch::BaselineMode),
    BaselineAccepted(usize),
    IgnorePathsChanged(String),
    IgnoreHeadersChanged(String),
    CompareHeadersToggled,
}

#[derive(Debug, Clone)]
pub enum ProtectionMsg {
    Confirmed,
    Cancelled,
    SnoozeToggled,
    AskAgain(String),
}

#[derive(Debug, Clone)]
pub enum EnvMsg {
    CompareOpened,
    CompareOpenedFor(String),
    CompareClosed,
    LeftChosen(String),
    RightChosen(String),
    CompareAcknowledged,
    CompareRun,
    CompareDone {
        tab_id: String,
        left: (String, String),
        right: (String, String),
    },
    MatrixOpened,
    MatrixClosed,
    CellEdited {
        env_id: String,
        name: String,
        value: String,
    },
}

#[derive(Debug, Clone)]
pub enum FindMsg {
    Opened,
    Closed,
    PatternChanged(String),
    ReplacementChanged(String),
    RegexToggled,
    CaseToggled,
    WordToggled,
    ScopeChosen(Option<String>),
    HitToggled(usize),
    AllToggled(bool),
    ReplaceSelected,
    UndoReplace,
}

/// The list of a live connection's messages in the tab in front.
#[derive(Debug, Clone)]
pub enum LogMsg {
    FilterEdited(String),
    Paused(bool),
    RowPressed(u64),
    DetailClosed,
    DetailEdited(iced::widget::text_editor::Action),
    Copied,
    Scrolled { offset: f32, is_at_end: bool },
}

/// What a connection that stays open brought.
#[derive(Debug, Clone)]
pub enum LiveEvent {
    Opened(crate::state::live::LiveHandle),
    Failed(String),
    Received(crate::state::message_log::LogEntry),
    /// An answer to what was sent, or a note; shown whatever is listened to.
    Answered(crate::state::message_log::LogEntry),
    /// Over, with the reason when nobody asked for it.
    Closed(Option<String>),
}

#[derive(Debug, Clone)]
pub enum LiveMsg {
    Connected,
    Disconnected,
    Happened {
        tab_id: String,
        session: u64,
        event: LiveEvent,
    },
    SocketIo(SocketIoEdit),
    Mqtt(MqttEdit),
}

#[derive(Debug, Clone)]
pub enum GrpcMsg {
    SourceSelected(GrpcSource),
    PickFiles,
    FilesPicked(Vec<String>),
    FileRemoved(usize),
    PickImportPath,
    ImportPathPicked(String),
    ImportPathRemoved(usize),
    MethodTyped(String),
    MethodPicked(String),
    FillExample,
    /// Sends the typed message on the open call.
    SendMessage,
    EndStream,
    Load,
    Loaded {
        tab_id: String,
        generation: u64,
        methods: Result<Vec<GrpcMethod>, String>,
    },
}

#[derive(Debug, Clone)]
pub enum MqttEdit {
    VersionSelected(MqttVersion),
    ClientId(String),
    Username(String),
    Password(String),
    CleanSession(bool),
    KeepAlive(String),
    WillToggled(bool),
    Will(MessageEdit),
    SubscriptionAdded,
    SubscriptionRemoved(usize),
    SubscriptionFilter(usize, String),
    SubscriptionQos(usize, Qos),
    SubscriptionToggled(usize),
    SubscriptionSubmitted(usize),
    Publish(MessageEdit),
    Published,
}

#[derive(Debug, Clone)]
pub enum MessageEdit {
    Topic(String),
    Payload(iced::widget::text_editor::Action),
    FormatSelected(PayloadFormat),
    QosSelected(Qos),
    Retain(bool),
}

#[derive(Debug, Clone)]
pub enum SocketIoEdit {
    Namespace(String),
    Listen(String),
    Auth(iced::widget::text_editor::Action),
    EventName(String),
    Args(iced::widget::text_editor::Action),
    WantsAck(bool),
    Emitted,
}

#[derive(Debug, Clone)]
pub enum LoadMsg {
    Opened(crate::state::sidebar::AuthTarget),
    OpenedRequest(String),
    OpenedCurrentTab,
    Closed,
    Started,
    Stopped,
    ProfileChosen(crate::state::load::ProfileKind),
    UsersChanged(String),
    DurationChanged(String),
    StagesChanged(String),
    RateChanged(String),
    MaxUsersChanged(String),
    ThinkChanged(String),
    ScriptsToggled,
    ProtectionAcknowledged,
    EnvironmentChosen(String),
    ThresholdsChanged(String),
    Event {
        generation: u64,
        event: rustman_core::load::LoadEvent,
    },
    PastRunsLoaded {
        collection_id: String,
        runs: Result<Vec<rustman_core::load::StoredLoadRun>, String>,
    },
    PastRunOpened(String),
    PastRunLoaded(Result<Option<Box<rustman_core::load::StoredLoadRun>>, String>),
    CompareChosen(String),
    CompareCleared,
    ExportRequested(ReportFormat),
    Exported(Result<String, String>),
}

/// The capture view. Ids are the captures' unless named otherwise.
#[derive(Debug, Clone)]
pub enum CaptureMsg {
    Toggled,
    Closed,
    Started,
    Stopped,
    AuthorityLoaded {
        result: Result<Option<std::sync::Arc<rustman_serve::CertificateAuthority>>, String>,
        then_start: bool,
    },
    Events {
        generation: u64,
        events: Vec<rustman_serve::ProxyEvent>,
    },
    FieldEdited(crate::state::capture::CaptureField, String),
    HostsToggled,
    /// Adds a host to the ones to decrypt.
    HostDecrypted(String),
    /// Tries hosts again whose clients refused the certificate.
    RefusedRetried,
    SearchEdited(String),
    KindSelected(rustman_core::capture::CaptureKind),
    Scrolled {
        offset: f32,
        is_at_end: bool,
    },
    RowPressed(u64),
    DetailClosed,
    DetailReady(Box<crate::state::capture::ReadableCapture>),
    SideSelected(crate::state::capture::Side),
    CredentialsToggled,
    BodyCopied,
    Used(u64, crate::state::capture::CaptureUse),
    /// A capture as recorded and with its bodies decoded.
    Decoded {
        raw: std::sync::Arc<rustman_core::capture::Capture>,
        readable: std::sync::Arc<rustman_core::capture::Capture>,
        purpose: crate::state::capture::CaptureUse,
    },
    ExamplesListed(u64),
    ProxySettingsListed,
    MenuClosed,
    ProxySettingsCopied(crate::state::capture::Shell),
    ExportAsked,
    Cleared,
    Rules(RulesMsg),
    Paused(PausedMsg),
}

/// The flow editor.
#[derive(Debug, Clone)]
pub enum FlowMsg {
    Closed,
    /// From a field back to the canvas, then nothing selected, then closed.
    Escaped,
    /// Something other than the canvas was pressed.
    CanvasLeft,
    NodeSelected(Option<rustman_core::flow::NodeId>),
    ProblemPressed(Option<rustman_core::flow::NodeId>),
    /// Looks at a step of the run, by its number.
    StepShown(usize),
    SelectionMoved {
        backwards: bool,
    },
    InspectorOpened,
    /// The response body of the selected node.
    BodyCopied,
    CanvasResized(iced::Size),
    View(ViewChange),
    Undone,
    Redone,
    Edited(FlowEdit),
    ScriptEdited(iced::widget::text_editor::Action),
    Run(FlowRunMsg),
}

#[derive(Debug, Clone, Copy)]
pub enum ViewChange {
    To(crate::state::flows::Viewport),
    ZoomedIn,
    ZoomedOut,
    Fitted,
}

#[derive(Debug, Clone)]
pub enum FlowEdit {
    Named(String),
    NodeAdded(crate::state::flows::NodeChoice),
    /// A request of the tree let go over the canvas, at a point of the flow.
    RequestDropped {
        request_id: String,
        at: iced::Point,
    },
    NodeMoved {
        node: rustman_core::flow::NodeId,
        to: iced::Point,
    },
    /// Moves the selected node by grid steps, five of them when `far`.
    Nudged {
        right: i8,
        down: i8,
        far: bool,
    },
    NodeDeleted,
    /// Leads a port to a node, or nowhere.
    Connected {
        from: rustman_core::flow::NodeId,
        port: rustman_core::flow::Port,
        to: Option<rustman_core::flow::NodeId>,
    },
    /// Starts the flow at the selected node.
    StartChosen,
    Node(NodeEdit),
}

/// An edit of the selected node.
#[derive(Debug, Clone)]
pub enum NodeEdit {
    Named(String),
    RequestChosen { id: String, name: String },
    Check(CheckEdit),
    Delayed(String),
    AssignmentAdded,
    AssignmentRemoved(usize),
    Assignment(usize, AssignmentEdit),
    VariableNamed(String),
    PathChanged(String),
    ItemNamed(String),
}

#[derive(Debug, Clone)]
pub enum AssignmentEdit {
    Scope(rustman_core::checks::VariableScope),
    Name(String),
    Value(String),
}

#[derive(Debug, Clone)]
pub enum FlowRunMsg {
    /// An environment id; empty runs without one.
    EnvironmentChosen(String),
    ProtectionAcknowledged,
    KeepChangesToggled,
    Started,
    Stopped,
    Events {
        generation: u64,
        events: Vec<crate::state::flows::RunEvent>,
    },
    Finished {
        generation: u64,
        changes: Box<RunChanges>,
    },
}

/// What the capture proxy changes in calls.
#[derive(Debug, Clone)]
pub enum RulesMsg {
    Toggled,
    Added,
    /// Starts a rule for calls like a capture.
    AddedFor(u64),
    Edited(String),
    FormClosed,
    Saved,
    KindSelected(crate::state::capture::rules::ActionKind),
    FieldEdited(crate::state::capture::rules::RuleField, String),
    FilePicked,
    FileChosen(String),
    MockSelected(String),
    SideSelected(rustman_core::capture::MessageSide),
    PauseToggled(rustman_core::capture::MessageSide),
    EnabledToggled(String),
    MovedUp(String),
    Deleted(String),
}

/// The call that waits at a breakpoint.
#[derive(Debug, Clone)]
pub enum PausedMsg {
    MethodEdited(String),
    UrlEdited(String),
    StatusEdited(String),
    HeadersEdited(iced::widget::text_editor::Action),
    BodyEdited(iced::widget::text_editor::Action),
    Continued,
    Aborted,
}

/// The Mocks panel. Ids are collection ids unless named otherwise.
#[derive(Debug, Clone)]
pub enum MocksMsg {
    SettingsToggled(String),
    Started(String),
    Stopped(String),
    AutoStartToggled(String),
    CorsToggled(String),
    SpecToggled(String),
    ValidationToggled(String),
    FieldEdited(crate::state::mocks::MockField, String),
    MatcherToggled {
        collection_id: String,
        request_id: String,
        kind: crate::state::mocks::MatcherKind,
        name: String,
    },
    BaseUrlCopied(String),
    BaseUrlSaved {
        collection_id: String,
        env_id: String,
    },
    /// Opens the request with this id.
    HitOpened(String),
    /// Makes a request from the call with this number.
    RequestFromHit(u64),
    HitsCleared,
    Event {
        collection_id: String,
        generation: u64,
        event: rustman_serve::ServeEvent,
    },
}

#[derive(Debug, Clone)]
pub enum ScriptsDialogMsg {
    Opened(crate::state::sidebar::AuthTarget),
    PreRequestEdited(iced::widget::text_editor::Action),
    TestEdited(iced::widget::text_editor::Action),
    Saved,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpOrigin {
    RequestTab,
    ScriptsDialog,
}

#[derive(Debug, Clone)]
pub enum ScriptHelpMsg {
    Opened(HelpOrigin),
    Insert { snippet: usize, post_response: bool },
    Closed,
}

#[derive(Debug, Clone)]
pub enum AuthDialogMsg {
    Opened(crate::state::sidebar::AuthTarget),
    TypeChanged(String),
    Edited(crate::domain::model::AuthField, String),
    ApiKeyLocationChanged(String),
    GrantChanged(String),
    FetchToken,
    TokenFetched {
        generation: u64,
        result: Result<String, String>,
    },
    Saved,
    Closed,
}

#[derive(Debug, Clone)]
pub enum SidebarMsg {
    PanelSelected(SidebarPanel),
    /// Open the saved request with this id in a tab.
    RequestOpened(String),
    NewCollection,
    NewRequestIn {
        parent_id: String,
        parent_is_collection: bool,
        protocol: Protocol,
    },
    NewGroupIn {
        parent_id: String,
        parent_is_collection: bool,
    },
    /// Ask before deleting a collection or folder and everything in it.
    DeleteAsked(crate::state::sidebar::DeleteTarget),
    DeleteConfirmed,
    DeleteCancelled,
    /// Deleted at once; the toast offers an undo.
    DeleteRequest {
        id: String,
        collection_id: String,
    },
    UndoDelete,
    /// The undo toast of deletion number `.0` timed out.
    UndoExpired(u64),
    CloneRequest {
        id: String,
        collection_id: String,
    },
    DuplicateCollection(String),
    DuplicateFolder(String),
    /// Adds a flow to the collection with this id and opens it.
    NewFlowIn(String),
    DuplicateFlow(String),
    /// Deleted at once; the toast offers an undo.
    DeleteFlow(String),
    RenameStarted(crate::state::sidebar::RenameTarget),
    /// The open rename field's text changed; applied immediately.
    RenameEdited(String),
    RenameFinished,
    /// Escape: restore the name an open rename started from, and close an
    /// open row menu.
    CancelRename,
    /// Left button went down on a row. A release with no real movement is a
    /// click; travel past the threshold makes it a drag.
    ItemPressed(String),
    ItemDragStarted(String),
    /// During an active drag, the pointer is over `id` in drop slot `position`.
    ItemDragHover {
        id: String,
        position: crate::state::sidebar::DropPosition,
    },
    ItemDragLeave(String),
    /// The pressed row saw the left button go up, wherever the pointer was.
    ItemDragEnd,
    /// Backstop from a global listener for a release (`pressed: false`) or a
    /// new press the pressed row never saw. Only touches an active drag.
    ItemDragStray {
        pressed: bool,
    },
    /// Escape or window focus loss mid-gesture: abandon it, no click.
    ItemDragCancel,
    /// Toggle the action menu of the tree row with this id.
    ContextMenuOpened(String),
    ContextMenuClosed,
    /// Open the history entry with this id in a tab.
    HistoryEntryOpened(String),
    /// The entry `HistoryEntryOpened` asked for; `None` when it was deleted meanwhile.
    HistoryRequestLoaded(Result<Option<crate::domain::history::HistoryEntry>, String>),
    ClearHistory,
    HistoryFilterChanged(String),
    /// The Collections panel's filter, as typed; empty clears it.
    TreeFilterChanged(String),
    HistoryEntryDeleted(String),
    /// Open the entry as a tab, then ask where to save it.
    HistoryEntrySaveAsked(String),
    FolderDialog(FolderDialogMsg),
    VariablesDialog(VariablesDialogMsg),
    AuthDialog(AuthDialogMsg),
    ScriptsDialog(ScriptsDialogMsg),
    ScriptHelp(ScriptHelpMsg),
    EnvironmentSelected(String),
    EnvironmentCreated,
    EnvironmentDeleted(String),
    EnvironmentToggleEdit(String),
    EnvironmentVarAdded(String),
    EnvironmentVarKeyChanged(String, usize, String),
    EnvironmentVarValueChanged(String, usize, String),
    EnvironmentVarRemoved(String, usize),
    EnvironmentVarEnabledToggled(String, usize),
    EnvironmentVarSecretToggled(String, usize),
    EnvironmentVarRevealToggled(String, usize),
    EnvironmentDuplicated(String),
    EnvironmentProtectedToggled(String),
    EnvironmentColorChosen(String, Option<String>),
    EnvironmentAllowedHostsChanged(String, String),
    ToggleCollapsed,
    Bulk(BulkMsg),
}

#[derive(Debug, Clone)]
pub enum BulkMsg {
    Cleared,
    Delete,
    Duplicate,
    MoveTo {
        parent_id: String,
        parent_is_collection: bool,
    },
    HeaderNameChanged(String),
    HeaderValueChanged(String),
    SetHeader,
    RemoveHeader,
    InheritAuth,
    Run,
    Export,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarPanel {
    Collections,
    History,
    Environments,
    Mocks,
    Git,
}

// ── Request ───────────────────────────────────────────────────────────────────

/// What a mock reads from an example, as typed in the Examples tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExampleMockField {
    BodyPath,
    BodyValue,
    Status,
}

/// A file read for a form upload.
#[derive(Debug, Clone)]
pub struct PickedFile {
    pub name: String,
    pub base64: String,
}

impl PickedFile {
    /// Size of the file itself, not of its base64 text.
    pub fn size(&self) -> usize {
        let padding = self.base64.bytes().rev().take_while(|&b| b == b'=').count();
        self.base64.len() / 4 * 3 - padding
    }
}

#[derive(Debug, Clone)]
pub enum RequestMsg {
    UrlChanged(String),
    /// Actions from the URL bar editor. The bar performs nothing itself —
    /// the handler decides per action (see `handle`), which is what lets
    /// huge pastes route to import without ever entering the widget.
    UrlEdited(iced::widget::text_editor::Action),
    MethodChanged(crate::domain::request::HttpMethod),
    TabSelected(RequestTab),
    // Headers
    // Header and param rows go by id: an index from the last frame points
    // at another row once one before it is removed.
    HeaderToggled(String),
    HeaderKeyChanged(String, String),
    HeaderValueChanged(String, String),
    HeaderDescriptionChanged(String, String),
    HeaderAdded,
    HeaderRemoved(String),
    /// Typing into the headers table's placeholder row adds a row.
    HeaderAppended(KvField, String),
    HeadersBulkToggle,
    HeadersBulkEdited(iced::widget::text_editor::Action),
    // Params
    ParamToggled(String),
    ParamKeyChanged(String, String),
    ParamValueChanged(String, String),
    ParamDescriptionChanged(String, String),
    ParamAdded,
    ParamRemoved(String),
    /// Typing into the params table's placeholder row adds a row.
    ParamAppended(KvField, String),
    ParamsBulkToggle,
    ParamsBulkEdited(iced::widget::text_editor::Action),
    // Path variables: rows follow the `:name` segments of the URL, so there
    // is no add or remove.
    PathVariableToggled(String),
    PathVariableValueChanged(String, String),
    PathVariableDescriptionChanged(String, String),
    /// A cell the user cannot edit.
    Noop,
    // Body
    BodyTypeChanged(crate::domain::request::BodyType),
    BodyEdited(iced_code_editor::Message),
    GraphQLVariablesEdited(iced_code_editor::Message),
    FormFieldAdded,
    FormFieldRemoved(usize),
    FormFieldKeyChanged(usize, String),
    FormFieldValueChanged(usize, String),
    /// Toggle the expanded (paged) editor for a big form value.
    FormValueExpandToggled(usize),
    FormValuePagePrev(usize),
    FormValuePageNext(usize),
    /// Editor events from an expanded form editor. Content edits write back
    /// into the field value at once (see `FormValueEditor::update_editor`).
    FormValueEdited(usize, iced_code_editor::Message),
    /// Copy a form field's full value to the clipboard.
    FormValueCopy(usize),
    /// URL-bar input too large to be a URL and not a recognized command.
    /// Dropped (the old URL is kept) so megabytes can never sit in the
    /// single-line input and freeze its per-grapheme layout every frame.
    /// Carries the rejected byte length for the status message.
    OversizedUrlRejected(usize),
    // Auth
    AuthTypeChanged(String),
    BearerTokenChanged(String),
    BasicUserChanged(String),
    BasicPassChanged(String),
    ApiKeyNameChanged(String),
    ApiKeyValueChanged(String),
    ApiKeyLocationChanged(String),
    CookieStringChanged(String),
    ToggleBasicPassVisibility,
    ExampleRename {
        id: String,
        name: String,
    },
    ExampleMockEdited {
        id: String,
        field: ExampleMockField,
        text: String,
    },
    ExampleDelete(String),
    ExampleOpen(String),
    // JWT auth
    JwtSecretChanged(String),
    JwtSubjectChanged(String),
    JwtAlgoChanged(String),
    // OAuth 2.0 auth
    OAuth2Edited(crate::domain::oauth2::OAuth2Field, String),
    AuthEdited(crate::domain::model::AuthField, String),
    OAuth2GrantChanged(String),
    FetchOAuth2Token,
    // Form file upload
    FormFieldTypeToggled(usize),
    FormFieldPickFile(usize), // open file dialog for row index
    BinaryPickFile,
    /// A file read for form field `field_id` of tab `tab_id`, or why it
    /// couldn't be.
    FormFieldFilePicked {
        tab_id: String,
        field_id: String,
        /// The path a pasted command named the file by; `None` when it was
        /// picked in the file dialog.
        pasted_path: Option<String>,
        file: Result<PickedFile, String>,
    },
    // Scripts
    PreRequestScriptEdited(iced_code_editor::Message),
    TestScriptEdited(iced_code_editor::Message),
    // WebSocket
    WsConnect,
    WsDisconnect,
    WsMessageChanged(String),
    WsSend,
    // Tabs
    NewTab,
    NewTabFor(Protocol),
    /// By tab id: an index would point at another tab once an earlier
    /// close lands.
    CloseTab(String),
    CloseCurrentTab,
    /// Close every tab but this one; `None` keeps the active tab.
    CloseOtherTabs(Option<String>),
    CloseTabsToRight(String),
    CloseAllTabs,
    /// Open an unsaved copy of this tab's draft next to it.
    DuplicateTab(String),
    ConfirmCloseTab,
    CancelCloseTab,
    SwitchTab(usize),
    // Actions
    Send,
    Abort,
    UnresolvedNoticeDismissed,
    LeakAccepted,
    LeakDismissed,
    /// The request's own timeout field, as typed.
    TimeoutChanged(String),
    FollowRedirectsToggled(bool),
    RetryEdited(RetryEdit),
    CheckAdd,
    CheckEdit(String, CheckEdit),
    ExtractAdd,
    ExtractEdit(String, ExtractEdit),
    /// A `{{name}}` completion was picked for the field being typed in.
    CompletionChosen(String),
    CompletionDismissed,
    Undo,
    Redo,
    SaveRequest,
    /// Save the tab as a new request, picked in the Save dialog.
    SaveRequestAs,
    ImportCurl(String),
    ImportHttpie(String),
    /// A command parsed off the UI thread (clipboard/file import, or a large
    /// URL-bar paste). Applied exactly like a synchronous import; carries the
    /// original byte length for the paste-guard check.
    ImportCommandParsed {
        /// The tab the command was pasted into; the user may have switched
        /// tabs while it parsed.
        tab_id: String,
        parsed: crate::services::curl::ParsedCurl,
        cmd_len: usize,
    },
    /// A background command parse died before producing a result.
    ImportCommandFailed(String),
    /// Import dialog (clipboard/file path that never puts megabytes through
    /// a text widget — see `URL_GUARD_LEN`).
    OpenImportDialog,
    CloseImportDialog,
    ImportFromClipboard,
    ImportClipboardText(Option<String>),
    ImportFromFile,
    /// The picked file's name and its bytes, or why they couldn't be read.
    ImportFileReady(Option<(String, Result<Vec<u8>, String>)>),
    ExportCurl,
    OpenCodeDialog,
    CodeLangChanged(crate::services::codegen::Lang),
    /// The cURL dialog's "keep {{variables}}" toggle.
    CurlKeepVariablesToggled,
    CloseCurlModal,
    CopyCurlToClipboard,
    /// Pointer, scroll and selection in the read-only generated-code viewer.
    CodeViewerEdited(iced_code_editor::Message),
    FormatBody,
    ToggleBodyIndentStyle,
    CommentToggle,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum RequestTab {
    #[default]
    Params,
    Headers,
    Body,
    Auth,
    Scripts,
    Checks,
    Examples,
    Settings,
    WebSocket,
    Grpc,
}

/// A change to the Retry section of a request's Settings.
#[derive(Debug, Clone)]
pub enum RetryEdit {
    Enabled(bool),
    /// The number of retries as typed.
    Count(String),
    /// The delay in milliseconds as typed.
    DelayMs(String),
    Exponential(bool),
    Network(bool),
    ServerErrors(bool),
    RateLimits(bool),
}

#[derive(Debug, Clone)]
pub enum CheckEdit {
    Toggle,
    Remove,
    Kind(String),
    Arg(String),
    Op(rustman_core::checks::Op),
    Expected(String),
}

#[derive(Debug, Clone)]
pub enum ExtractEdit {
    Toggle,
    Remove,
    Kind(String),
    Arg(String),
    Scope(rustman_core::checks::VariableScope),
    Name(String),
}

// ── Response ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum ResponseMsg {
    TabSelected(ResponseTab),
    CopyBody,
    /// Save the raw bytes of the current binary response to a file.
    SaveBody,
    /// Result of `SaveBody`; `Ok` carries the written path.
    BodySaved(Result<String, String>),
    /// Render the current HTML response in the system browser.
    OpenBodyInBrowser,
    /// Result of `OpenBodyInBrowser`.
    BodyOpened(Result<(), String>),
    ViewerEdited(iced_code_editor::Message),
    ConsoleEdited(iced::widget::text_editor::Action),
    /// Step the response viewer one page (see `page_starts` in state/tabs).
    ViewerPagePrev,
    ViewerPageNext,
    /// Open (or re-focus) the body find bar — the toolbar button, or Ctrl+F
    /// in the viewer. Searches the whole body, not just the shown page.
    SearchOpen,
    SearchClose,
    SearchQueryChanged(String),
    SearchToggleCase,
    /// Enter / F3 and Shift+Enter / Shift+F3: step matches, wrapping.
    SearchNext,
    SearchPrev,
    /// Show or hide the raw error on the failure card.
    FailureDetailsToggled,
    /// Show or hide credential values on the Request tab.
    SentSecretsToggled,
    /// Copy the sent request as HTTP text, credentials as shown.
    CopySentRequest,
    FilterOpen,
    FilterClose,
    FilterChanged(String),
    FilterDone {
        tab_id: String,
        generation: u64,
        result: Result<rustman_core::json_path::Filtered, rustman_core::json_path::FilterError>,
    },
    FilterEdited(iced_code_editor::Message),
    CopyFilterPath,
    CheckFilterValue,
    SaveExample,
    CompareStart(CompareSource),
    CompareDone {
        tab_id: String,
        generation: u64,
        result: Result<rustman_core::diff::Diff, String>,
    },
    CompareToggleNormalised,
    CompareClose,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareSource {
    Previous,
    Example(String),
}

/// A cell of a key-value table's placeholder row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvField {
    Key,
    Value,
}

/// The dropdown menus of the main panes. At most one is open at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuId {
    BodyType,
    Method,
    UrlActions,
    Environment,
    OpenTabs,
    /// The collections sidebar's "New" menu.
    SidebarNew,
    /// Value suggestions for the header in this row.
    HeaderSuggestions(usize),
    /// Settings → Appearance → Interface zoom.
    SettingsZoom,
    /// The right-click menu of the tab at this index in the strip.
    Tab(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum ResponseTab {
    #[default]
    Body,
    Events,
    Headers,
    Cookies,
    Tests,
    Diff,
    Request,
}

// ── WebSocket ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
/// Events from a tab's WebSocket stream. Each carries the tab it belongs to:
/// a background tab's socket must never write into whichever tab is in front.
pub enum WsMsg {
    TextFrame {
        tab_id: String,
        text: String,
    },
    BinaryFrame {
        tab_id: String,
        data: Vec<u8>,
    },
    Disconnected {
        tab_id: String,
    },
    Error {
        tab_id: String,
        error: String,
    },
    Handshake {
        tab_id: String,
        sender: mpsc::Sender<String>,
    },
}

// ── Git panel ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum GitMsg {
    Refresh,
    /// A background job ended with this message; the next one may start.
    JobFinished(Box<GitMsg>),
    Loaded(Box<GitView>),
    /// The checked-out branch of `repo`, read from HEAD alone.
    BranchLoaded {
        repo: String,
        branch: Option<String>,
    },
    /// The global git identity, read once at start.
    DefaultIdentityLoaded(Option<crate::services::vcs::GitIdentity>),
    SelectRepo(String),
    CloneUrlChanged(String),
    CloneRepo,
    OpenFolder,
    FolderPicked(Option<std::path::PathBuf>),
    /// What the picked folder holds, before anything is added or created.
    FolderProbed {
        path: std::path::PathBuf,
        folder: crate::services::vcs::Folder,
    },
    /// Initialise the folder the panel asked about, then add it.
    ConfirmInit,
    /// Close the panel's question without doing anything.
    DismissPrompt,
    RepoAdded(Box<RepoAddPayload>),
    /// Ask how to remove the repository with this id.
    RemoveRepo(String),
    /// Remove the repository, deleting its collections from the workspace or
    /// keeping them out of every repository.
    ConfirmRemoveRepo {
        id: String,
        keep_collections: bool,
    },
    CommitMessageChanged(String),
    Commit,
    RemoteUrlChanged(String),
    SetRemote,
    Fetch,
    Pull,
    Push,
    NewBranchNameChanged(String),
    CreateBranch,
    SwitchBranch(String),
    /// The switch was refused: these uncommitted files would be lost.
    SwitchBlocked {
        branch: String,
        changes: Vec<String>,
    },
    /// Switch to the branch anyway, discarding uncommitted edits.
    DiscardAndSwitch(String),
    /// Show this tab's request as git changed it, dropping the tab's edits.
    ReloadTab(String),
    /// Keep this tab's edits over the version git brought in.
    KeepMine(String),
    AskRestore(String),
    CancelRestore,
    RestoreCommit(String),
    ToggleDiff,
    DiffLoaded {
        repo: String,
        generation: u64,
        diff: String,
    },
    Synced(Box<SyncPayload>),
    HistorySearchChanged(String),
    Done(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct RepoSummary {
    pub id: String,
    pub health: RepoHealth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoHealth {
    Ready {
        branch: String,
        changes: usize,
    },
    /// The folder is gone: moved, deleted or on an unmounted drive.
    Missing,
    /// The folder exists but is no longer a repository.
    NotARepository,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct GitView {
    /// The repository and repo-switch generation the view was read for.
    pub repo: String,
    pub generation: u64,
    pub summaries: Vec<RepoSummary>,
    pub status: Option<crate::services::vcs::RepoStatus>,
    pub branches: Vec<crate::services::vcs::BranchInfo>,
    pub log: Vec<crate::services::vcs::CommitInfo>,
    /// Names, from the last commit, of collections whose files were deleted.
    pub removed_names: std::collections::HashMap<String, String>,
    /// What the working tree write had to leave out, for the panel.
    pub warnings: Vec<String>,
    /// Who plain `git commit` would commit as in the repository.
    pub identity: Option<crate::services::vcs::GitIdentity>,
}

#[derive(Debug, Clone)]
pub struct RepoAddPayload {
    pub name: String,
    pub path: std::path::PathBuf,
    pub remote_url: Option<String>,
    pub loaded: crate::services::vcs::LoadedCollections,
    pub global_script: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct SyncPayload {
    pub repo_id: String,
    pub loaded: crate::services::vcs::LoadedCollections,
    pub label: String,
    pub global_script: Option<(String, String)>,
}

// ── Save dialog ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum SaveDialogMsg {
    Close,
    NameChanged(String),
    ParentSelected(String),
    ToggleNewCollection,
    NewCollectionNameChanged(String),
    Confirm,
}

// ── Command palette ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum PaletteMsg {
    Open,
    Close,
    QueryChanged(String),
    MoveDown,
    MoveUp,
    Confirm,
    ConfirmAt(usize),
    /// The result list scrolled to this vertical offset.
    Scrolled(f32),
}

// ── Import / Export ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClashChoice {
    Replace,
    Copy,
    Skip,
}

#[derive(Debug, Clone)]
pub enum ImportMsg {
    /// Pick a collection file (Postman, OpenAPI, HTTPie or Rustman) to import.
    ImportCollectionFile,
    OpenExportDialog(String),
    CloseExportDialog,
    /// The Export dialog's "Include secrets" switch.
    ExportIncludeSecretsToggled,
    ExportCollection(String),
    ExportCollectionJson(String),
    ExportAllCollections,
    /// Pick an OpenAPI or Swagger file to check a collection's responses against.
    AttachSpec(String),
    SpecPicked {
        collection_id: String,
        name: String,
        source: String,
    },
    DetachSpec(String),
    CollectionsImported(crate::services::import::ImportOutcome),
    /// A Postman environment file was picked.
    EnvironmentImported(crate::services::import::postman_environment::ImportedEnvironment),
    GlobalsImported(crate::services::import::postman_environment::ImportedGlobals),
    /// Save the environment with this id as a Postman environment file.
    /// An environment as a Postman file; `true` keeps secret values.
    ExportEnvironment(String, bool),
    HarRepeatsToggled,
    HarStaticFilesToggled,
    KeepSpecToggled,
    HarExportOpened,
    HarExportSecretsToggled,
    HarExportClosed,
    HarExportConfirmed,
    /// The entries to export, read off the UI thread.
    CapturesExported {
        text: String,
        include_secrets: bool,
    },
    HistoryExportRead {
        entries: Result<Vec<crate::domain::history::HistoryEntry>, String>,
        include_secrets: bool,
    },
    HeldExportConfirmed,
    HeldExportCancelled,
    /// The answer to an imported collection whose ids are taken.
    ClashResolved(ClashChoice),
    ExportDone(String),
    ExportFailed(String),
    Error(String),
}

// ── App-level ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum LayoutMsg {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// Drag on the sidebar/main-area splitter (issue #53): new sidebar width.
    SidebarWidthChanged(f32),
    /// Drag on the request/response splitter: the request pane's new width
    /// (side by side) or height (stacked), in px.
    RequestPaneResized(f32),
}

/// The custom title row and window frame.
#[derive(Debug, Clone, Copy)]
pub enum WindowMsg {
    /// A press on empty title-row space: move the window.
    Drag,
    /// A press on the resize border.
    DragResize(iced::window::Direction),
    ToggleMaximize,
    Minimize,
    /// The close button: goes through the same path as a close request.
    Close,
    Resized(iced::Size),
    MaximizedChanged(bool),
    /// Settings → General → "Use system title bar".
    SystemTitleBarToggled,
}

#[derive(Debug, Clone)]
pub enum AppMsg {
    HttpResponse {
        generation: u64,
        result: HttpResult,
    },

    /// Something happened on the event stream a send opened.
    StreamUpdate {
        generation: u64,
        tab_id: String,
        stop: tokio_util::sync::CancellationToken,
        update: rustman_http::StreamUpdate,
    },

    /// The pre-request scripts of a send finished, off the UI thread.
    PreRequestDone {
        generation: u64,
        tab_id: String,
        collection_id: Option<String>,
        request: Box<crate::domain::model::Request>,
        env: Option<crate::domain::environment::AppEnvironment>,
        scripts: rustman_core::script::ScriptsOutcome,
    },

    /// The test scripts for a response finished, off the UI thread.
    TestsDone {
        generation: u64,
        tab_id: String,
        collection_id: Option<String>,
        env: Option<crate::domain::environment::AppEnvironment>,
        scripts: rustman_core::script::ScriptsOutcome,
    },

    OAuth2TokenFetched {
        generation: u64,
        tab_id: String,
        result: Result<String, String>,
    },

    ViewerReady {
        generation: u64,
        tab_id: String,
        content_text: String,
        is_json: bool,
    },

    Formatted {
        generation: u64,
        tab_id: String,
        target: FormatTarget,
        text: String,
    },

    SpreadsheetPreviewReady {
        generation: u64,
        tab_id: String,
        result: Result<crate::services::spreadsheet::ParsedSheet, String>,
    },

    FocusNextField,
    FocusPreviousField,
    /// Open `MenuId`, or close it if it is the open one.
    MenuToggled(MenuId),
    /// Close whichever menu is open.
    MenuDismissed,
    /// The tab strip scrolled: offset, visible width and content width.
    TabStripScrolled {
        offset: f32,
        viewport: f32,
        content: f32,
    },
    /// Window is closing — persist session before the process exits.
    WindowCloseRequested(iced::window::Id),
    AutoSaveSession,
    Frame(iced::time::Instant),
    SplashSkipped,
    /// A status-bar toast timed out. Carries the text it was shown for, so a
    /// newer message that replaced it in the meantime is left alone.
    DismissStatus(String),
    /// Ctrl+L: move keyboard focus to the URL bar.
    FocusUrlBar,
    /// Ctrl+Tab / Ctrl+Shift+Tab (and Ctrl+PageDown/PageUp): step to the
    /// next (+1) or previous (-1) open tab, wrapping around.
    CycleTab(i8),
    /// A queued storage write failed once it reached the database.
    StoreFailed(String),
    /// Saving tab `tab_id` as a request failed once it reached the database.
    RequestSaveFailed {
        tab_id: String,
        error: String,
    },
    Noop,
}

/// Which buffer a background [`AppMsg::Formatted`] result should be written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatTarget {
    RequestBody,
}

// ── Settings ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum SettingsMsg {
    /// Open Settings on this page, or switch to it.
    PageSelected(crate::ui::settings::Page),
    Closed,
    ThemeChanged(usize),
    AppearanceAutomatic,
    SystemThemeChanged(iced::theme::Mode),
    LayoutDirectionToggled,
    ZoomSelected(f64),
    DefaultTimeoutChanged(String),
    GitNameChanged(String),
    GitEmailChanged(String),
    GlobalPreRequestScriptEdited(iced::widget::text_editor::Action),
    GlobalTestScriptEdited(iced::widget::text_editor::Action),
    /// Toggle one of the TLS/connection workarounds (issue #40).
    TlsOptionToggled(TlsOption),
    NetworkEdited(crate::state::network::NetworkField, String),
    /// Pick a file for a certificate or key field.
    NetworkBrowse(crate::state::network::NetworkField),
    NetworkApplied,
    NetworkReverted,
    VaultRecoveryShown,
    VaultRecoveryLoaded(Result<Option<crate::state::vault::RecoveryText>, String>),
    VaultRecoveryHidden,
    VaultRecoveryCopied,
    VaultImportEdited(String),
    VaultImported,
    VaultImportDone(Result<(), String>),
    VaultRequireToggled,
    HistoryMaskToggled,
    ProxyCaExportAsked,
    ProxyCaReadyToExport(Result<crate::state::capture::CaInfo, String>),
    ProxyCaReplaceAsked,
    ProxyCaReplaced(Result<crate::state::capture::CaInfo, String>),
}

/// The Cookies dialog. Indexes point into its list as last read.
#[derive(Debug, Clone)]
pub enum CookiesMsg {
    Opened,
    Closed,
    /// A new cookie, for this domain when given.
    Added(Option<String>),
    Edited(usize),
    FieldChanged(crate::state::cookies::CookieField, String),
    FlagToggled(crate::state::cookies::CookieFlag),
    DraftSaved,
    DraftCancelled,
    Deleted(usize),
    DomainDeleted(String),
    AllCleared,
}

/// The individual TLS/connection settings, for `SettingsMsg::TlsOptionToggled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsOption {
    AcceptInvalidCerts,
    Http1Only,
    ForceTls12,
    ForceTls13,
}
