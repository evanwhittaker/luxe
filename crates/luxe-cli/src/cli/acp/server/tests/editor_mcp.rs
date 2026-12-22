//! The MCP servers an editor sends with a session reach the engine that session starts.

use super::*;

/// The servers Zed's `agent_servers::acp` sends: one stdio, one HTTP.
fn editor_servers() -> Value {
    json!([
        { "name": "dbhub", "command": "/usr/bin/npx", "args": ["@bytebase/dbhub"],
          "env": [{ "name": "LOG_LEVEL", "value": "warn" }] },
        { "type": "http", "name": "asana", "url": "https://mcp.asana.com/mcp",
          "headers": [{ "name": "X-Team", "value": "core" }] }
    ])
}

/// `initialize` declares HTTP, which is what lets an editor send an HTTP server at all; stdio
/// needs no flag. Not SSE: luxe speaks streamable HTTP, not the older SSE transport.
#[tokio::test]
async fn initialize_declares_http_mcp_servers_and_not_sse() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "protocolVersion": 1, "clientCapabilities": {} } }))
        .await;
    let capabilities = editor.next().await["result"]["agentCapabilities"].clone();
    assert_eq!(capabilities["mcpCapabilities"], json!({ "http": true, "sse": false }));
}

/// A new session starts its engine with the editor's servers.
#[tokio::test]
async fn a_new_session_brings_the_editors_servers() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": ROOT, "mcpServers": editor_servers() } }))
        .await;
    assert_eq!(editor.next().await["result"]["sessionId"], "s1");
    assert_eq!(*editor.servers.lock().expect("unpoisoned"), [vec!["dbhub", "asana"]]);
}

/// A resumed session does too: the engine is new, so the servers must come with it again.
#[tokio::test]
async fn a_resumed_session_brings_the_editors_servers() {
    let mut editor = Harness::start_as("id-0", Vec::new(), None);
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/resume",
            "params": { "sessionId": "id-0", "cwd": ROOT, "mcpServers": editor_servers() } }))
        .await;
    assert_eq!(editor.next().await["id"], 1);
    assert_eq!(*editor.servers.lock().expect("unpoisoned"), [vec!["dbhub", "asana"]]);
}

/// And a loaded one, which answers once it has replayed what the engine reports.
#[tokio::test]
async fn a_loaded_session_brings_the_editors_servers() {
    let mut editor = Harness::start_as("id-0", Vec::new(), None);
    editor.emit(Event::SessionLoaded { session_id: "id-0".into(), messages: Vec::new() }).await;
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/load",
            "params": { "sessionId": "id-0", "cwd": ROOT, "mcpServers": editor_servers() } }))
        .await;
    assert_eq!(editor.next().await["id"], 1);
    assert_eq!(*editor.servers.lock().expect("unpoisoned"), [vec!["dbhub", "asana"]]);
}
