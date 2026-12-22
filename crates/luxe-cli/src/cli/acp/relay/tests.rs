use super::super::rpc::{read_input, Incoming, Peer};
use super::super::server::tests::serve_with;
use super::super::server::{within, EngineStarter};
use super::super::session::StartedEngine;
use super::process::relay_args;
use super::*;
use std::ffi::OsString;
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, BufReader, DuplexStream, Lines};

const ROOT: &str = "/work/app";

/// This luxe's own project, where no engine can start: these tests are about what goes elsewhere.
struct NoEngine(PathBuf);

#[async_trait::async_trait]
impl EngineStarter for NoEngine {
    async fn start(
        &self,
        _cwd: &Path,
        _files: Option<Arc<dyn luxe_core::text_files::TextFiles>>,
        _existing: Option<&str>,
        _mcp_servers: Vec<luxe_core::mcp_client::McpServerConfig>,
    ) -> Result<StartedEngine, RpcError> {
        Err(RpcError::internal_error().data(Value::String("no engine here".into())))
    }

    fn resolve_model(&self, _provider: &str, _id: &str) -> luxe_core::ModelInfo {
        luxe_core::ModelInfo::default()
    }

    fn root(&self) -> &Path {
        &self.0
    }

    fn serves(&self, cwd: &Path) -> bool {
        within(cwd, &self.0)
    }

    fn stored_sessions(&self, _cwd: Option<&Path>) -> Vec<super::super::history::StoredSession> {
        Vec::new()
    }
}

/// What every fake child received, in order, and the switch that stops the newest one.
#[derive(Clone, Default)]
struct Seen {
    messages: Arc<std::sync::Mutex<Vec<(String, Value)>>>,
    launched: Arc<std::sync::Mutex<Vec<PathBuf>>>,
    stop: Arc<tokio::sync::Notify>,
}

impl Seen {
    fn methods(&self) -> Vec<String> {
        self.messages.lock().expect("unpoisoned").iter().map(|(m, _)| m.clone()).collect()
    }

    fn params_of(&self, method: &str) -> Value {
        let messages = self.messages.lock().expect("unpoisoned");
        let found = messages.iter().find(|(m, _)| m == method);
        found.map(|(_, params)| params.clone()).unwrap_or(Value::Null)
    }

    fn launched(&self) -> Vec<PathBuf> {
        self.launched.lock().expect("unpoisoned").clone()
    }
}

/// Starts each child as a task on a pair of pipes, speaking ACP the way a luxe would.
struct FakeLauncher(Seen);

impl ChildLauncher for FakeLauncher {
    fn launch(&self, root: &Path) -> Result<ChildPipes, RpcError> {
        self.0.launched.lock().expect("unpoisoned").push(root.to_path_buf());
        let (parent_in, child_in) = tokio::io::duplex(1 << 16);
        let (child_out, parent_out) = tokio::io::duplex(1 << 16);
        tokio::spawn(fake_child(child_in, child_out, self.0.clone()));
        Ok(ChildPipes { input: Box::new(parent_in), output: Box::new(parent_out), process: None })
    }
}

/// A child luxe: answers the handshake, opens `child-1`, and mid-prompt asks the editor for a file.
async fn fake_child(input: DuplexStream, output: DuplexStream, seen: Seen) {
    let (peer, writer) = Peer::spawn(output);
    let (incoming_tx, mut incoming) = mpsc::channel(8);
    let reader_peer = peer.clone();
    let reader = tokio::spawn(async move {
        read_input(BufReader::new(input), &reader_peer, incoming_tx).await;
    });
    while let Some(message) = next_or_stop(&mut incoming, &seen.stop).await {
        take(message, &peer, &seen);
    }
    // Ending both pipes is what a child that exits does
    reader.abort();
    writer.abort();
}

async fn next_or_stop(
    incoming: &mut mpsc::Receiver<Incoming>,
    stop: &tokio::sync::Notify,
) -> Option<Incoming> {
    tokio::select! {
        message = incoming.recv() => message,
        () = stop.notified() => None,
    }
}

/// Records a message and answers it when it's a request.
fn take(message: Incoming, peer: &Peer, seen: &Seen) {
    let (method, params, id) = match message {
        Incoming::Request { id, method, params } => (method, params, Some(id)),
        Incoming::Notification { method, params } => (method, params, None),
    };
    seen.messages.lock().expect("unpoisoned").push((method.clone(), params));
    if let Some(id) = id {
        tokio::spawn(answer(peer.clone(), id, method));
    }
}

async fn answer(peer: Peer, id: Value, method: String) {
    let result = match method.as_str() {
        "initialize" => Ok(json!({ "protocolVersion": 1 })),
        "session/new" => Ok(json!({ "sessionId": "child-1" })),
        "session/close" => Ok(json!({})),
        "session/prompt" => {
            let read = json!({ "sessionId": "child-1", "path": "/elsewhere/proj/a.txt" });
            let content = peer.request("fs/read_text_file", read).await.expect("the editor's file");
            let update =
                json!({ "sessionId": "child-1", "update": { "read": content["content"] } });
            peer.notify("session/update", update).await;
            Ok(json!({ "stopReason": "end_turn" }))
        }
        _ => Err(RpcError::method_not_found()),
    };
    peer.respond(id, result).await;
}

/// The editor's side of a connection.
struct Editor {
    input: DuplexStream,
    output: Lines<BufReader<DuplexStream>>,
}

impl Editor {
    fn start(launcher: Arc<dyn ChildLauncher>) -> Self {
        let (input, output) = serve_with(Arc::new(NoEngine(ROOT.into())), launcher);
        Self { input, output }
    }

    fn with_children(seen: &Seen) -> Self {
        Self::start(Arc::new(FakeLauncher(seen.clone())))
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

    async fn new_session(&mut self, id: u64, cwd: &str) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "session/new",
            "params": { "cwd": cwd, "mcpServers": [] } }))
            .await;
        self.next().await
    }

    async fn prompt(&mut self, id: u64, session: &str) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": { "sessionId": session, "prompt": [{ "type": "text", "text": "hi" }] } }))
            .await;
    }
}

/// A session in a folder outside this luxe's project is opened by a luxe started in that project,
/// greeted with the editor's own `initialize`, and the editor gets the child's session id. Breaks if
/// the folder is refused, the child starts somewhere else, or it never learns the editor reads files.
#[tokio::test]
async fn a_session_in_another_project_is_opened_by_a_luxe_started_there() {
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    let caps = json!({ "fs": { "readTextFile": true, "writeTextFile": true } });
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": caps } }))
        .await;
    editor.next().await;
    let reply = editor.new_session(1, "/elsewhere/proj").await;
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["result"]["sessionId"], "child-1", "{reply}");
    assert_eq!(seen.launched(), [PathBuf::from("/elsewhere/proj")]);
    assert_eq!(seen.methods()[..2], ["initialize", "session/new"]);
    assert_eq!(seen.params_of("initialize")["clientCapabilities"], caps);
}

/// A prompt for a child's session reaches the child; the child's own request (a file read) reaches
/// the editor under an id of this luxe's, the editor's answer gets back to the child, and the child's
/// update and final answer reach the editor. Breaks if either direction is dropped or ids get mixed.
#[tokio::test]
async fn a_child_sessions_prompt_and_its_requests_pass_both_ways() {
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    editor.new_session(1, "/elsewhere/proj").await;
    editor.prompt(2, "child-1").await;
    let asked = editor.next().await;
    assert_eq!(asked["method"], "fs/read_text_file", "{asked}");
    assert_eq!(asked["params"]["path"], "/elsewhere/proj/a.txt");
    editor
        .send(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": { "content": "hello" } }))
        .await;
    let update = editor.next().await;
    assert_eq!(update["method"], "session/update");
    assert_eq!(update["params"]["update"]["read"], "hello", "{update}");
    let done = editor.next().await;
    assert_eq!(done["id"], 2);
    assert_eq!(done["result"]["stopReason"], "end_turn", "{done}");
}

/// Two folders in one other project share its child: it is keyed by project root, not by folder.
/// Breaks if each folder starts a luxe of its own.
#[tokio::test]
async fn two_folders_of_one_project_share_one_child() {
    let project = tempfile::tempdir().expect("a folder");
    std::fs::create_dir(project.path().join(".git")).expect("a checkout");
    for folder in ["a", "b"] {
        std::fs::create_dir(project.path().join(folder)).expect("a folder");
    }
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    let folder = |name: &str| project.path().join(name).display().to_string();
    editor.new_session(1, &folder("a")).await;
    editor.new_session(2, &folder("b")).await;
    assert_eq!(seen.launched(), [project.path().to_path_buf()]);
}

/// A folder inside this luxe's own project stays here, and no child starts. Breaks if every
/// `session/new` is relayed.
#[tokio::test]
async fn a_folder_this_luxe_serves_is_not_relayed() {
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    let reply = editor.new_session(1, &format!("{ROOT}/sub")).await;
    assert_eq!(reply["error"]["data"], "no engine here", "{reply}");
    assert!(seen.launched().is_empty());
}

/// `session/cancel` for a child's session goes to that child. Breaks if notifications only reach
/// this luxe's own sessions, which would leave a child's turn running after the editor stopped it.
#[tokio::test]
async fn a_cancel_reaches_the_child_that_owns_the_session() {
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    editor.new_session(1, "/elsewhere/proj").await;
    editor
        .send(json!({ "jsonrpc": "2.0", "method": "session/cancel",
            "params": { "sessionId": "child-1" } }))
        .await;
    for _ in 0..100 {
        if seen.methods().iter().any(|method| method == "session/cancel") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the child never got the cancel: {:?}", seen.methods());
}

/// Once a child stops, a request for its session is answered, never left waiting: first as the
/// child having stopped, then, once it's forgotten, as an unknown session. Breaks if a request
/// waits on a child that can no longer answer.
#[tokio::test]
async fn a_stopped_childs_session_is_answered_not_left_waiting() {
    let seen = Seen::default();
    let mut editor = Editor::with_children(&seen);
    editor.new_session(1, "/elsewhere/proj").await;
    seen.stop.notify_one();
    for id in 2..100 {
        editor.prompt(id, "child-1").await;
        let code = editor.next().await["error"]["code"].clone();
        if code == -32002 {
            return;
        }
        assert_eq!(code, -32603, "a stopped child is an internal error until it's forgotten");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the stopped child was never forgotten");
}

/// A luxe that can't start a child says why, as an error the editor shows. Breaks if the refusal
/// is lost and the editor waits.
#[tokio::test]
async fn a_child_that_cannot_start_is_an_error_the_editor_sees() {
    let mut editor = Editor::start(Arc::new(NoChildren));
    let reply = editor.new_session(1, "/elsewhere/proj").await;
    let reason = reply["error"]["data"].as_str().expect("a reason");
    assert!(reason.contains("can't serve /elsewhere/proj"), "{reason}");
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// A child gets how to reach a model and what to allow, in both spellings of a value.
#[test]
fn a_child_keeps_the_model_and_permission_flags() {
    let given =
        args(&["--acp", "--model", "anthropic/x", "--thinking=low", "--yolo", "--no-tool", "web"]);
    assert_eq!(relay_args(given.clone()), given);
}

/// What names a project, a session or a worktree stays with the luxe it was given to, and trust in
/// one project never carries to another. Breaks if any of them reaches the child.
#[test]
fn a_child_drops_what_belongs_to_the_first_project() {
    let given = args(&[
        "--acp",
        "--trust-project",
        "--resume",
        "abc",
        "--issue",
        "5",
        "--worktree",
        "--continue",
        "--model",
        "m",
    ]);
    assert_eq!(relay_args(given), args(&["--acp", "--model", "m"]));
}

/// A child is always an ACP luxe, even from a command line that only implied it.
#[test]
fn a_child_always_speaks_acp() {
    assert_eq!(relay_args(args(&["--model", "m"])), args(&["--model", "m", "--acp"]));
}
