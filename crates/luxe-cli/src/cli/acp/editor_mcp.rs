//! Editor MCP servers — the servers an editor hands luxe with a session, as luxe server configs.
//!
//! ACP's `session/new`, `session/load` and `session/resume` carry the MCP servers the editor's
//! user set up, so a server configured once in the editor reaches luxe's `mcp` tool without being
//! configured twice. The editor vouches for them as your own config does: Zed starts a project's
//! servers only in a folder you trust. Their calls still go through the permission engine.

use std::collections::HashMap;

use agent_client_protocol_schema::v1::{McpServer, McpServerHttp, McpServerStdio};
use luxe_core::mcp_client::{is_plain_name, McpServerConfig, McpTransport};

/// The id of a server whose name has nothing luxe can keep.
const FALLBACK_ID: &str = "editor";

/// Parts of an environment variable's name that mark its value as a credential.
const SECRET_MARKS: [&str; 7] = ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "AUTH", "DSN"];

/// The servers in `servers` luxe can reach, as configs. The first of two that share an id wins,
/// since the second would shadow it in every call.
pub(super) fn from_editor(servers: Vec<McpServer>) -> Vec<McpServerConfig> {
    let mut configs: Vec<McpServerConfig> = Vec::new();
    for config in servers.into_iter().filter_map(config_of) {
        if configs.iter().any(|kept| kept.id == config.id) {
            tracing::warn!(server = %config.id, "acp: two editor MCP servers share an id; using the first");
            continue;
        }
        configs.push(config);
    }
    configs
}

/// `server` as a config, or `None` for a transport luxe didn't declare.
fn config_of(server: McpServer) -> Option<McpServerConfig> {
    match server {
        McpServer::Stdio(stdio) => Some(stdio_config(stdio)),
        McpServer::Http(http) => Some(http_config(http)),
        McpServer::Sse(sse) => {
            tracing::warn!(server = %sse.name, "acp: skipping an editor MCP server over SSE, which luxe doesn't speak");
            None
        }
        _ => {
            tracing::warn!("acp: skipping an editor MCP server over a transport luxe doesn't know");
            None
        }
    }
}

fn stdio_config(server: McpServerStdio) -> McpServerConfig {
    let env: HashMap<String, String> =
        server.env.into_iter().map(|variable| (variable.name, variable.value)).collect();
    env.iter()
        .filter(|(name, _)| names_a_secret(name))
        .for_each(|(_, value)| luxe_core::redact::process_secrets().add(value));
    let command = server.command.to_string_lossy().into_owned();
    let transport = McpTransport::Stdio { command, args: server.args, cwd: None, env };
    editor_config(&server.name, transport, HashMap::new())
}

/// Every header value is scrubbed: an editor sends headers to sign a server in.
fn http_config(server: McpServerHttp) -> McpServerConfig {
    let headers: HashMap<String, String> =
        server.headers.into_iter().map(|header| (header.name, header.value)).collect();
    headers.values().for_each(|value| luxe_core::redact::process_secrets().add(value));
    editor_config(&server.name, McpTransport::HttpSse { url: server.url }, headers)
}

fn editor_config(
    name: &str,
    transport: McpTransport,
    headers: HashMap<String, String>,
) -> McpServerConfig {
    McpServerConfig {
        id: plain_id(name),
        name: name.to_string(),
        transport,
        enabled: true,
        headers,
        from_editor: true,
        ..McpServerConfig::default()
    }
}

/// `name` as a server id luxe can show: anything outside `[A-Za-z0-9._-]` becomes a dash, cut
/// to 64 characters.
fn plain_id(name: &str) -> String {
    let keep = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let id: String = name.chars().map(|c| if keep(c) { c } else { '-' }).take(64).collect();
    match is_plain_name(&id) {
        true => id,
        false => FALLBACK_ID.to_string(),
    }
}

/// Whether an environment variable called `name` holds a credential. Only those are scrubbed:
/// scrubbing a path or a log level would garble output for nothing.
fn names_a_secret(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    SECRET_MARKS.iter().any(|mark| name.contains(mark))
}

#[cfg(test)]
mod tests;
