//! ACP relay — sessions in another project's folder, served by a child `luxe --acp` started there.
//!
//! One luxe serves one project: its tools, settings, `AGENTS.md` and language servers all belong to
//! the folder it started in. An editor may still open a session anywhere, so a session whose folder
//! is outside this project goes to a child luxe started in that folder's project, one child per
//! project. The relay passes messages both ways: each side's requests go out through the other
//! side's [`Peer`], which gives them ids of its own and routes the answers back, so ids from the
//! editor and from each child can never collide.

mod process;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol_schema::v1::{Error as RpcError, AGENT_METHOD_NAMES};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{mpsc, watch};

use super::rpc::{read_input, Incoming, Peer};

pub(super) use process::{ChildProcess, ProcessLauncher, RELAYED_ENV};

/// How long a child gets to close its sessions once its input closes, before its tree is killed.
const CHILD_GRACE: Duration = Duration::from_secs(5);

/// Messages from a child read ahead of the relay.
const CHILD_BUFFER: usize = 64;

/// Starts the luxe that serves another project.
pub(super) trait ChildLauncher: Send + Sync {
    /// A child `luxe --acp` serving the project at `root`, or why there can't be one.
    fn launch(&self, root: &Path) -> Result<ChildPipes, RpcError>;
}

/// A started child: the protocol's two pipes, and the process when there is one.
pub(super) struct ChildPipes {
    pub(super) input: Box<dyn AsyncWrite + Unpin + Send>,
    pub(super) output: Box<dyn AsyncRead + Unpin + Send>,
    /// Kills the child's tree when dropped; `None` for a child that is a task, in tests
    pub(super) process: Option<ChildProcess>,
}

/// A launcher for a luxe that is itself a child: it starts no children of its own.
pub(super) struct NoChildren;

impl ChildLauncher for NoChildren {
    fn launch(&self, root: &Path) -> Result<ChildPipes, RpcError> {
        let reason = format!(
            "this luxe was started for one project and can't serve {}",
            luxe_core::paths::display(root)
        );
        Err(RpcError::invalid_params().data(Value::String(reason)))
    }
}

/// One running child and the way to it.
pub(super) struct Link {
    /// The project it serves
    root: PathBuf,
    peer: Peer,
    /// Owns the child's input; aborting it closes the pipe, which is the child's cue to shut down
    writer: tokio::task::JoinHandle<()>,
    /// Turns true once the child's output has ended
    closed: watch::Receiver<bool>,
    _process: Option<ChildProcess>,
}

/// Where a request goes instead of this luxe's own sessions.
pub(super) enum Route {
    /// To the child for the project at this root, started first if need be
    Project(PathBuf),
    /// To the child that owns the session the request names
    Child(Arc<Link>),
}

/// The children of one connection, and which of them owns each session.
pub(super) struct Relay {
    editor: Peer,
    launcher: Arc<dyn ChildLauncher>,
    children: Arc<Mutex<HashMap<PathBuf, Arc<Link>>>>,
    /// The project root of the child that owns each session
    owners: Mutex<HashMap<String, PathBuf>>,
    /// Held while a child starts, so two sessions for one new project start one child
    launching: tokio::sync::Mutex<()>,
    /// What the editor sent in `initialize`, which each child is sent too
    handshake: Mutex<Option<Value>>,
}

impl Relay {
    pub(super) fn new(editor: Peer, launcher: Arc<dyn ChildLauncher>) -> Self {
        Self {
            editor,
            launcher,
            children: Arc::default(),
            owners: Mutex::default(),
            launching: tokio::sync::Mutex::new(()),
            handshake: Mutex::default(),
        }
    }

    /// Keeps the editor's `initialize`, so each child learns what the editor can do.
    pub(super) fn remember_handshake(&self, params: &Value) {
        *self.handshake.lock().unwrap_or_else(PoisonError::into_inner) = Some(params.clone());
    }

    /// Where `method` goes, or `None` for this luxe. `serves` says whether a folder is this luxe's.
    pub(super) fn route(
        &self,
        method: &str,
        params: &Value,
        serves: impl Fn(&Path) -> bool,
    ) -> Option<Route> {
        let names = &AGENT_METHOD_NAMES;
        // Not `session/list`: another project's history is read from its store, no child needed
        let by_folder = [names.session_new, names.session_load, names.session_resume];
        if by_folder.contains(&method) {
            let cwd = Path::new(params.get("cwd")?.as_str()?);
            return (!serves(cwd)).then(|| Route::Project(luxe_core::project::discover(cwd)));
        }
        self.owner_of(params).map(Route::Child)
    }

    /// Sends a request on to its child and answers the editor with what the child answers.
    pub(super) fn request(
        self: &Arc<Self>,
        route: Route,
        id: Value,
        method: String,
        params: Value,
    ) {
        let relay = self.clone();
        tokio::spawn(async move {
            let outcome = relay.answer_of(route, &method, &params).await;
            relay.editor.respond(id, outcome).await;
        });
    }

    /// The child's answer to a request, noting any session it opened or closed.
    async fn answer_of(
        &self,
        route: Route,
        method: &str,
        params: &Value,
    ) -> Result<Value, RpcError> {
        let link = match route {
            Route::Child(link) => link,
            Route::Project(root) => self.child_for(&root).await?,
        };
        let answer = ask(&link, method, params.clone()).await?;
        self.note(method, params, &answer, &link.root);
        Ok(answer)
    }

    /// Sends a notification on to the child owning its session. `false` when no child does.
    pub(super) async fn notify(&self, method: &str, params: &Value) -> bool {
        let Some(link) = self.owner_of(params) else { return false };
        link.peer.notify(method, params).await;
        true
    }

    /// Closes every child's input, gives each [`CHILD_GRACE`] to shut down, then kills what's left.
    pub(super) async fn shutdown(&self) {
        let links: Vec<_> = self.lock_children().drain().map(|(_, link)| link).collect();
        let endings = links.iter().map(|link| async {
            link.writer.abort();
            let mut closed = link.closed.clone();
            drop(tokio::time::timeout(CHILD_GRACE, closed.wait_for(|closed| *closed)).await);
        });
        futures::future::join_all(endings).await;
    }

    /// The child owning the session `params` names, while it runs.
    fn owner_of(&self, params: &Value) -> Option<Arc<Link>> {
        let session = params.get("sessionId")?.as_str()?;
        let root = self.owners.lock().unwrap_or_else(PoisonError::into_inner).get(session)?.clone();
        self.lock_children().get(&root).cloned()
    }

    /// Records which child owns a session, from the child's answer to opening or closing it.
    fn note(&self, method: &str, params: &Value, answer: &Value, root: &Path) {
        let names = &AGENT_METHOD_NAMES;
        let named =
            |value: &Value| value.get("sessionId").and_then(Value::as_str).map(String::from);
        let mut owners = self.owners.lock().unwrap_or_else(PoisonError::into_inner);
        if method == names.session_close {
            named(params).map(|session| owners.remove(&session));
            return;
        }
        let opened = match method {
            m if m == names.session_new => named(answer),
            m if m == names.session_load || m == names.session_resume => named(params),
            _ => None,
        };
        if let Some(session) = opened {
            owners.insert(session, root.to_path_buf());
        }
    }

    /// The running child for the project at `root`, started and greeted first if there is none.
    async fn child_for(&self, root: &Path) -> Result<Arc<Link>, RpcError> {
        let _one_at_a_time = self.launching.lock().await;
        if let Some(link) = self.lock_children().get(root).cloned() {
            return Ok(link);
        }
        let link = Arc::new(self.start(root)?);
        let handshake = self.handshake.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let handshake =
            handshake.unwrap_or_else(|| json!({ "protocolVersion": 1, "clientCapabilities": {} }));
        ask(&link, AGENT_METHOD_NAMES.initialize, handshake).await?;
        self.lock_children().insert(root.to_path_buf(), link.clone());
        tracing::info!(root = %root.display(), "acp: started a luxe for another project");
        Ok(link)
    }

    /// Starts a child and the tasks that carry its messages.
    fn start(&self, root: &Path) -> Result<Link, RpcError> {
        let pipes = self.launcher.launch(root)?;
        let (peer, writer) = Peer::spawn(pipes.input);
        let (incoming_tx, incoming) = mpsc::channel(CHILD_BUFFER);
        let (closed_tx, closed) = watch::channel(false);
        let (reader_peer, children, gone) = (peer.clone(), self.children.clone(), root.to_owned());
        tokio::spawn(async move {
            read_input(BufReader::new(pipes.output), &reader_peer, incoming_tx).await;
            closed_tx.send_replace(true);
            children.lock().unwrap_or_else(PoisonError::into_inner).remove(&gone);
            tracing::info!(root = %gone.display(), "acp: a luxe for another project stopped");
        });
        let root = root.to_owned();
        tokio::spawn(carry_from_child(incoming, self.editor.clone(), peer.clone()));
        Ok(Link { root, peer, writer, closed, _process: pipes.process })
    }

    fn lock_children(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Arc<Link>>> {
        self.children.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sends a request to a child and waits for its answer, or for the child to stop.
async fn ask(link: &Link, method: &str, params: Value) -> Result<Value, RpcError> {
    let mut closed = link.closed.clone();
    tokio::select! {
        answer = link.peer.request(method, params) => answer,
        _ = closed.wait_for(|closed| *closed) => Err(child_stopped()),
    }
}

/// Passes what a child sends on its own to the editor: its updates as they are, and its requests
/// (a file read, a permission prompt) with the editor's answer sent back to it.
async fn carry_from_child(mut incoming: mpsc::Receiver<Incoming>, editor: Peer, child: Peer) {
    while let Some(message) = incoming.recv().await {
        match message {
            Incoming::Notification { method, params } => editor.notify(&method, params).await,
            Incoming::Request { id, method, params } => {
                let (editor, child) = (editor.clone(), child.clone());
                tokio::spawn(async move {
                    let answer = editor.request(&method, params).await;
                    child.respond(id, answer).await;
                });
            }
        }
    }
}

fn child_stopped() -> RpcError {
    RpcError::internal_error()
        .data(Value::String("the luxe serving that project stopped before answering".into()))
}

#[cfg(test)]
mod tests;
