//! ACP front-end mode — luxe as an Agent Client Protocol agent on stdio, for editors such as Zed.
//!
//! The editor launches `luxe --acp` and hosts each session in its own agent panel. Like `--rpc` it's
//! a front-end with the authority of the person who launched it: the permission engine stays
//! upstream, and an `ask` becomes the editor's approval prompt. The guide's `zed.md` page covers
//! what a user sees.
//!
//! stdout carries the protocol and nothing else; diagnostics go to the log file, as for `--rpc`.

mod commands;
mod cost;
mod editor_files;
mod editor_mcp;
mod history;
mod launch_picks;
mod permission;
mod pickers;
mod prompt;
mod relay;
mod replay;
mod rpc;
mod server;
mod session;
mod session_files;
mod updates;

use std::path::Path;
use std::sync::Arc;

use agent_client_protocol_schema::v1::Error as RpcError;
use luxe_core::engine::Action;
use luxe_core::text_files::TextFiles;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::engine_setup::{AgentSettings, ResumeMode};
use history::StoredSession;
use server::{EngineStarter, Server};
use session::StartedEngine;

/// Messages read ahead of the server. Small: each is acted on at once or handed to a task.
const INCOMING_BUFFER: usize = 64;

/// How long the writer gets to send what's queued once every session has closed.
const FLUSH_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Runs the ACP front-end on stdio until the editor closes the stream.
pub(crate) async fn run_acp(settings: AgentSettings) -> anyhow::Result<()> {
    // Before anything is started, as for `--rpc`: a child sharing the pipe could read frames
    let input = luxe_core::program::take_stdin()
        .map_err(|error| anyhow::anyhow!("could not take stdin for the protocol: {error}"))?;
    let (peer, writer) = rpc::Peer::spawn(tokio::io::stdout());
    let (incoming_tx, incoming_rx) = mpsc::channel(INCOMING_BUFFER);
    let starter = Arc::new(LuxeEngines::new(settings));
    let serving = tokio::spawn(Server::new(peer.clone(), starter, launcher()).run(incoming_rx));
    let input = tokio::io::BufReader::new(tokio::fs::File::from_std(input));
    rpc::read_input(input, &peer, incoming_tx).await;
    if let Err(error) = serving.await {
        tracing::error!(%error, "acp: the server task failed");
    }
    drop(peer);
    if tokio::time::timeout(FLUSH_GRACE, writer).await.is_err() {
        tracing::warn!("acp: output still open after every session closed");
    }
    super::tui::shutdown_workspace_services().await;
    Ok(())
}

/// What starts the luxe for a session in another project: this executable again, unless this
/// luxe is itself one of those, which serves its one project and starts nothing.
fn launcher() -> Arc<dyn relay::ChildLauncher> {
    if std::env::var_os(relay::RELAYED_ENV).is_some() {
        return Arc::new(relay::NoChildren);
    }
    match relay::ProcessLauncher::for_this_process() {
        Ok(launcher) => Arc::new(launcher),
        Err(error) => {
            tracing::warn!(%error, "acp: can't find this executable; sessions stay in this project");
            Arc::new(relay::NoChildren)
        }
    }
}

/// Builds real engines, all in the project this process was started in.
struct LuxeEngines {
    settings: AgentSettings,
}

impl LuxeEngines {
    fn new(mut settings: AgentSettings) -> Self {
        // A session is new unless the editor names a stored one to open
        settings.resume = ResumeMode::New;
        settings.carryover = None;
        // `question` blocks a turn on a prompt a v1 editor has no place to show, so the model
        // asks in its reply instead
        if !settings.disable_tools.iter().any(|tool| tool == "question") {
            settings.disable_tools.push("question".to_string());
        }
        Self { settings }
    }

    /// The settings for a session: a new one, or the stored session `existing`.
    ///
    /// An id this project doesn't have is refused as v1's session not found; one another luxe has
    /// open, with the reason `--resume` gives. Both before an engine is built.
    fn settings_for(&self, existing: Option<&str>) -> Result<AgentSettings, RpcError> {
        let mut settings = self.settings.clone();
        let Some(id) = existing else { return Ok(settings) };
        let refuse = |reason: String| RpcError::invalid_params().data(Value::String(reason));
        let store = crate::engine_setup::open_session_store(&settings.state_root);
        let mode = ResumeMode::Session(id.to_string());
        if crate::engine_setup::resumed_session(&store, &mode).is_none() {
            return Err(RpcError::session_not_found(id.to_string()));
        }
        if let Some(reason) = crate::engine_setup::open_elsewhere_now(&settings.state_root, id) {
            return Err(refuse(reason));
        }
        settings.resume = mode;
        Ok(settings)
    }

    /// Refuses a folder outside this process's project: tools take their working directory from
    /// the process, so a session there would read and write the wrong files.
    fn check_folder(&self, cwd: &Path) -> Result<(), RpcError> {
        if self.serves(cwd) {
            return Ok(());
        }
        let message = format!(
            "this luxe serves {}; start another for {}",
            luxe_core::paths::display(&self.settings.work_root),
            luxe_core::paths::display(cwd),
        );
        Err(RpcError::invalid_params().data(Value::String(message)))
    }
}

#[async_trait::async_trait]
impl EngineStarter for LuxeEngines {
    async fn start(
        &self,
        cwd: &Path,
        files: Option<Arc<dyn TextFiles>>,
        existing: Option<&str>,
        mcp_servers: Vec<luxe_core::mcp_client::McpServerConfig>,
    ) -> Result<StartedEngine, RpcError> {
        self.check_folder(cwd)?;
        let settings = &self.settings_for(existing)?;
        let handle = build(settings, files, mcp_servers).await?;
        let roots = crate::workspace_runtime::Roots {
            state: settings.state_root.clone(),
            work: settings.work_root.clone(),
        };
        // No pull-request watch: nothing in the editor shows one
        let events = crate::workspace_runtime::bridge(handle.events, roots, no_watch());
        let session_id = handle.session_id.0.clone();
        let (events, sharing) =
            super::share::share(events, handle.actions.clone(), settings, &session_id);
        apply_launch_choices(settings, &handle.actions).await;
        let issue = settings.issue.as_ref().map(|issue| issue.brief.as_str());
        drop(handle.actions.send(Action::SetSessionBrief(session_brief(issue))).await);
        Ok(StartedEngine {
            session_id,
            actions: handle.actions,
            events,
            closer: Some(handle.closer),
            keep: vec![Box::new(handle.claim), Box::new(sharing)],
            picks: launch_picks::for_launch(settings),
        })
    }

    fn resolve_model(&self, provider: &str, id: &str) -> luxe_core::ModelInfo {
        let config = crate::engine_setup::load_luxe_config();
        crate::model_catalog::resolve_model(&config, provider, id).0
    }

    fn root(&self) -> &Path {
        &self.settings.work_root
    }

    fn serves(&self, cwd: &Path) -> bool {
        let roots = [&self.settings.work_root, &self.settings.state_root];
        roots.iter().any(|root| server::within(cwd, root))
    }

    fn stored_sessions(&self, cwd: Option<&Path>) -> Vec<StoredSession> {
        // A project's sessions live under its root, which is all `state_root` is
        let project = match cwd {
            Some(cwd) if !self.serves(cwd) => luxe_core::project::discover(cwd),
            _ => self.settings.state_root.clone(),
        };
        history::stored_in(&crate::engine_setup::open_session_store(&project))
    }
}

/// Whether a running `bash` or `test` reports its output as it goes: the agent panel draws a card
/// while it runs, so it can show it.
const STREAM_PROGRESS: bool = true;

async fn build(
    settings: &AgentSettings,
    files: Option<Arc<dyn TextFiles>>,
    mcp_servers: Vec<luxe_core::mcp_client::McpServerConfig>,
) -> Result<crate::engine_setup::EngineHandle, RpcError> {
    let hooks = luxe_core::HookRegistry::new();
    let ask = luxe_core::permission::AskResolution::Prompt;
    let front_end =
        crate::engine_setup::FrontEnd { files, stream_progress: STREAM_PROGRESS, mcp_servers };
    crate::engine_setup::build_engine_for(settings, hooks, ask, front_end)
        .await
        .map_err(|error| RpcError::internal_error().data(Value::String(format!("{error:#}"))))
}

/// What the model is told once, on the session's first message, about where it runs.
///
/// Without it the model reads a mention the way the person put it, "I've attached the file", finds
/// only a path, and spends its first turn working out why. An issue's brief, when the launch named
/// one, comes first: the session has one brief slot.
fn session_brief(issue: Option<&str>) -> String {
    let note = format!(
        "{}You're running in the person's code editor, in its agent panel, not luxe's terminal \
         interface. A file or selection they attach reaches you as its path and lines, like \
         `src/main.rs` lines 12–18: read it with your tools when you need what's in it. Your \
         replies show as Markdown.",
        luxe_core::briefs::EDITOR_NOTE
    );
    match issue {
        Some(issue) => format!("{issue}\n\n{note}"),
        None => note,
    }
}

/// The thinking level and walk-away mode given at launch, as `--rpc` applies them.
async fn apply_launch_choices(settings: &AgentSettings, actions: &mpsc::Sender<Action>) {
    if let Some(level) = settings.initial_thinking {
        drop(actions.send(Action::SetThinkingLevel(level)).await);
    }
    if settings.auto_approve {
        drop(actions.send(Action::SetPermissionAutoApprove(true)).await);
    }
}

fn no_watch() -> Option<crate::pull_request_watch::PullRequestWatch> {
    None
}

#[cfg(test)]
mod starter_tests;

#[cfg(test)]
mod tests {
    use super::session_brief;
    use luxe_core::briefs::readers_texts;

    /// The note rides after the person's words; one a transcript took for theirs would show a
    /// resumed session's first message with a paragraph they never wrote.
    #[test]
    fn the_editor_note_is_hidden_from_the_transcript() {
        let brief = session_brief(None);
        let shown = readers_texts([Some("hello"), Some(brief.as_str())]);
        assert_eq!(shown, [(0, "hello".to_string())]);
    }

    #[test]
    fn an_issue_brief_comes_first_and_the_note_still_reaches_the_model() {
        let brief = session_brief(Some("Fix issue #4."));
        assert!(brief.starts_with("Fix issue #4.\n\n[editor] "), "{brief}");
        assert!(brief.contains("read it with your tools"), "{brief}");
    }

    /// The engine `luxe --acp` builds for a session reports a running command's output.
    ///
    /// Runs `build`, the function the starter calls, against a loopback model that asks for a
    /// `bash`, so it breaks if that call stops asking for streaming, however it is spelled. The
    /// agent panel would show a blank running card.
    #[cfg(unix)]
    #[test]
    fn the_engine_acp_builds_reports_a_running_commands_output() {
        use crate::engine_setup::test_model;

        let progress = test_model::in_isolation(|root, port| async move {
            let settings = test_model::settings_for(&root, port);
            let handle = super::build(&settings, None, Vec::new()).await.expect("an engine");
            test_model::progress_of_a_turn(handle).await
        });
        assert_eq!(test_model::chunks_of(&progress), [("call_bash", "streamed")]);
    }
}
