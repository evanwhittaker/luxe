//! Server answers — the handshake and the session list, which read no session's state.

use std::path::{Path, PathBuf};

use agent_client_protocol_schema::v1::{
    AgentCapabilities, AuthMethod, AuthMethodTerminal, Error as RpcError, Implementation,
    InitializeResponse, ListSessionsRequest, ListSessionsResponse, McpCapabilities,
    PromptCapabilities, SessionCapabilities, SessionCloseCapabilities, SessionListCapabilities,
    SessionResumeCapabilities,
};
use agent_client_protocol_schema::ProtocolVersion;
use serde_json::Value;

use super::super::history::{self, StoredSession};

/// luxe's side of the handshake, for an editor whose `initialize` carried `params`. Protocol 1
/// whatever the editor asks for: it's the version luxe speaks, and the editor decides whether that
/// will do.
pub(super) fn initialize_response(params: &Value) -> InitializeResponse {
    let prompts = PromptCapabilities::new().image(true).embedded_context(true);
    let sessions = SessionCapabilities::new()
        .list(SessionListCapabilities::new())
        .resume(SessionResumeCapabilities::new())
        .close(SessionCloseCapabilities::new());
    // Streamable HTTP, luxe-mcp's transport; stdio needs no flag, and SSE is the older transport
    let mcp = McpCapabilities::new().http(true);
    let capabilities = AgentCapabilities::new()
        .load_session(true)
        .prompt_capabilities(prompts)
        .mcp_capabilities(mcp)
        .session_capabilities(sessions);
    InitializeResponse::new(ProtocolVersion::V1)
        .agent_capabilities(capabilities)
        .auth_methods(runs_terminal_sign_in(params).then(sign_in).into_iter().collect())
        .agent_info(
            Implementation::new("luxe", env!("CARGO_PKG_VERSION")).title("luxe".to_string()),
        )
}

/// Whether the editor can run a terminal sign-in, the only kind v1 lets luxe offer it then.
///
/// `_meta.terminal-auth` is the flag from before `auth.terminal`. Zed still sends both, and the ACP
/// Registry's listing check sends only the old one.
fn runs_terminal_sign_in(params: &Value) -> bool {
    let capabilities = &params["clientCapabilities"];
    capabilities["auth"]["terminal"] == true || capabilities["_meta"]["terminal-auth"] == true
}

/// How you sign luxe in from an editor: the editor runs luxe's own command plus `auth login` in a
/// terminal. A terminal method because luxe's sign-in is interactive (a provider list, a browser for
/// a subscription), and the editor never sees the credential.
fn sign_in() -> AuthMethod {
    let method = AuthMethodTerminal::new("luxe-auth-login", "Sign in to a provider")
        .description(
            "Runs `luxe auth login`: an API key or a subscription, for any provider luxe supports."
                .to_string(),
        )
        .args(vec!["auth".to_string(), "login".to_string()]);
    AuthMethod::Terminal(method)
}

/// The page of `sessions` that `request` asks for: the ones whose project holds the folder it
/// names, so an editor opened on a subfolder still sees the project's history.
pub(super) fn listed(
    mut sessions: Vec<StoredSession>,
    request: &ListSessionsRequest,
) -> Result<ListSessionsResponse, RpcError> {
    if let Some(cwd) = &request.cwd {
        sessions.retain(|stored| within(cwd, Path::new(&stored.cwd)));
    }
    history::page_of(&sessions, request.cursor.as_deref(), history::PAGE_SIZE)
}

/// Whether `cwd` is inside `root`, comparing the paths the filesystem resolves them to.
pub(in crate::cli::acp) fn within(cwd: &Path, root: &Path) -> bool {
    let resolve = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    resolve(cwd).starts_with(resolve(root))
}
