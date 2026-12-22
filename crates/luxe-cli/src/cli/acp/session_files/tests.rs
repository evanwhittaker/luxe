use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol_schema::v1::Error as RpcError;
use futures::stream::{self, BoxStream};
use luxe_core::engine::{Engine, EngineConfig};
use luxe_core::provider::{
    CompletionRequest, ModelInfo, Provider, ProviderError, ProviderEvent, StopReason,
};
use luxe_core::session::{JsonlSessionStore, SessionStore};
use luxe_core::text_files::TextFiles;
use luxe_core::{HookRegistry, ToolRegistry};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};
use tokio::sync::mpsc;

use super::super::rpc::{read_input, Peer};
use super::super::server::{EngineStarter, Server};
use super::super::session::StartedEngine;

/// Calls the model makes, one per request, then a closing reply.
struct Script {
    calls: std::sync::Mutex<std::collections::VecDeque<(&'static str, Value)>>,
}

#[async_trait::async_trait]
impl Provider for Script {
    fn name(&self) -> &str {
        "script"
    }

    async fn stream(
        &self,
        _request: CompletionRequest,
        _cancel: tokio::sync::watch::Receiver<bool>,
    ) -> Result<BoxStream<'static, ProviderEvent>, ProviderError> {
        let next = self.calls.lock().expect("unpoisoned").pop_front();
        let events = match next {
            Some((tool, arguments)) => vec![
                ProviderEvent::ToolCallStart {
                    index: 0,
                    id: format!("call-{tool}"),
                    name: tool.into(),
                },
                ProviderEvent::ToolCallDelta { index: 0, json_delta: arguments.to_string() },
                ProviderEvent::ToolCallEnd { index: 0 },
                ProviderEvent::Done { reason: StopReason::ToolCall },
            ],
            None => vec![
                ProviderEvent::TextDelta { index: 0, delta: "done".into() },
                ProviderEvent::Done { reason: StopReason::EndTurn },
            ],
        };
        Ok(Box::pin(stream::iter(events)))
    }
}

/// Starts a real engine in `root` with the seam the server hands over.
struct RealEngine {
    root: PathBuf,
    script: Arc<Script>,
    /// Whether the registry reports a running tool's output, as `--acp` sets it
    stream_progress: bool,
}

#[async_trait::async_trait]
impl EngineStarter for RealEngine {
    async fn start(
        &self,
        _cwd: &Path,
        files: Option<Arc<dyn TextFiles>>,
        _existing: Option<&str>,
        _mcp_servers: Vec<luxe_core::mcp_client::McpServerConfig>,
    ) -> Result<StartedEngine, RpcError> {
        let mut registry = ToolRegistry::new();
        luxe_tools::register_builtins(&mut registry, None, Default::default(), None);
        let registry = match files {
            Some(files) => registry.with_text_files(files),
            None => registry,
        };
        let registry =
            if self.stream_progress { registry.with_progress_streaming() } else { registry };
        let mut store = JsonlSessionStore::new(self.root.join("sessions"));
        let session = store.create(&self.root.to_string_lossy()).expect("a session");
        let config = EngineConfig {
            tool_registry: registry,
            ..engine_config(store, session.clone(), self.script.clone())
        };
        let (actions, events) = Engine::spawn(config);
        let events = crate::workspace_runtime::bridge(
            events,
            crate::workspace_runtime::Roots::same(self.root.clone()),
            None::<crate::pull_request_watch::PullRequestWatch>,
        );
        Ok(StartedEngine {
            session_id: session.0,
            actions,
            events,
            closer: None,
            keep: Vec::new(),
            picks: super::super::pickers::Picks::fixture(),
        })
    }

    fn resolve_model(&self, _provider: &str, _id: &str) -> luxe_core::ModelInfo {
        luxe_core::ModelInfo::default()
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn serves(&self, _cwd: &Path) -> bool {
        true
    }

    fn stored_sessions(&self, _cwd: Option<&Path>) -> Vec<crate::cli::acp::history::StoredSession> {
        Vec::new()
    }
}

/// An engine with everything optional off, on `store`.
fn engine_config(
    store: JsonlSessionStore,
    session_id: luxe_core::session::SessionId,
    provider: Arc<dyn Provider + Send + Sync>,
) -> EngineConfig {
    EngineConfig {
        session_store: std::sync::RwLock::new(Box::new(store)),
        provider,
        providers: Default::default(),
        model: ModelInfo::default(),
        tool_registry: ToolRegistry::new(),
        hook_registry: HookRegistry::new(),
        session_id,
        system_prompt: None,
        todo_store: None,
        compaction_settings: luxe_core::compaction::CompactionSettings {
            enabled: false,
            ..Default::default()
        },
        permission: Default::default(),
        modes: Default::default(),
        reviewer: None,
        formatter_registry: None,
        spend_sink: None,
        guided_review_project_root: None,
        invoked_from: None,
        external_work: None,
        review_context_files: Vec::new(),
        review_exclude: Vec::new(),
        remember_choices_in: None,
        cache_warming: luxe_core::cache_warming::CacheWarming::Off,
        review_insight_provider: None,
        github: None,
        outline: None,
        permissions_file: None,
        max_tool_iterations: luxe_core::engine::DEFAULT_MAX_TOOL_ITERATIONS,
        startup_notices: Vec::new(),
        action_tx: None,
    }
}

/// The editor's end of a session on a real engine.
struct Editor {
    input: DuplexStream,
    output: Lines<BufReader<DuplexStream>>,
    root: tempfile::TempDir,
}

impl Editor {
    /// An editor declaring `fs`, with a session in `root` whose model will make `calls`, already
    /// prompted.
    async fn connect(
        root: tempfile::TempDir,
        fs: Value,
        calls: Vec<(&'static str, Value)>,
    ) -> Self {
        Self::connect_with(root, fs, calls, false).await
    }

    /// [`Self::connect`], with the registry reporting running output when `stream_progress`.
    async fn connect_with(
        root: tempfile::TempDir,
        fs: Value,
        calls: Vec<(&'static str, Value)>,
        stream_progress: bool,
    ) -> Self {
        let script = Arc::new(Script { calls: std::sync::Mutex::new(calls.into()) });
        let starter = RealEngine { root: root.path().to_path_buf(), script, stream_progress };
        let (editor_in, agent_in) = tokio::io::duplex(1 << 16);
        let (agent_out, editor_out) = tokio::io::duplex(1 << 16);
        let (peer, _writer) = Peer::spawn(agent_out);
        let (incoming_tx, incoming_rx) = mpsc::channel(8);
        let launcher = Arc::new(crate::cli::acp::relay::NoChildren);
        tokio::spawn(Server::new(peer.clone(), Arc::new(starter), launcher).run(incoming_rx));
        tokio::spawn(async move { read_input(BufReader::new(agent_in), &peer, incoming_tx).await });
        let mut editor =
            Self { input: editor_in, output: BufReader::new(editor_out).lines(), root };
        editor.open(fs).await;
        editor
    }

    async fn open(&mut self, fs: Value) {
        let capabilities = json!({ "fs": fs, "terminal": true });
        self.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": capabilities } }))
            .await;
        self.next().await;
        let cwd = self.root.path().to_string_lossy().to_string();
        self.send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": cwd, "mcpServers": [] } }))
            .await;
        let opened = self.next().await;
        let session = opened["result"]["sessionId"].as_str().expect("a session id").to_string();
        self.send(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/prompt",
            "params": { "sessionId": session, "prompt": [{ "type": "text", "text": "go" }] } }))
            .await;
    }

    async fn send(&mut self, message: Value) {
        self.input.write_all(format!("{message}\n").as_bytes()).await.expect("agent reading");
    }

    async fn next(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(20), self.output.next_line()).await;
        let line = line.expect("a message within 20s").expect("readable").expect("a line");
        serde_json::from_str(&line).expect("one JSON message per line")
    }

    /// The next request luxe makes of the editor, skipping updates (kept in `seen`).
    async fn next_request(&mut self, seen: &mut Vec<Value>) -> Value {
        loop {
            let message = self.next().await;
            if message.get("method").is_some() && message.get("id").is_some() {
                return message;
            }
            seen.push(message);
        }
    }

    async fn reply(&mut self, request: &Value, outcome: Value) {
        let mut frame = json!({ "jsonrpc": "2.0", "id": request["id"] });
        frame.as_object_mut().expect("object").extend(outcome.as_object().expect("object").clone());
        self.send(frame).await;
    }

    /// Everything until the prompt answers, requests refused (nothing is expected of the editor).
    async fn until_prompt_answered(&mut self, seen: &mut Vec<Value>) {
        loop {
            let message = self.next().await;
            assert!(
                message.get("method").is_none() || message.get("id").is_none(),
                "unexpected request: {message}"
            );
            if message["id"] == 2 {
                return;
            }
            seen.push(message);
        }
    }
}

/// `read` then `write`, as a model editing one file does.
fn read_and_write(path: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("read", json!({ "path": path })),
        ("write", json!({ "path": path, "content": "fn after() {}\n" })),
    ]
}

/// The first update about `tool_call_update`/`tool_call` for `tool` with a diff, if any.
fn diff_of(seen: &[Value]) -> Option<Value> {
    seen.iter()
        .filter_map(|message| message["params"]["update"]["content"].as_array())
        .flatten()
        .find(|content| content["type"] == "diff")
        .cloned()
}

const BOTH: fn() -> Value = || json!({ "readTextFile": true, "writeTextFile": true });

/// A client declaring `fs`: a `read` is asked of the editor and returns the buffer's text, a
/// `write` goes out as `fs/write_text_file` with the full new text, and the finished card carries
/// the diff. Nothing lands on the disk.
///
/// Breaks if any of the three tools reaches the disk, the write is sent as anything but the whole
/// text, or the card has no diff.
#[tokio::test]
async fn an_editor_with_fs_is_asked_for_each_read_and_write_and_shown_the_diff() {
    // Absolute, because tools start from the process's folder rather than the session's
    let root = tempfile::tempdir().expect("temp dir");
    let absolute = root.path().join("src/lib.rs");
    let calls = read_and_write(&absolute.to_string_lossy());
    let mut editor = Editor::connect(root, BOTH(), calls).await;
    let mut seen = Vec::new();

    let read = editor.next_request(&mut seen).await;
    assert_eq!(read["method"], "fs/read_text_file");
    assert_eq!(read["params"]["path"], absolute.to_string_lossy().as_ref());
    editor.reply(&read, json!({ "result": { "content": "fn unsaved() {}\n" } })).await;

    // `write` reads the file first, for its line endings and its read-before-write check
    let preflight = editor.next_request(&mut seen).await;
    assert_eq!(preflight["method"], "fs/read_text_file");
    editor.reply(&preflight, json!({ "result": { "content": "fn unsaved() {}\n" } })).await;

    let write = editor.next_request(&mut seen).await;
    assert_eq!(write["method"], "fs/write_text_file");
    assert_eq!(write["params"]["path"], absolute.to_string_lossy().as_ref());
    assert_eq!(write["params"]["content"], "fn after() {}\n");
    editor.reply(&write, json!({ "result": null })).await;
    // the tool reads the file back after writing, to see what formatting left
    let reread = editor.next_request(&mut seen).await;
    assert_eq!(reread["method"], "fs/read_text_file");
    editor.reply(&reread, json!({ "result": { "content": "fn after() {}\n" } })).await;

    editor.until_prompt_answered(&mut seen).await;
    let diff = diff_of(&seen).expect("the finished write card carries a diff");
    assert_eq!(diff["path"], absolute.to_string_lossy().as_ref());
    assert_eq!(diff["oldText"], "fn unsaved() {}\n");
    assert_eq!(diff["newText"], "fn after() {}\n");
    assert!(!absolute.exists(), "nothing reached the disk");
}

/// A path the editor has no project for (`resource_not_found` on the read) is read from the disk and
/// written to the disk without asking the editor, which would refuse that write with an internal
/// error. The file lands on disk with the full text, and no diff is drawn since the editor never
/// held it.
///
/// Breaks if the fallback is dropped, if the write is sent to the editor (the next request would be
/// `fs/write_text_file`), or if the disk write is shown as the editor's.
#[tokio::test]
async fn a_path_the_editor_cannot_map_is_read_and_written_on_the_disk() {
    let root = tempfile::tempdir().expect("temp dir");
    let outside = root.path().join("outside.txt");
    std::fs::write(&outside, "on disk\n").expect("seed");
    let calls = vec![
        ("read", json!({ "path": outside.to_string_lossy() })),
        ("write", json!({ "path": outside.to_string_lossy(), "content": "rewritten\n" })),
    ];
    let mut editor = Editor::connect(root, BOTH(), calls).await;
    let mut seen = Vec::new();
    let not_found = json!({ "error": { "code": -32002, "message": "Resource not found" } });
    // read, write's preflight read, and the re-read, each answered "not mine"; the write itself
    // goes to the disk without a request
    for method in ["fs/read_text_file", "fs/read_text_file", "fs/read_text_file"] {
        let request = editor.next_request(&mut seen).await;
        assert_eq!(request["method"], method);
        editor.reply(&request, not_found.clone()).await;
    }
    editor.until_prompt_answered(&mut seen).await;
    assert_eq!(std::fs::read_to_string(&outside).expect("read back"), "rewritten\n");
    assert!(diff_of(&seen).is_none(), "the editor never held this file: {seen:?}");
}

/// A client that declared no `fs` is never asked for a file: the same calls read and write the disk.
///
/// Breaks if a seam is installed for a client without `fs`, which would send it requests it never
/// said it serves.
#[tokio::test]
async fn a_client_without_fs_reads_and_writes_the_disk_and_is_asked_nothing() {
    let root = tempfile::tempdir().expect("temp dir");
    let file = root.path().join("plain.txt");
    std::fs::write(&file, "before\n").expect("seed");
    let calls = vec![
        ("read", json!({ "path": file.to_string_lossy() })),
        ("write", json!({ "path": file.to_string_lossy(), "content": "after\n" })),
    ];
    let mut editor = Editor::connect(root, json!({}), calls).await;
    let mut seen = Vec::new();
    editor.until_prompt_answered(&mut seen).await;
    assert_eq!(std::fs::read_to_string(&file).expect("read back"), "after\n");
    assert!(diff_of(&seen).is_none(), "a disk session keeps its own card");
}

/// A new file is created through the editor. Zed answers the read of a file that doesn't exist yet
/// with an empty buffer, so `write` must not mistake that for an existing file it never read.
///
/// Breaks if the empty reply counts as "exists": the write is refused as a blind overwrite and
/// nothing is ever sent as `fs/write_text_file`. Also breaks if the card claims the file had old
/// text.
#[tokio::test]
async fn a_new_file_is_created_through_the_editor() {
    let root = tempfile::tempdir().expect("temp dir");
    let created = root.path().join("src/fresh.rs");
    let calls =
        vec![("write", json!({ "path": created.to_string_lossy(), "content": "fn new() {}\n" }))];
    let mut editor = Editor::connect(root, BOTH(), calls).await;
    let mut seen = Vec::new();

    let preflight = editor.next_request(&mut seen).await;
    assert_eq!(preflight["method"], "fs/read_text_file");
    editor.reply(&preflight, json!({ "result": { "content": "" } })).await;

    let write = editor.next_request(&mut seen).await;
    assert_eq!(write["method"], "fs/write_text_file");
    assert_eq!(write["params"]["content"], "fn new() {}\n");
    editor.reply(&write, json!({ "result": null })).await;
    let reread = editor.next_request(&mut seen).await;
    editor.reply(&reread, json!({ "result": { "content": "fn new() {}\n" } })).await;

    editor.until_prompt_answered(&mut seen).await;
    let diff = diff_of(&seen).expect("the card carries a diff for the new file");
    assert_eq!(diff["newText"], "fn new() {}\n");
    assert!(diff.get("oldText").is_none(), "a new file has no old text: {diff}");
}

/// Tests that run a real `sh` command, which Windows has no equivalent of here.
#[cfg(unix)]
mod streaming {
    use super::*;

    /// The `update` objects in `seen` for call `id`, in order.
    fn updates_of<'a>(seen: &'a [Value], id: &str) -> Vec<&'a Value> {
        let updates = seen.iter().map(|message| &message["params"]["update"]);
        updates.filter(|update| update["toolCallId"] == id).collect()
    }

    /// A `bash` that prints, waits, then prints again shows its first line in the card while it is
    /// still running, fenced `sh`, before the card ends.
    ///
    /// Pinned to the `tool_call_update` a running card sends. Breaks anywhere along the chain: the
    /// registry not asking for progress, dispatch not scoping the call, the runner not reporting, the
    /// projector dropping the chunk, or the translator not sending a running card's output.
    #[tokio::test]
    async fn a_running_bash_card_shows_its_output_before_it_ends() {
        let root = tempfile::tempdir().expect("temp dir");
        let command = "echo first; sleep 2; echo second";
        let calls = vec![("bash", json!({ "command": command }))];
        let mut editor = Editor::connect_with(root, json!({}), calls, true).await;
        let mut seen = Vec::new();
        answer_permission_requests(&mut editor, &mut seen).await;

        let updates = updates_of(&seen, "call-bash");
        let live: Vec<_> = updates.iter().filter(|u| u["status"] == "in_progress").collect();
        let first = live
            .iter()
            .find_map(|u| {
                u["content"][0]["content"]["text"].as_str().filter(|t| t.contains("first"))
            })
            .expect("a running card carried the output so far");
        assert_eq!(first, "```sh\nfirst\n```");
        let done = updates.last().expect("a closing card");
        assert_eq!(done["status"], "completed");
    }

    /// The same call on an engine that wasn't asked to stream shows nothing until it ends.
    ///
    /// Breaks if streaming is on for a registry that didn't ask (the other front-ends would see it).
    #[tokio::test]
    async fn a_bash_card_on_a_quiet_registry_shows_nothing_while_running() {
        let root = tempfile::tempdir().expect("temp dir");
        let calls = vec![("bash", json!({ "command": "echo first; sleep 1; echo second" }))];
        let mut editor = Editor::connect_with(root, json!({}), calls, false).await;
        let mut seen = Vec::new();
        answer_permission_requests(&mut editor, &mut seen).await;
        let updates = updates_of(&seen, "call-bash");
        let running_output = updates
            .iter()
            .filter(|u| u["status"] == "in_progress")
            .any(|u| u["content"].as_array().is_some_and(|content| !content.is_empty()));
        assert!(!running_output, "no output while running: {updates:?}");
    }

    /// Allows every approval prompt, then waits for the prompt's answer.
    async fn answer_permission_requests(editor: &mut Editor, seen: &mut Vec<Value>) {
        loop {
            let message = editor.next().await;
            let is_request = message.get("method").is_some() && message.get("id").is_some();
            if is_request && message["method"] == "session/request_permission" {
                let allow = message["params"]["options"]
                    .as_array()
                    .and_then(|options| options.iter().find(|o| o["kind"] == "allow_once"))
                    .map(|o| o["optionId"].clone())
                    .expect("an allow option");
                let outcome = json!({ "outcome": { "outcome": "selected", "optionId": allow } });
                editor.reply(&message, json!({ "result": outcome })).await;
                continue;
            }
            assert!(!is_request, "unexpected request: {message}");
            if message["id"] == 2 {
                return;
            }
            seen.push(message);
        }
    }
}
