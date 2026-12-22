//! ACP server — routes the editor's requests and notifications, and holds the sessions they open.
//!
//! Requests that wait on something slow (starting an engine) run in their own task, so a
//! `session/cancel` is never stuck behind them. A prompt's answer comes from its session's pump,
//! when the turn it started ends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol_schema::v1::{
    CancelNotification, CloseSessionRequest, ContentBlock, Error as RpcError, InitializeRequest,
    ListSessionsRequest, LoadSessionRequest, LoadSessionResponse, NewSessionRequest,
    NewSessionResponse, PromptRequest, ResumeSessionRequest, ResumeSessionResponse, SessionId,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse, SetSessionModeRequest, AGENT_METHOD_NAMES, CLIENT_METHOD_NAMES,
};
use luxe_core::engine::Action;
use luxe_core::mcp_client::McpServerConfig;
use luxe_core::text_files::TextFiles;
use luxe_core::Event;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::commands;
use super::editor_files::{EditorFiles, FsSupport};
use super::editor_mcp;
use super::history::StoredSession;
use super::pickers::{self, Picks};
use super::prompt::to_message;
use super::relay::{ChildLauncher, Relay};
use super::replay;
use super::rpc::{Incoming, Peer};
use super::session::{answer_in_thread, history_of, pump, Session, StartedEngine};
use super::updates::Translator;

/// Starts the engine behind a new session. The real one builds a luxe engine; tests hand back
/// channels they drive themselves.
#[async_trait::async_trait]
pub(super) trait EngineStarter: Send + Sync {
    /// An engine working in `cwd`, or why there can't be one there.
    ///
    /// `files` is where the session's `read`, `edit` and `write` should go when the editor holds
    /// the files, and `None` for the disk. `existing` names a stored session to open rather than
    /// starting a new one: unknown to the project, or open in another luxe, it is refused.
    /// `mcp_servers` are the ones the editor sent, for the engine's `mcp` tool beside luxe's own.
    async fn start(
        &self,
        cwd: &Path,
        files: Option<Arc<dyn TextFiles>>,
        existing: Option<&str>,
        mcp_servers: Vec<McpServerConfig>,
    ) -> Result<StartedEngine, RpcError>;

    /// The full model for a provider and model id from the catalog, for a model switch.
    fn resolve_model(&self, provider: &str, id: &str) -> luxe_core::ModelInfo;

    /// The project the process serves; mentions under it are written relative to it.
    fn root(&self) -> &Path;

    /// Whether a session in `cwd` is this process's own, rather than another project's.
    fn serves(&self, cwd: &Path) -> bool;

    /// The stored sessions of the project holding `cwd`, this process's own when `None`, newest
    /// first. Another project's are read from its store, without starting a luxe there.
    fn stored_sessions(&self, cwd: Option<&Path>) -> Vec<StoredSession>;
}

/// How a session's engine is opened, as far as what the editor is told first.
#[derive(Debug, Clone, Copy)]
enum Opening {
    /// Nothing about the past: a new session, or one resumed
    Quietly,
    /// The stored conversation, told again before the answer: a session loaded
    Replaying,
}

/// The routing half of an ACP connection.
pub(super) struct Server {
    peer: Peer,
    starter: Arc<dyn EngineStarter>,
    /// Where sessions in other projects go
    relay: Arc<Relay>,
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
    /// What the editor said it does for files, from `initialize`; nothing until it has
    fs: Arc<Mutex<FsSupport>>,
}

impl Server {
    pub(super) fn new(
        peer: Peer,
        starter: Arc<dyn EngineStarter>,
        launcher: Arc<dyn ChildLauncher>,
    ) -> Self {
        let relay = Arc::new(Relay::new(peer.clone(), launcher));
        Self { peer, starter, relay, sessions: Arc::default(), fs: Arc::default() }
    }

    /// Serves `incoming` until the reader stops, then closes every session's engine.
    pub(super) async fn run(self, mut incoming: mpsc::Receiver<Incoming>) {
        while let Some(message) = incoming.recv().await {
            match message {
                Incoming::Request { id, method, params } => self.request(id, &method, params).await,
                Incoming::Notification { method, params } => {
                    self.notification(&method, params).await
                }
            }
        }
        let sessions: Vec<_> = self.lock_sessions().drain().map(|(_, session)| session).collect();
        for session in sessions {
            session.close().await;
        }
        self.relay.shutdown().await;
    }

    async fn request(&self, id: Value, method: &str, params: Value) {
        let starter = &self.starter;
        if let Some(route) = self.relay.route(method, &params, |cwd| starter.serves(cwd)) {
            return self.relay.request(route, id, method.to_string(), params);
        }
        let names = &AGENT_METHOD_NAMES;
        if method == names.initialize {
            self.remember_fs(&params);
            self.relay.remember_handshake(&params);
            self.peer.respond_with(id, initialize_response(&params)).await;
        } else if method == names.authenticate {
            // luxe's one method is a terminal one, which the editor runs itself and never sends here
            self.peer.respond(id, Ok(json!({}))).await;
        } else if method == names.session_new {
            self.new_session(id, params);
        } else if method == names.session_list {
            self.list_sessions(id, params);
        } else if method == names.session_load {
            self.load_session(id, params);
        } else if method == names.session_resume {
            self.resume_session(id, params);
        } else if method == names.session_close {
            self.close_session(id, params);
        } else if method == names.session_prompt {
            self.prompt(id, params).await;
        } else if method == names.session_set_mode {
            self.set_mode(id, params).await;
        } else if method == names.session_set_config_option {
            self.set_config_option(id, params).await;
        } else {
            tracing::info!(method, "acp: a request luxe doesn't serve yet");
            self.peer.respond(id, Err(RpcError::method_not_found())).await;
        }
    }

    async fn notification(&self, method: &str, params: Value) {
        if self.relay.notify(method, &params).await {
            return;
        }
        if method != AGENT_METHOD_NAMES.session_cancel {
            tracing::debug!(method, "acp: ignoring a notification");
            return;
        }
        let Ok(cancel) = parse::<CancelNotification>(params) else {
            tracing::warn!("acp: unreadable session/cancel");
            return;
        };
        if let Some(session) = self.session(&cancel.session_id.0) {
            session.note_cancel();
            drop(session.actions.send(Action::Cancel).await);
        }
    }

    /// Keeps the `fs` capabilities the editor declared, for the sessions it opens after.
    fn remember_fs(&self, params: &Value) {
        let support = parse::<InitializeRequest>(params.clone())
            .map(|request| request.client_capabilities.fs)
            .map(|fs| FsSupport { read: fs.read_text_file, write: fs.write_text_file })
            .unwrap_or_default();
        *self.fs.lock().unwrap_or_else(PoisonError::into_inner) = support;
    }

    /// Starts an engine for a new session in its own task, since that takes seconds.
    fn new_session(&self, id: Value, params: Value) {
        let request = match parse::<NewSessionRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.respond_later(id, error),
        };
        let servers = editor_mcp::from_editor(request.mcp_servers);
        self.open(id, request.cwd, None, servers, Opening::Quietly, |session_id, picks| {
            json!(NewSessionResponse::new(session_id)
                .modes(picks.mode_state())
                .config_options(picks.options()))
        });
    }

    /// Reopens a stored session without replaying it.
    fn resume_session(&self, id: Value, params: Value) {
        let request = match parse::<ResumeSessionRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.respond_later(id, error),
        };
        let existing = request.session_id.0.to_string();
        if self.holds(&existing) {
            let reason = format!("session {existing} is already open here");
            return self.respond_later(id, RpcError::invalid_params().data(Value::String(reason)));
        }
        let servers = editor_mcp::from_editor(request.mcp_servers);
        self.open(id, request.cwd, Some(existing), servers, Opening::Quietly, |_, picks| {
            json!(ResumeSessionResponse::new()
                .modes(picks.mode_state())
                .config_options(picks.options()))
        });
    }

    /// Reopens a stored session and replays its conversation before answering, as v1 has it.
    fn load_session(&self, id: Value, params: Value) {
        let request = match parse::<LoadSessionRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.respond_later(id, error),
        };
        let existing = request.session_id.0.to_string();
        if self.holds(&existing) {
            let reason = format!("session {existing} is already open here");
            return self.respond_later(id, RpcError::invalid_params().data(Value::String(reason)));
        }
        let answer = |_: SessionId, picks: &Picks| {
            json!(LoadSessionResponse::new()
                .modes(picks.mode_state())
                .config_options(picks.options()))
        };
        let servers = editor_mcp::from_editor(request.mcp_servers);
        self.open(id, request.cwd, Some(existing), servers, Opening::Replaying, answer);
    }

    fn respond_later(&self, id: Value, error: RpcError) {
        let peer = self.peer.clone();
        tokio::spawn(async move { peer.respond(id, Err(error)).await });
    }

    /// Starts the engine for a session in its own task, registers it, answers with what `answer`
    /// makes of its id and pickers, then starts forwarding its events.
    fn open(
        &self,
        id: Value,
        cwd: PathBuf,
        existing: Option<String>,
        mcp_servers: Vec<McpServerConfig>,
        opening: Opening,
        answer: impl FnOnce(SessionId, &Picks) -> Value + Send + 'static,
    ) {
        let (peer, starter, sessions) =
            (self.peer.clone(), self.starter.clone(), self.sessions.clone());
        let support = *self.fs.lock().unwrap_or_else(PoisonError::into_inner);
        tokio::spawn(async move {
            let (files, name) = editor_seam(&peer, support);
            let seam = files.clone();
            let started = starter.start(&cwd, files, existing.as_deref(), mcp_servers).await;
            let started = match started {
                Ok(started) => started,
                Err(error) => return peer.respond(id, Err(error)).await,
            };
            if let Some(name) = name {
                // Set before the answer, so no tool runs before the seam knows its session
                drop(name.set(started.session_id.clone()));
            }
            let mut translator =
                Translator::for_session(starter.root().to_path_buf(), seam.as_deref());
            let (session, events) = Session::new(started);
            let (events, history) = match opening {
                Opening::Replaying => history_of(events).await,
                Opening::Quietly => (events, Vec::new()),
            };
            let replayed = replay::updates(&history, &mut translator);
            sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(session.id.clone(), session.clone());
            answer_and_pump(&peer, id, session, events, translator, replayed, answer).await;
        });
    }

    /// Closes a session's engine, cancelling what it was doing, and forgets it.
    ///
    /// Forgotten at once, so a prompt that follows finds no session, but the engine's wind-down
    /// (up to its grace period) happens in a task: the loop that routes requests never waits on it.
    fn close_session(&self, id: Value, params: Value) {
        let request = match parse::<CloseSessionRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.respond_later(id, error),
        };
        let removed = self.lock_sessions().remove(&*request.session_id.0);
        let Some(session) = removed else {
            let error = RpcError::session_not_found(request.session_id);
            return self.respond_later(id, error);
        };
        let peer = self.peer.clone();
        tokio::spawn(async move {
            session.shut(&peer).await;
            peer.respond(id, Ok(json!({}))).await;
        });
    }

    /// Lists the project's stored sessions, a page at a time.
    ///
    /// Reading them is up to hundreds of file reads, so it runs off the loop that routes requests,
    /// on a thread meant for blocking work.
    fn list_sessions(&self, id: Value, params: Value) {
        let request = match parse::<ListSessionsRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.respond_later(id, error),
        };
        let (peer, starter) = (self.peer.clone(), self.starter.clone());
        tokio::spawn(async move {
            let cwd = request.cwd.clone();
            let scanned =
                tokio::task::spawn_blocking(move || starter.stored_sessions(cwd.as_deref())).await;
            let answer = scanned
                .map_err(|error| RpcError::internal_error().data(Value::String(error.to_string())))
                .and_then(|sessions| listed(sessions, &request));
            peer.respond(id, answer.map(|page| json!(page))).await;
        });
    }

    /// Submits a prompt; its session's pump answers when the turn ends.
    async fn prompt(&self, id: Value, params: Value) {
        let request = match parse::<PromptRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.peer.respond(id, Err(error)).await,
        };
        let Some(session) = self.session(&request.session_id.0) else {
            let error = RpcError::session_not_found(request.session_id);
            return self.peer.respond(id, Err(error)).await;
        };
        if let Err(error) = session.begin_prompt(id.clone()) {
            return self.peer.respond(id, Err(error)).await;
        }
        let action = match commands::run_for(&request.prompt) {
            Some(commands::Run::Engine(action)) => *action,
            Some(commands::Run::Cost) => {
                return answer_in_thread(&self.peer, &session, &session.cost_report()).await;
            }
            None => self.message_action(&request.prompt),
        };
        session.note_action(&action);
        if session.actions.send(action).await.is_err() {
            session.take_prompt();
            let ended =
                RpcError::internal_error().data(Value::String("the session has ended".into()));
            self.peer.respond(id, Err(ended)).await;
        }
    }

    /// The action that sends a prompt to the model as the person wrote it.
    fn message_action(&self, prompt: &[ContentBlock]) -> Action {
        let message = to_message(prompt, self.starter.root());
        Action::SubmitUserMessage {
            content: message.text,
            images: message.images,
            remediation: None,
        }
    }

    /// Switches the session's mode, as luxe's own mode picker does.
    async fn set_mode(&self, id: Value, params: Value) {
        let request = match parse::<SetSessionModeRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.peer.respond(id, Err(error)).await,
        };
        let session = match self.open_session(&request.session_id) {
            Ok(session) => session,
            Err(error) => return self.peer.respond(id, Err(error)).await,
        };
        let choice = |picks: &Picks| pickers::set_mode(picks, &request.mode_id.0);
        let sent = self.send_choice(&session, choice).await;
        match sent {
            Ok(_picks) => self.peer.respond(id, Ok(json!({}))).await,
            Err(error) => self.peer.respond(id, Err(error)).await,
        }
    }

    /// Applies one of the pickers' options; the answer lists the options as the editor draws them.
    async fn set_config_option(&self, id: Value, params: Value) {
        let request = match parse::<SetSessionConfigOptionRequest>(params) {
            Ok(request) => request,
            Err(error) => return self.peer.respond(id, Err(error)).await,
        };
        let session = match self.open_session(&request.session_id) {
            Ok(session) => session,
            Err(error) => return self.peer.respond(id, Err(error)).await,
        };
        let starter = self.starter.clone();
        let resolve = move |provider: &str, model: &str| starter.resolve_model(provider, model);
        let choice = |picks: &Picks| {
            pickers::set_option(picks, &request.config_id.0, &request.value, &resolve)
        };
        let sent = self.send_choice(&session, choice).await;
        match sent {
            Ok(picks) => {
                let options = SetSessionConfigOptionResponse::new(picks.options());
                self.peer.respond_with(id, options).await;
            }
            Err(error) => self.peer.respond(id, Err(error)).await,
        }
    }

    /// Sends the action `choice` makes of the session's pickers to its engine.
    ///
    /// Returns the picks as they read once it takes effect, with the lock on them still held:
    /// the caller writes its answer before letting go, so the engine's correction of the choice,
    /// which the pump writes under the same lock, can only follow it.
    async fn send_choice<'a>(
        &self,
        session: &'a Session,
        choice: impl FnOnce(&Picks) -> Result<Action, RpcError>,
    ) -> Result<tokio::sync::MutexGuard<'a, Picks>, RpcError> {
        let ended =
            || RpcError::internal_error().data(Value::String("the session has ended".into()));
        let permit = session.actions.reserve().await.map_err(|_| ended())?;
        let mut picks = session.lock_picks().await;
        let action = choice(&picks)?;
        *picks = picks.after(&action);
        permit.send(action);
        Ok(picks)
    }

    fn open_session(&self, id: &SessionId) -> Result<Arc<Session>, RpcError> {
        self.session(&id.0).ok_or_else(|| RpcError::session_not_found(id.clone()))
    }

    /// Whether a session of this connection has the stored session `luxe_id` open. Thread ids
    /// aren't enough: after `/new` a thread's engine holds another session than it was opened
    /// with, and a second engine on the same log wouldn't be stopped by this process's own claim.
    fn holds(&self, luxe_id: &str) -> bool {
        self.lock_sessions().values().any(|session| session.holds(luxe_id))
    }

    fn session(&self, id: &str) -> Option<Arc<Session>> {
        self.lock_sessions().get(id).cloned()
    }

    fn lock_sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Session>>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Answers `session/new`, then starts forwarding the session's events.
///
/// In that order: the editor drops an update for a session it hasn't been told of, and the engine
/// may already have a state report waiting (a launch in plan mode).
async fn answer_and_pump(
    peer: &Peer,
    id: Value,
    session: Arc<Session>,
    events: mpsc::Receiver<Event>,
    translator: Translator,
    replayed: Vec<SessionUpdate>,
    answer: impl FnOnce(SessionId, &Picks) -> Value,
) {
    let picks = session.lock_picks().await.clone();
    for update in replayed {
        let told = SessionNotification::new(session.id.clone(), update);
        peer.notify(CLIENT_METHOD_NAMES.session_update, told).await;
    }
    peer.respond(id, Ok(answer(SessionId::new(session.id.clone()), &picks))).await;
    let commands = SessionNotification::new(session.id.clone(), commands::available());
    peer.notify(CLIENT_METHOD_NAMES.session_update, commands).await;
    tokio::spawn(pump(session, events, peer.clone(), translator));
}

/// The slot a seam's session id is set through, once the engine has named the session.
type SessionName = Arc<std::sync::OnceLock<String>>;

/// The seam for a session on an editor that holds files, and the slot its session id goes in.
///
/// `None` when the editor declared neither `fs` method: its session then uses the disk. A client
/// that declared only one direction still gets a seam, which sends the other to the disk itself.
fn editor_seam(
    peer: &Peer,
    support: FsSupport,
) -> (Option<Arc<dyn TextFiles>>, Option<SessionName>) {
    if !support.read && !support.write {
        return (None, None);
    }
    let (files, name) = EditorFiles::new(peer.clone(), support);
    (Some(Arc::new(files)), Some(name))
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|error| RpcError::invalid_params().data(Value::String(error.to_string())))
}

mod answers;

pub(super) use answers::within;
use answers::{initialize_response, listed};

#[cfg(test)]
pub(super) mod tests;
