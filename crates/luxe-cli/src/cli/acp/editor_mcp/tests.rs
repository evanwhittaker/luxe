use super::*;
use serde_json::json;

/// The servers an editor's `session/new` carries, read as ACP reads them.
fn servers(list: serde_json::Value) -> Vec<McpServer> {
    serde_json::from_value(list).expect("ACP mcpServers")
}

/// A stdio server, as Zed sends one: no `type`, and `env` as name and value pairs.
///
/// Breaks if the command, its arguments or its environment are dropped on the way, or if the
/// server isn't marked as the editor's, which is what keeps its values from being expanded.
#[test]
fn a_stdio_server_keeps_its_command_arguments_and_environment() {
    let configs = from_editor(servers(json!([{
        "name": "dbhub",
        "command": "/usr/bin/npx",
        "args": ["@bytebase/dbhub", "--config", "/home/me/dbhub.toml"],
        "env": [{ "name": "LOG_LEVEL", "value": "warn" }]
    }])));
    let [config] = configs.as_slice() else { panic!("one server, got {configs:?}") };
    assert_eq!((config.id.as_str(), config.name.as_str()), ("dbhub", "dbhub"));
    assert!(config.enabled && config.from_editor);
    let McpTransport::Stdio { command, args, env, .. } = &config.transport else {
        panic!("stdio, got {:?}", config.transport)
    };
    assert_eq!(command, "/usr/bin/npx");
    assert_eq!(args, &["@bytebase/dbhub", "--config", "/home/me/dbhub.toml"]);
    assert_eq!(env.get("LOG_LEVEL").map(String::as_str), Some("warn"));
}

/// An HTTP server keeps its address and headers.
#[test]
fn an_http_server_keeps_its_url_and_headers() {
    let configs = from_editor(servers(json!([{
        "type": "http",
        "name": "asana",
        "url": "https://mcp.asana.com/mcp",
        "headers": [{ "name": "X-Team", "value": "core" }]
    }])));
    let [config] = configs.as_slice() else { panic!("one server, got {configs:?}") };
    assert!(config.from_editor);
    assert!(
        matches!(&config.transport, McpTransport::HttpSse { url } if url == "https://mcp.asana.com/mcp")
    );
    assert_eq!(config.headers.get("X-Team").map(String::as_str), Some("core"));
}

/// luxe doesn't declare SSE, so an SSE server an editor sends anyway is left out, not misread as
/// the streamable HTTP luxe does speak.
#[test]
fn an_sse_server_is_left_out() {
    let configs = from_editor(servers(json!([{
        "type": "sse", "name": "old", "url": "https://example.com/sse", "headers": []
    }])));
    assert!(configs.is_empty(), "got {configs:?}");
}

/// An editor names servers as it likes; luxe's ids are plain, since they reach the model and the
/// `@` picker.
#[test]
fn a_name_becomes_a_plain_id() {
    assert_eq!(plain_id("GitHub Issues"), "GitHub-Issues");
    assert_eq!(plain_id("db.prod_1"), "db.prod_1", "what's already plain is kept");
    assert_eq!(plain_id(""), "editor");
    assert_eq!(plain_id(&"x".repeat(80)).len(), 64);
}

/// Two names that come out as one id keep the first: a second would shadow it in every call.
#[test]
fn a_second_server_with_the_same_id_is_left_out() {
    let configs = from_editor(servers(json!([
        { "name": "my db", "command": "first", "args": [], "env": [] },
        { "name": "my-db", "command": "second", "args": [], "env": [] }
    ])));
    let commands: Vec<_> = configs
        .iter()
        .map(|config| match &config.transport {
            McpTransport::Stdio { command, .. } => command.as_str(),
            McpTransport::HttpSse { url } => url.as_str(),
        })
        .collect();
    assert_eq!(commands, ["first"]);
}

/// A credential an editor hands over is scrubbed from what luxe shows and logs, like one luxe
/// reads itself; a value under a name that marks nothing secret isn't, since scrubbing a path
/// or a level would garble output for nothing.
#[test]
fn credentials_are_scrubbed_and_plain_values_are_not() {
    from_editor(servers(json!([
        { "name": "s", "command": "c", "args": [], "env": [
            { "name": "GITHUB_TOKEN", "value": "env-secret-4c1a9e" },
            { "name": "LOG_FORMAT", "value": "env-plain-7d02b3" }
        ] },
        { "type": "http", "name": "h", "url": "https://example.com/mcp", "headers": [
            { "name": "X-Api", "value": "header-secret-93fe1c" }
        ] }
    ])));
    let shown = luxe_core::redact::process_secrets()
        .redact("env-secret-4c1a9e env-plain-7d02b3 header-secret-93fe1c");
    assert!(!shown.contains("env-secret-4c1a9e"), "{shown}");
    assert!(!shown.contains("header-secret-93fe1c"), "{shown}");
    assert!(shown.contains("env-plain-7d02b3"), "{shown}");
}

/// Each mark on its own names a secret, and a name with none doesn't.
#[test]
fn names_that_mark_a_secret() {
    for name in ["API_KEY", "GH_TOKEN", "CLIENT_SECRET", "PGPASSWORD", "AUTH_HEADER", "DB_DSN"] {
        assert!(names_a_secret(name), "{name}");
    }
    for name in ["LOG_LEVEL", "HOME", "NODE_ENV", "READONLY"] {
        assert!(!names_a_secret(name), "{name}");
    }
}
