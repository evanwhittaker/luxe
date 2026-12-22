//! History over the wire: `session/list` answers with the project's stored sessions, a page at a
//! time, and `initialize` says it can.

use super::*;

fn stored(n: usize) -> Vec<StoredSession> {
    (0..n)
        .map(|i| StoredSession {
            id: format!("id-{i}"),
            title: Some(format!("title {i}")),
            updated_at: 1_709_210_096 - i as i64 * 3_600,
            cwd: ROOT.into(),
        })
        .collect()
}

fn list(id: u64, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/list", "params": params })
}

/// Pinned to the whole answer a client reads: sessions newest first, each with the folder it was
/// started in, its title and an ISO 8601 time, and no cursor when everything fits.
#[tokio::test]
async fn list_answers_the_stored_sessions_newest_first() {
    let mut editor = Harness::start_with(stored(2));
    editor.send(list(1, json!({}))).await;
    assert_eq!(
        editor.next().await,
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "sessions": [
            { "sessionId": "id-0", "cwd": ROOT, "title": "title 0",
              "updatedAt": "2024-02-29T12:34:56Z" },
            { "sessionId": "id-1", "cwd": ROOT, "title": "title 1",
              "updatedAt": "2024-02-29T11:34:56Z" },
        ] } })
    );
}

/// A project with nothing stored lists nothing, and that is an answer, not an error.
#[tokio::test]
async fn list_with_nothing_stored_is_empty() {
    let mut editor = Harness::start();
    editor.send(list(1, json!({}))).await;
    assert_eq!(editor.next().await["result"], json!({ "sessions": [] }));
}

/// The cursor a page hands out fetches the next page, and the last page has none.
#[tokio::test]
async fn list_pages_with_the_cursor_it_hands_out() {
    let mut editor = Harness::start_with(stored(crate::cli::acp::history::PAGE_SIZE + 3));
    editor.send(list(1, json!({}))).await;
    let first = editor.next().await;
    assert_eq!(
        first["result"]["sessions"].as_array().expect("a list").len(),
        crate::cli::acp::history::PAGE_SIZE
    );
    let cursor = first["result"]["nextCursor"].clone();
    assert!(cursor.is_string(), "{first}");
    editor.send(list(2, json!({ "cursor": cursor }))).await;
    let second = editor.next().await;
    let ids: Vec<_> = second["result"]["sessions"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|session| session["sessionId"].as_str().expect("an id").to_string())
        .collect();
    assert_eq!(ids, ["id-50", "id-51", "id-52"]);
    assert_eq!(second["result"].get("nextCursor"), None);
}

/// A cursor luxe never handed out is refused as bad params, not read as the first page.
#[tokio::test]
async fn list_refuses_a_cursor_it_did_not_hand_out() {
    let mut editor = Harness::start_with(stored(3));
    editor.send(list(1, json!({ "cursor": "not-ours" }))).await;
    let reply = editor.next().await;
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
}

/// `cwd` filters by the project a session belongs to: a folder that is no part of it lists none.
#[tokio::test]
async fn list_for_a_folder_outside_the_project_is_empty() {
    let mut editor = Harness::start_with(stored(2));
    editor.send(list(1, json!({ "cwd": "/somewhere/else" }))).await;
    assert_eq!(editor.next().await["result"], json!({ "sessions": [] }));
}

async fn listed_for(sessions: Vec<StoredSession>, cwd: &str) -> Vec<String> {
    let mut editor = Harness::start_with(sessions);
    editor.send(list(1, json!({ "cwd": cwd }))).await;
    let reply = editor.next().await;
    let listed = reply["result"]["sessions"].as_array().expect("a list").clone();
    listed.iter().map(|s| s["sessionId"].as_str().expect("an id").to_string()).collect()
}

/// A session records the project it belongs to, not the folder the editor opened, so an editor
/// opened on a folder inside the project still sees the project's history. Breaks if the match is
/// exact equality, which leaves a subfolder workspace with an empty history.
#[tokio::test]
async fn a_folder_inside_the_project_lists_its_sessions() {
    assert_eq!(listed_for(stored(2), "/work/app/sub/dir").await, ["id-0", "id-1"]);
}

/// A folder that only shares a name prefix with the project (`/work/app2`) isn't inside it: the
/// match is on whole path components. Breaks if it is a string prefix.
#[tokio::test]
async fn a_folder_with_a_similar_name_is_not_inside_the_project() {
    assert!(listed_for(stored(2), "/work/app2").await.is_empty());
}

/// `initialize` tells the editor it can list, which is what makes it show a history.
#[tokio::test]
async fn initialize_advertises_listing() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {} } }))
        .await;
    let capabilities = editor.next().await["result"]["agentCapabilities"].clone();
    assert_eq!(capabilities["sessionCapabilities"]["list"], json!({}));
}

fn close(id: u64, session: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/close",
        "params": { "sessionId": session } })
}

/// `initialize` tells the editor it can close a session, which is what makes it offer to.
#[tokio::test]
async fn initialize_advertises_closing() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {} } }))
        .await;
    let capabilities = editor.next().await["result"]["agentCapabilities"].clone();
    assert_eq!(capabilities["sessionCapabilities"]["close"], json!({}));
}

/// Closing an idle session closes its engine and answers with an empty result.
#[tokio::test]
async fn close_closes_the_engine_and_answers() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(close(2, "s1")).await;
    assert!(matches!(editor.action().await, Action::Close));
    assert_eq!(editor.next().await, json!({ "jsonrpc": "2.0", "id": 2, "result": {} }));
}

/// A closed session is gone: a prompt to it is the unknown session it now is.
#[tokio::test]
async fn a_closed_session_takes_no_more_prompts() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(close(2, "s1")).await;
    editor.action().await;
    editor.next().await;
    editor.prompt(3, "hello").await;
    assert_eq!(editor.next().await["error"]["code"], -32002);
}

/// Closing a session that isn't open is the unknown-session error, like any other request for one.
#[tokio::test]
async fn closing_an_unknown_session_is_refused() {
    let mut editor = Harness::start();
    editor.send(close(1, "nope")).await;
    assert_eq!(editor.next().await["error"]["code"], -32002);
}

/// v1 says close works as `session/cancel` does first: the prompt in flight ends `cancelled`, and
/// the engine is told to cancel before it is closed.
#[tokio::test]
async fn closing_a_running_session_cancels_its_prompt() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.prompt(2, "go").await;
    editor.action().await;
    editor.send(close(3, "s1")).await;
    assert!(matches!(editor.action().await, Action::Cancel));
    assert!(matches!(editor.action().await, Action::Close));
    let first = editor.next().await;
    let second = editor.next().await;
    let (prompt, closed) = if first["id"] == 2 { (first, second) } else { (second, first) };
    assert_eq!(prompt["result"]["stopReason"], "cancelled", "{prompt}");
    assert_eq!(closed, json!({ "jsonrpc": "2.0", "id": 3, "result": {} }));
}

fn resume(id: u64, session: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/resume",
        "params": { "sessionId": session, "cwd": ROOT, "mcpServers": [] } })
}

/// `initialize` tells the editor it can resume.
#[tokio::test]
async fn initialize_advertises_resuming() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {} } }))
        .await;
    let capabilities = editor.next().await["result"]["agentCapabilities"].clone();
    assert_eq!(capabilities["sessionCapabilities"]["resume"], json!({}));
}

/// Resuming opens the stored session by its id, answers with the pickers as `session/new` does,
/// and replays nothing, though the engine reports the conversation it opened: the answer is the
/// first thing on the wire, and what follows the commands is only what happens next. Breaks if
/// resume replays as load does.
#[tokio::test]
async fn resume_opens_the_stored_session_without_replaying_it() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(loaded("id-0", &[("user", "old words"), ("assistant", "old reply")])).await;
    editor.send(resume(1, "id-0")).await;
    let reply = editor.next().await;
    assert_eq!(reply["id"], 1, "the first thing on the wire is the answer: {reply}");
    assert_eq!(reply["result"]["modes"]["currentModeId"], "build", "{reply}");
    assert!(reply["result"]["configOptions"].is_array(), "{reply}");
    let commands = editor.next().await;
    assert_eq!(commands["params"]["update"]["sessionUpdate"], "available_commands_update");
    assert_eq!(*editor.asked.lock().expect("unpoisoned"), [Some("id-0".to_string())]);
    editor.emit(Event::TokenDelta { block: 0, delta: "next".into() }).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "next");
}

/// A resumed session is a live one: it takes prompts, and closes like any other.
#[tokio::test]
async fn a_resumed_session_takes_prompts() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.send(resume(1, "id-0")).await;
    editor.next().await;
    editor.next().await;
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/prompt",
            "params": { "sessionId": "id-0", "prompt": [{ "type": "text", "text": "hi" }] } }))
        .await;
    assert!(matches!(editor.action().await, Action::SubmitUserMessage { .. }));
}

/// A session another luxe has open is refused with the message `--resume` gives, as an error the
/// editor can show; nothing is registered, so it can be tried again once the other one closes.
#[tokio::test]
async fn resume_of_a_session_open_elsewhere_is_refused_with_the_reason() {
    let reason = RpcError::invalid_params().data(Value::String(
        "session id-0 is already open in another luxe (process 42, in /work/app). Carry on \
         there, or close it there first"
            .into(),
    ));
    let mut editor = Harness::start_as("id-0", stored(1), Some(reason));
    editor.send(resume(1, "id-0")).await;
    let reply = editor.next().await;
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert!(
        reply["error"]["data"].as_str().expect("a reason").contains("already open in another luxe"),
        "{reply}"
    );
    editor.prompt(2, "hello").await;
    assert_eq!(editor.next().await["error"]["code"], -32002);
}

/// Opening the same session twice over one connection is refused, naming this connection: the
/// claim is this process's own, so the store wouldn't object.
#[tokio::test]
async fn resume_of_a_session_already_open_here_is_refused() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.send(resume(1, "id-0")).await;
    editor.next().await;
    editor.next().await;
    editor.send(resume(2, "id-0")).await;
    let reply = editor.next().await;
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert!(reply["error"]["data"].as_str().expect("a reason").contains("already open here"));
    assert_eq!(editor.asked.lock().expect("unpoisoned").len(), 1, "no second engine was started");
}

fn load(id: u64, session: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/load",
        "params": { "sessionId": session, "cwd": ROOT, "mcpServers": [] } })
}

/// What the engine reports once it has opened a stored session: its active path.
fn loaded(session: &str, messages: &[(&str, &str)]) -> Event {
    let messages = messages
        .iter()
        .enumerate()
        .map(|(n, (role, text))| {
            let entry = json!({ "id": format!("e{n}"), "parent_id": null, "ts": 1,
                "kind": { "kind": "message", "data": { "role": role,
                    "content": [{ "type": "text", "content": text }] } } });
            let entry: luxe_core::session::Entry = serde_json::from_value(entry).expect("entry");
            match entry.kind {
                luxe_core::session::EntryKind::Message(message) => {
                    luxe_core::event::SessionMessage { entry_id: entry.id, message }
                }
                other => panic!("{other:?}"),
            }
        })
        .collect();
    Event::SessionLoaded { session_id: session.into(), messages }
}

/// `initialize` tells the editor it can load a session, which is what makes it offer history.
#[tokio::test]
async fn initialize_advertises_loading() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {} } }))
        .await;
    let capabilities = editor.next().await["result"]["agentCapabilities"].clone();
    assert_eq!(capabilities["loadSession"], true);
}

/// v1 has the agent stream the history as updates and *then* answer: the replayed messages come
/// first, in order, and the response closes the load, followed by the commands and live updates.
#[tokio::test]
async fn load_replays_the_conversation_then_answers() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(loaded("id-0", &[("user", "fix the build"), ("assistant", "done")])).await;
    editor.send(load(1, "id-0")).await;
    let first = editor.next().await;
    assert_eq!(first["method"], "session/update");
    assert_eq!(first["params"]["sessionId"], "id-0");
    assert_eq!(first["params"]["update"]["sessionUpdate"], "user_message_chunk");
    assert_eq!(first["params"]["update"]["content"]["text"], "fix the build");
    let second = editor.next().await;
    assert_eq!(second["params"]["update"]["sessionUpdate"], "agent_message_chunk");
    assert_eq!(second["params"]["update"]["content"]["text"], "done");
    let reply = editor.next().await;
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["result"]["modes"]["currentModeId"], "build", "{reply}");
    let commands = editor.next().await;
    assert_eq!(commands["params"]["update"]["sessionUpdate"], "available_commands_update");
    assert_eq!(*editor.asked.lock().expect("unpoisoned"), [Some("id-0".to_string())]);
}

/// A loaded session is a live one afterwards: events after the replay reach the editor.
#[tokio::test]
async fn a_loaded_session_carries_on_live() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(loaded("id-0", &[("user", "hi")])).await;
    editor.send(load(1, "id-0")).await;
    editor.next().await;
    editor.next().await;
    editor.next().await;
    editor.emit(Event::TokenDelta { block: 0, delta: "later".into() }).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "later");
}

/// A session with nothing said still loads: an empty history, then the answer.
#[tokio::test]
async fn load_of_an_empty_session_just_answers() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(loaded("id-0", &[])).await;
    editor.send(load(1, "id-0")).await;
    assert_eq!(editor.next().await["id"], 1);
}

/// What the engine reported before the load (a state report, a notice) still reaches the editor
/// after it, in order, rather than being swallowed while the history was waited for.
#[tokio::test]
async fn what_came_before_the_load_is_not_lost() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(Event::Notice("heads up".into())).await;
    editor.emit(loaded("id-0", &[("user", "hi")])).await;
    editor.send(load(1, "id-0")).await;
    editor.next().await;
    assert_eq!(editor.next().await["id"], 1);
    editor.next().await;
    let notice = editor.next().await;
    assert_eq!(notice["params"]["update"]["content"]["text"], "\n\nheads up\n\n");
}

/// A session open elsewhere is refused for load as for resume, with the reason.
#[tokio::test]
async fn load_of_a_session_open_elsewhere_is_refused_with_the_reason() {
    let reason = RpcError::invalid_params()
        .data(Value::String("session id-0 is already open in another luxe".into()));
    let mut editor = Harness::start_as("id-0", stored(1), Some(reason));
    editor.send(load(1, "id-0")).await;
    let reply = editor.next().await;
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert!(reply["error"]["data"].as_str().expect("a reason").contains("already open"));
}

/// Loading a session already open here is refused, as resuming one is.
#[tokio::test]
async fn load_of_a_session_already_open_here_is_refused() {
    let mut editor = Harness::start_as("id-0", stored(1), None);
    editor.emit(loaded("id-0", &[])).await;
    editor.send(load(1, "id-0")).await;
    editor.next().await;
    editor.next().await;
    editor.send(load(2, "id-0")).await;
    assert!(editor.next().await["error"]["data"]
        .as_str()
        .expect("why")
        .contains("already open here"));
}

/// An engine that never reports a conversation doesn't hang the load: after the wait it is
/// answered with an empty history, and what the engine did send still reaches the pump.
#[tokio::test(start_paused = true)]
async fn an_engine_that_reports_no_history_is_answered_without_one() {
    let (events, stream) = mpsc::channel(4);
    events.send(Event::Notice("early".into())).await.expect("open");
    let (mut rejoined, history) = crate::cli::acp::session::history_of(stream).await;
    assert!(history.is_empty());
    assert!(matches!(rejoined.recv().await, Some(Event::Notice(text)) if text == "early"));
}

/// An engine whose stream ends before it reports anything is answered without a history too.
#[tokio::test]
async fn an_engine_that_ends_without_a_history_is_answered_without_one() {
    let (events, stream) = mpsc::channel(4);
    drop(events);
    let (mut rejoined, history) = crate::cli::acp::session::history_of(stream).await;
    assert!(history.is_empty());
    assert!(rejoined.recv().await.is_none());
}

fn conversation_of_one() -> Vec<luxe_core::event::SessionMessage> {
    match loaded("id-0", &[("user", "hi")]) {
        Event::SessionLoaded { messages, .. } => messages,
        other => panic!("{other:?}"),
    }
}

/// An engine that takes a few seconds to open a long session is waited for: the history arrives
/// after a delay inside the wait, and is the history that is replayed. Breaks if the wait is cut
/// short, which would answer a slow load with an empty conversation.
#[tokio::test(start_paused = true)]
async fn a_slow_engine_is_waited_for() {
    let (events, stream) = mpsc::channel(4);
    let messages = conversation_of_one();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let _ = events.send(Event::SessionLoaded { session_id: "id-0".into(), messages }).await;
    });
    let (_, history) = crate::cli::acp::session::history_of(stream).await;
    assert_eq!(history.len(), 1);
}

/// An engine that reports nothing for longer than any load takes is given up on, not waited for
/// an hour: the editor is left waiting on the answer meanwhile.
#[tokio::test(start_paused = true)]
async fn an_engine_that_is_too_slow_is_given_up_on() {
    let (events, stream) = mpsc::channel(4);
    let messages = conversation_of_one();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(600)).await;
        let _ = events.send(Event::SessionLoaded { session_id: "id-0".into(), messages }).await;
    });
    let (_, history) = crate::cli::acp::session::history_of(stream).await;
    assert!(history.is_empty());
}

/// After `/new` the thread's engine holds a different luxe session than the id the thread was
/// opened with. Opening that one again, by load or by resume, would start a second engine on the
/// same log, and this process's own claim wouldn't object, so it is refused as open here.
/// Breaks if "open here" is judged by thread ids alone.
#[tokio::test]
async fn the_session_a_thread_moved_to_with_new_is_open_here() {
    for method in [load as fn(u64, &str) -> Value, resume] {
        let mut editor = Harness::start();
        editor.open_session().await;
        editor.send(super::commands::compact_prompt(2, "/new")).await;
        assert!(matches!(editor.action().await, Action::NewSession));
        editor.emit(Event::SessionLoaded { session_id: "s2".into(), messages: vec![] }).await;
        editor.next().await;
        editor.emit(Event::CommandFinished).await;
        editor.next().await;
        editor.send(method(3, "s2")).await;
        let reply = editor.next().await;
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
        let reason = reply["error"]["data"].as_str().expect("a reason");
        assert!(reason.contains("already open here"), "{reason}");
        assert_eq!(editor.asked.lock().expect("unpoisoned").len(), 1, "no second engine");
    }
}

/// The id a thread was opened with stays the editor's name for it after `/new`, so a session
/// with that id can't be opened as a second thread: the two would share one name and the first
/// would be orphaned with its engine still running. Breaks if only the held session is checked.
#[tokio::test]
async fn the_id_of_an_open_thread_stays_taken_after_new() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(super::commands::compact_prompt(2, "/new")).await;
    assert!(matches!(editor.action().await, Action::NewSession));
    editor.emit(Event::SessionLoaded { session_id: "s2".into(), messages: vec![] }).await;
    editor.next().await;
    editor.emit(Event::CommandFinished).await;
    editor.next().await;
    editor.send(resume(3, "s1")).await;
    let reply = editor.next().await;
    assert!(reply["error"]["data"].as_str().expect("a reason").contains("already open here"));
    assert_eq!(editor.asked.lock().expect("unpoisoned").len(), 1);
}

fn initialize(id: u64) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "initialize",
        "params": { "protocolVersion": 1, "clientCapabilities": {} } })
}

/// Reading the stored sessions is disk work, however slow: it runs on a thread meant for blocking
/// work, so even a runtime with a single thread keeps serving other requests meanwhile instead of
/// holding every thread's cancels and prompts behind a list. Breaks if the scan runs on the
/// runtime's own thread.
#[tokio::test]
async fn a_slow_list_does_not_hold_up_other_requests() {
    let mut editor = Harness::start_with(stored(2));
    editor.scan_gate.store(true, std::sync::atomic::Ordering::SeqCst);
    editor.send(list(1, json!({}))).await;
    // Give the scan its turn to start, then ask for something else while it is still waiting
    tokio::time::sleep(Duration::from_millis(100)).await;
    editor.send(initialize(2)).await;
    let waited = tokio::time::timeout(Duration::from_millis(500), editor.next()).await;
    let reply = waited.expect("an answer while the scan waits: the loop was stuck behind it");
    assert_eq!(reply["id"], 2, "{reply}");
    editor.scan_gate.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(editor.next().await["id"], 1);
}

/// Closing waits for the engine to wind down, up to its grace period: other requests are served
/// meanwhile, and the close answers when the engine is done. Breaks if the close is awaited on
/// the loop that routes requests.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_close_does_not_hold_up_other_requests() {
    let mut editor = Harness::start();
    editor.open_session().await;
    // The engine isn't taking actions, so telling it to close has to wait
    for _ in 0..16 {
        editor
            .send(json!({ "jsonrpc": "2.0", "method": "session/cancel",
                "params": { "sessionId": "s1" } }))
            .await;
    }
    editor.send(close(2, "s1")).await;
    editor.send(initialize(3)).await;
    assert_eq!(editor.next().await["id"], 3);
    // The engine starts taking actions again, and the close goes through
    while let Ok(Some(_)) =
        tokio::time::timeout(Duration::from_millis(100), editor.actions.recv()).await
    {}
    assert_eq!(editor.next().await["id"], 2);
}
