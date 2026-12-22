use super::super::pickers::Picks;
use super::*;
use luxe_core::activity::ToolActivity;
use luxe_core::event::StopReason as Ended;
use luxe_core::mcp_client::McpServerConfig;
use luxe_core::permission::{PermissionReply, PermissionRequestId};
use luxe_core::Event;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};

use super::super::rpc::read_input;

const ROOT: &str = "/work/app";

/// Hands out one prepared engine, then refuses.
struct OneEngine {
    engine: std::sync::Mutex<Option<StartedEngine>>,
    root: PathBuf,
    /// The seam the session was started with
    seam: Arc<std::sync::Mutex<Option<Arc<dyn luxe_core::text_files::TextFiles>>>>,
    /// The sessions the project has stored, newest first
    stored: Vec<StoredSession>,
    /// What the editor asked to open: `None` for a new session, the id for an existing one
    asked: Arc<std::sync::Mutex<Vec<Option<String>>>>,
    /// The ids of the editor's MCP servers each opening brought, in order
    servers: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    /// Why opening an existing session is refused, when it is
    refusal: Option<RpcError>,
    /// While raised, reading the stored sessions waits, as a slow disk would
    scan_gate: Arc<std::sync::atomic::AtomicBool>,
}

#[async_trait::async_trait]
impl EngineStarter for OneEngine {
    async fn start(
        &self,
        _cwd: &Path,
        files: Option<Arc<dyn luxe_core::text_files::TextFiles>>,
        existing: Option<&str>,
        mcp_servers: Vec<McpServerConfig>,
    ) -> Result<StartedEngine, RpcError> {
        self.asked.lock().expect("unpoisoned").push(existing.map(str::to_string));
        let ids = mcp_servers.into_iter().map(|server| server.id).collect();
        self.servers.lock().expect("unpoisoned").push(ids);
        if let (Some(_), Some(refusal)) = (existing, &self.refusal) {
            return Err(refusal.clone());
        }
        *self.seam.lock().expect("unpoisoned") = files;
        let engine = self.engine.lock().expect("unpoisoned").take();
        engine
            .ok_or_else(|| RpcError::internal_error().data(Value::String("no more engines".into())))
    }

    fn resolve_model(&self, provider: &str, id: &str) -> luxe_core::ModelInfo {
        let mut info = luxe_core::ModelInfo::default();
        info.r#ref = luxe_core::provider::ModelRef::new(provider, id);
        info
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn serves(&self, cwd: &Path) -> bool {
        within(cwd, &self.root)
    }

    fn stored_sessions(&self, _cwd: Option<&Path>) -> Vec<StoredSession> {
        // Bounded, so a scan wrongly run on the only runtime thread ends the test in a failure
        // rather than a hang: the test releases the gate from that same thread
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while self.scan_gate.load(std::sync::atomic::Ordering::SeqCst)
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stored.clone()
    }
}

/// The editor's side of a connection, and the engine's side of the one session it can open.
struct Harness {
    input: DuplexStream,
    output: Lines<BufReader<DuplexStream>>,
    actions: mpsc::Receiver<Action>,
    events: mpsc::Sender<Event>,
    seam: Arc<std::sync::Mutex<Option<Arc<dyn luxe_core::text_files::TextFiles>>>>,
    asked: Arc<std::sync::Mutex<Vec<Option<String>>>>,
    servers: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    /// Raised by a test to make the scan of stored sessions wait
    scan_gate: Arc<std::sync::atomic::AtomicBool>,
}

impl Harness {
    fn start() -> Self {
        Self::start_with(Vec::new())
    }

    /// A harness whose project has `stored` sessions on disk.
    fn start_with(stored: Vec<StoredSession>) -> Self {
        Self::start_as("s1", stored, None)
    }

    /// A harness whose engine is the session `id`, and which refuses to open an existing session
    /// with `refusal` when there is one.
    fn start_as(id: &str, stored: Vec<StoredSession>, refusal: Option<RpcError>) -> Self {
        let (actions_tx, actions) = mpsc::channel(16);
        let (events, events_rx) = mpsc::channel(16);
        let engine = StartedEngine {
            session_id: id.into(),
            actions: actions_tx,
            events: events_rx,
            closer: None,
            keep: Vec::new(),
            picks: Picks::fixture(),
        };
        let seam = Arc::new(std::sync::Mutex::new(None));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let servers = Arc::new(std::sync::Mutex::new(Vec::new()));
        let scan_gate = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let starter = OneEngine {
            engine: std::sync::Mutex::new(Some(engine)),
            root: ROOT.into(),
            seam: seam.clone(),
            stored,
            asked: asked.clone(),
            servers: servers.clone(),
            refusal,
            scan_gate: scan_gate.clone(),
        };
        let (input, output) = serve(Arc::new(starter));
        Self { input, output, actions, events, seam, asked, servers, scan_gate }
    }

    async fn send(&mut self, message: Value) {
        let line = format!("{message}\n");
        self.input.write_all(line.as_bytes()).await.expect("the agent is reading");
    }

    async fn next(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(5), self.output.next_line()).await;
        let line = line.expect("a message within 5s").expect("readable").expect("a line");
        serde_json::from_str(&line).expect("one JSON message per line")
    }

    async fn action(&mut self) -> Action {
        let action = tokio::time::timeout(Duration::from_secs(5), self.actions.recv()).await;
        action.expect("an action within 5s").expect("the session is open")
    }

    async fn emit(&self, event: Event) {
        self.events.send(event).await.expect("the pump is reading");
    }

    async fn open_session(&mut self) {
        self.open_session_in(ROOT).await;
    }

    async fn open_session_in(&mut self, cwd: &str) {
        self.send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": cwd, "mcpServers": [] } }))
            .await;
        assert_eq!(self.next().await["result"]["sessionId"], "s1");
        // The list of commands follows every answer; a test about anything else starts after it
        let listed = self.next().await;
        assert_eq!(listed["params"]["update"]["sessionUpdate"], "available_commands_update");
    }

    async fn prompt(&mut self, id: u64, text: &str) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": "s1", "prompt": [{ "type": "text", "text": text }] } }))
            .await;
    }
}

/// The server and reader on a pair of pipes, as `run_acp` sets them up on stdio.
fn serve(starter: Arc<dyn EngineStarter>) -> (DuplexStream, Lines<BufReader<DuplexStream>>) {
    serve_with(starter, Arc::new(super::super::relay::NoChildren))
}

/// [`serve`], with `launcher` starting the luxe for a session in another project.
pub(in crate::cli::acp) fn serve_with(
    starter: Arc<dyn EngineStarter>,
    launcher: Arc<dyn ChildLauncher>,
) -> (DuplexStream, Lines<BufReader<DuplexStream>>) {
    let (editor_in, agent_in) = tokio::io::duplex(1 << 16);
    let (agent_out, editor_out) = tokio::io::duplex(1 << 16);
    let (peer, _writer) = Peer::spawn(agent_out);
    let (incoming_tx, incoming_rx) = mpsc::channel(8);
    tokio::spawn(Server::new(peer.clone(), starter, launcher).run(incoming_rx));
    tokio::spawn(async move { read_input(BufReader::new(agent_in), &peer, incoming_tx).await });
    (editor_in, BufReader::new(editor_out).lines())
}

/// Pinned to the `initialize` exchange Zed opens with (`agent_servers::acp`).
#[tokio::test]
async fn initialize_answers_protocol_one_with_what_luxe_takes() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {
                "fs": { "readTextFile": true, "writeTextFile": true }, "terminal": true } } }))
        .await;
    let reply = editor.next().await;
    assert_eq!(reply["id"], 0);
    assert_eq!(reply["result"]["protocolVersion"], 1);
    let prompts = &reply["result"]["agentCapabilities"]["promptCapabilities"];
    assert_eq!(prompts["image"], true);
    assert_eq!(prompts["embeddedContext"], true);
    assert_eq!(reply["result"]["agentInfo"]["name"], "luxe");
}

/// The sign-in methods `initialize` offers a client with `capabilities`.
async fn sign_in_offered_to(capabilities: Value) -> Value {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": capabilities } }))
        .await;
    editor.next().await["result"]["authMethods"].clone()
}

/// The one sign-in luxe offers is v1's terminal method: the editor runs the command it launches
/// luxe with, plus `auth login`, in a terminal, where `luxe auth login` asks which provider.
fn terminal_sign_in() -> Value {
    json!([{
        "type": "terminal",
        "id": "luxe-auth-login",
        "name": "Sign in to a provider",
        "description": "Runs `luxe auth login`: an API key or a subscription, for any provider luxe supports.",
        "args": ["auth", "login"]
    }])
}

/// A client that says it can run a terminal sign-in is offered luxe's. Breaks if the method goes
/// missing, or its words or arguments change, which would run the wrong command.
#[tokio::test]
async fn a_client_that_runs_terminal_sign_in_is_offered_it() {
    let offered = sign_in_offered_to(json!({ "auth": { "terminal": true } })).await;
    assert_eq!(offered, terminal_sign_in());
}

/// The older flag Zed still sends beside `auth.terminal`, and the only one the ACP Registry's check
/// sends: without it luxe can't be listed. Breaks if only `auth.terminal` is read.
#[tokio::test]
async fn the_older_terminal_auth_flag_is_honored_too() {
    let offered = sign_in_offered_to(json!({ "_meta": { "terminal-auth": true } })).await;
    assert_eq!(offered, terminal_sign_in());
}

/// v1 lets an agent offer a terminal method only to a client that said it runs one. Breaks if the
/// method is offered to everyone, which the conformance suite fails as a mandatory requirement.
#[tokio::test]
async fn a_client_that_cant_run_terminal_sign_in_is_offered_nothing() {
    assert_eq!(sign_in_offered_to(json!({})).await, json!([]));
    let declined = json!({ "auth": { "terminal": false }, "_meta": { "terminal-auth": false } });
    assert_eq!(sign_in_offered_to(declined).await, json!([]));
}

#[tokio::test]
async fn an_unknown_request_is_method_not_found() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 9, "method": "session/not_a_method", "params": {} }))
        .await;
    assert_eq!(editor.next().await["error"]["code"], -32601);
}

/// A prompt reaches the engine as a user message; the reply streams as updates, and the prompt's
/// answer comes when the turn ends.
#[tokio::test]
async fn a_prompt_streams_its_reply_then_answers_when_the_turn_ends() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "hello").await;
    let Action::SubmitUserMessage { content, images, .. } = editor.action().await else {
        panic!("a prompt submits a message");
    };
    assert_eq!((content.as_str(), images.len()), ("hello", 0));

    editor.emit(Event::TurnStarted).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "hi there".into() }).await;
    editor.emit(Event::TurnEnded { reason: Ended::EndTurn }).await;
    let update = editor.next().await;
    assert_eq!(update["method"], "session/update");
    assert_eq!(update["params"]["sessionId"], "s1");
    assert_eq!(update["params"]["update"]["content"]["text"], "hi there");
    assert_eq!(
        editor.next().await,
        json!({ "jsonrpc": "2.0", "id": 2, "result": { "stopReason": "end_turn" } })
    );
}

#[tokio::test]
async fn cancel_reaches_the_engine_and_the_prompt_ends_cancelled() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "go").await;
    editor.action().await;
    editor.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": "s1" } })).await;
    assert!(matches!(editor.action().await, Action::Cancel));
    editor.emit(Event::TurnEnded { reason: Ended::Other("cancelled".into()) }).await;
    assert_eq!(editor.next().await["result"]["stopReason"], "cancelled");
}

#[tokio::test]
async fn a_second_prompt_while_one_runs_is_refused() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "one").await;
    editor.action().await;
    editor.prompt(3, "two").await;
    let refused = editor.next().await;
    assert_eq!(refused["id"], 3);
    assert_eq!(refused["error"]["code"], -32600);
}

/// A failed turn answers its prompt with the error the engine reported, not a quiet end.
#[tokio::test]
async fn a_failed_turn_answers_with_its_error() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "go").await;
    editor.action().await;
    editor.emit(Event::Error("provider unreachable".into())).await;
    editor.emit(Event::TurnEnded { reason: Ended::Other("error".into()) }).await;
    assert_eq!(editor.next().await["method"], "session/update");
    let failed = editor.next().await;
    assert_eq!(failed["id"], 2);
    assert_eq!(failed["error"]["message"], "provider unreachable");
}

#[tokio::test]
async fn a_prompt_for_an_unknown_session_is_refused() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/prompt",
            "params": { "sessionId": "nope", "prompt": [] } }))
        .await;
    assert!(editor.next().await["error"].is_object());
}

/// The approval prompt lands on the running call's card, and the editor's choice reaches the
/// engine as the reply to the same request.
#[tokio::test]
async fn a_permission_prompt_goes_to_the_editor_and_its_answer_to_the_engine() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "clean up").await;
    editor.action().await;
    let running = ToolActivity::running("s1", "call-7", "bash", "rm -rf build", 0);
    editor.emit(Event::ToolActivityUpdated(Box::new(running))).await;
    let request = PermissionRequestId::new();
    editor.emit(permission_requested(&request)).await;

    assert_eq!(editor.next().await["params"]["update"]["sessionUpdate"], "tool_call");
    let asked = editor.next().await;
    assert_eq!(asked["method"], "session/request_permission");
    assert_eq!(asked["params"]["toolCall"]["toolCallId"], "call-7");
    let options: Vec<_> = asked["params"]["options"]
        .as_array()
        .expect("options")
        .iter()
        .map(|option| option["kind"].as_str().expect("a kind").to_string())
        .collect();
    assert_eq!(options, ["allow_once", "allow_always", "reject_once"]);

    editor
        .send(json!({ "jsonrpc": "2.0", "id": asked["id"],
        "result": { "outcome": { "outcome": "selected", "optionId": "always" } } }))
        .await;
    let Action::RespondPermission { id, reply } = editor.action().await else {
        panic!("a permission reply")
    };
    assert_eq!((id, reply), (request, PermissionReply::Always));
}

fn permission_requested(id: &PermissionRequestId) -> Event {
    Event::PermissionRequested {
        id: id.clone(),
        session_id: "s1".into(),
        tool: "bash".into(),
        permission: "bash".into(),
        summary: "Run: rm -rf build".into(),
        always_patterns: vec!["rm *".into()],
    }
}

/// The engine closing answers a prompt still waiting, so the editor's spinner stops.
#[tokio::test]
async fn the_engine_closing_ends_a_waiting_prompt() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "go").await;
    editor.action().await;
    let Harness { events, mut output, input, actions, .. } = editor;
    drop(events);
    let line = tokio::time::timeout(Duration::from_secs(5), output.next_line()).await;
    let failed: Value =
        serde_json::from_str(&line.expect("in time").expect("readable").expect("a line"))
            .expect("json");
    assert_eq!(failed["id"], 2);
    assert_eq!(failed["error"]["data"], "the session ended");
    drop((input, actions));
}

#[test]
fn a_folder_inside_the_project_is_served() {
    let root = tempfile::tempdir().expect("a temp dir");
    let inside = root.path().join("crates");
    std::fs::create_dir(&inside).expect("a subfolder");
    assert!(within(&inside, root.path()));
    assert!(within(root.path(), root.path()));
    let elsewhere = tempfile::tempdir().expect("another temp dir");
    assert!(!within(elsewhere.path(), root.path()));
}

/// What a client declares in `initialize`, as Zed sends it.
fn initialize_with(fs: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": { "protocolVersion": 1, "clientCapabilities": { "fs": fs, "terminal": true } } })
}

/// A client that declares both `fs` methods gets a session whose files go through it, and the seam
/// asks with the id of the session it serves.
///
/// Breaks if the server hands the starter no seam, or builds one before the session has its id (the
/// request would carry an empty `sessionId`).
#[tokio::test]
async fn a_client_declaring_fs_gets_a_seam_that_names_its_session() {
    let mut editor = Harness::start();
    editor.send(initialize_with(json!({ "readTextFile": true, "writeTextFile": true }))).await;
    editor.next().await;
    editor.open_session().await;

    let seam =
        editor.seam.lock().expect("unpoisoned").clone().expect("a seam for a client with fs");
    let reading = tokio::spawn(async move { seam.read_text(Path::new("/work/app/a.rs")).await });
    let request = editor.next().await;
    assert_eq!(request["method"], "fs/read_text_file");
    assert_eq!(request["params"], json!({ "sessionId": "s1", "path": "/work/app/a.rs" }));
    let reply = json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "content": "buffer" } });
    editor.send(reply).await;
    assert_eq!(reading.await.expect("joined").expect("text"), "buffer");
}

/// A client that declares no `fs` gets no seam, so its session reads and writes the disk.
///
/// Breaks if the server installs a seam for every client: a write would wait on a method the editor
/// never said it serves.
#[tokio::test]
async fn a_client_without_fs_gets_no_seam() {
    let mut editor = Harness::start();
    editor.send(initialize_with(json!({}))).await;
    editor.next().await;
    editor.open_session().await;
    assert!(editor.seam.lock().expect("unpoisoned").is_none());
}

/// A client that never sent `initialize` capabilities (or sent none) is treated as having no `fs`.
#[tokio::test]
async fn a_session_before_initialize_gets_no_seam() {
    let mut editor = Harness::start();
    editor.open_session().await;
    assert!(editor.seam.lock().expect("unpoisoned").is_none());
}

/// A session opened on a subfolder of the project still has its relative paths read from the
/// project folder, which is where the tools resolve them, so the card must point there.
///
/// Breaks if the translator joins a relative path to the folder `session/new` named: the editor
/// would be sent to a file the tool never touched.
#[tokio::test]
async fn a_card_in_a_subfolder_session_points_where_the_tool_looked() {
    use luxe_core::activity::ToolActivity;
    let mut editor = Harness::start();
    editor.open_session_in(&format!("{ROOT}/sub")).await;
    editor.prompt(2, "go").await;
    editor.action().await;
    use luxe_core::message::{ContentBlock, Message, Role};
    let call = ContentBlock::ToolCall {
        id: "c1".into(),
        name: "read".into(),
        arguments: json!({ "path": "src/lib.rs" }),
    };
    editor
        .emit(Event::MessageCommitted {
            session_id: "s1".into(),
            entry_id: luxe_core::session::EntryId::default(),
            message: Message { role: Role::Assistant, content: vec![call] },
        })
        .await;
    let activity = ToolActivity::running("s1", "c1", "read", "read src/lib.rs", 0);
    editor.emit(Event::ToolActivityUpdated(Box::new(activity))).await;
    let update = editor.next().await;
    let expected = Path::new(ROOT).join("src/lib.rs").to_string_lossy().into_owned();
    assert_eq!(update["params"]["update"]["locations"][0]["path"], json!(expected), "{update}");
}

mod commands;
mod editor_mcp;
mod history;
mod pickers;
