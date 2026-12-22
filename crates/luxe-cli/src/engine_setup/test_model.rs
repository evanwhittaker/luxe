//! Test model — a loopback model server and the turn that drives an engine against it, so a test
//! can build an engine the way a front-end does and watch what a real turn sends.

use std::io::{Read, Write};

use luxe_core::event::Event;

use super::{AgentSettings, EngineHandle};
use crate::engine_setup::CliOverrides;

/// Serves two replies to a model client in turn, each as one server-sent stream: a `bash` call,
/// then a closing message. Returns the port.
pub(crate) fn serve_a_bash_call_then_a_reply(command: &str) -> u16 {
    let arguments = serde_json::json!({ "command": command }).to_string();
    let call = serde_json::json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [{
        "index": 0, "id": "call_bash", "type": "function",
        "function": { "name": "bash", "arguments": arguments } }] } }] });
    let finish = r#"{"choices":[{"index":0,"finish_reason":"tool_calls"}]}"#;
    let text = r#"{"choices":[{"index":0,"delta":{"content":"done"}}]}"#;
    let stop = r#"{"choices":[{"index":0,"finish_reason":"stop"}]}"#;
    let replies = [
        format!("data: {call}\n\ndata: {finish}\n\ndata: [DONE]\n\n"),
        format!("data: {text}\n\ndata: {stop}\n\ndata: [DONE]\n\n"),
    ];
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for body in replies {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let mut seen = Vec::new();
            let mut chunk = [0u8; 8192];
            while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => seen.extend_from_slice(&chunk[..read]),
                }
            }
            // The body follows the head; read what its length says is still to come
            let head = String::from_utf8_lossy(&seen).to_string();
            let wanted = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok()
                })
                .unwrap_or(0usize);
            let have = seen.len() - head.find("\r\n\r\n").map_or(0, |at| at + 4);
            let mut rest = vec![0u8; wanted.saturating_sub(have)];
            let _ = socket.read_exact(&mut rest);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
            );
            let _ = socket.write_all(reply.as_bytes());
        }
    });
    port
}

/// Settings for a project in `root` that talk to the loopback model on `port`.
///
/// The provider has no catalog entry and no config, so it speaks chat completions, which is what
/// the loopback server answers.
pub(crate) fn settings_for(root: &std::path::Path, port: u16) -> AgentSettings {
    let cli = CliOverrides {
        provider: Some("loopback".into()),
        model: Some("test-model".into()),
        api_key: Some("test-key".into()),
        base_url: Some(format!("http://127.0.0.1:{port}/v1")),
    };
    let mut settings = AgentSettings::resolve(root.to_path_buf(), cli);
    settings.state_root = root.to_path_buf();
    settings
}

/// The `ToolProgress` events of one turn on `handle`, which says "go" and runs to its end.
pub(crate) async fn progress_of_a_turn(mut handle: EngineHandle) -> Vec<Event> {
    let message = luxe_core::engine::Action::SubmitUserMessage {
        content: "go".into(),
        images: vec![],
        remediation: None,
    };
    handle.actions.send(message).await.expect("the engine is listening");
    let mut seen = Vec::new();
    let deadline = std::time::Duration::from_secs(30);
    while let Ok(Some(event)) = tokio::time::timeout(deadline, handle.events.recv()).await {
        let ended = matches!(event, Event::TurnEnded { .. });
        seen.push(event);
        if ended {
            break;
        }
    }
    seen.into_iter().filter(|event| matches!(event, Event::ToolProgress { .. })).collect()
}

/// The `(call id, chunk)` of each progress event.
pub(crate) fn chunks_of(progress: &[Event]) -> Vec<(&str, &str)> {
    progress
        .iter()
        .filter_map(|event| match event {
            Event::ToolProgress { call_id, chunk } => Some((call_id.as_str(), chunk.as_str())),
            _ => None,
        })
        .collect()
}

/// Runs `turn` on a runtime of its own, in a project in a temp dir and with the environment
/// isolated, against a loopback model that asks for `echo streamed; sleep 1` and then replies.
///
/// The environment lock is held on this thread for the whole run: `resolve` and the engine read
/// process-global settings, and the lock is a blocking one, so it can't be held by an async test.
pub(crate) fn in_isolation<F, Fut, T>(turn: F) -> T
where
    F: FnOnce(std::path::PathBuf, u16) -> Fut,
    Fut: std::future::Future<Output = T>,
{
    use super::test_env::{isolated_env, ENV_LOCK};

    let _guard = ENV_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _home = isolated_env();
    let project = tempfile::tempdir().expect("a temp dir");
    let port = serve_a_bash_call_then_a_reply("echo streamed; sleep 1");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    runtime.block_on(turn(project.path().to_path_buf(), port))
}
