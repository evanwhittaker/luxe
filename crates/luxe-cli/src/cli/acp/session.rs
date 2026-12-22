//! ACP session — one engine behind one editor thread: the prompt waiting on its turn, and the pump
//! that turns its events into updates.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use agent_client_protocol_schema::v1::{
    Error as RpcError, PromptResponse, RequestPermissionRequest, SessionNotification,
    SessionUpdate, StopReason, ToolCallUpdate, ToolCallUpdateFields, CLIENT_METHOD_NAMES,
};
use luxe_core::engine::Action;
use luxe_core::event::SessionMessage;
use luxe_core::permission::{PermissionReply, PermissionRequestId};
use luxe_core::Event;
use serde_json::Value;
use tokio::sync::mpsc;

use super::cost::CostFigures;
use super::pickers::{self, Picks};
use super::rpc::Peer;
use super::updates::{results, stop_reason, Translator};

/// What keeps an engine alive and how it's closed, as the starter hands it over.
pub(super) struct StartedEngine {
    pub(super) session_id: String,
    pub(super) actions: mpsc::Sender<Action>,
    pub(super) events: mpsc::Receiver<Event>,
    /// Lets the engine finish closing; `None` where there's no task to wait on (tests)
    pub(super) closer: Option<crate::engine_setup::EngineCloser>,
    /// Held for the session's life: its claim on the session file and its offer to joiners
    pub(super) keep: Vec<Box<dyn std::any::Any + Send>>,
    /// What the editor's pickers offer, and where the session starts
    pub(super) picks: Picks,
}

/// One live session.
pub(super) struct Session {
    pub(super) id: String,
    pub(super) actions: mpsc::Sender<Action>,
    /// The `session/prompt` request waiting on the turn it started
    prompt: Mutex<Option<Value>>,
    /// Whether the editor cancelled while the prompt in flight ran, which a command's end reads
    cancelled: AtomicBool,
    /// The luxe session the engine holds now: the thread's own id until `/new` moves it on
    holding: Mutex<String>,
    /// Whether the prompt in flight is `/new`, whose load of a fresh session is worth saying
    starting_new: AtomicBool,
    /// What the editor was last told the pickers show
    picks: tokio::sync::Mutex<Picks>,
    /// The newest spend the engine reported, for `/cost`
    cost: Mutex<CostFigures>,
    closer: Mutex<Option<crate::engine_setup::EngineCloser>>,
    _keep: Mutex<Vec<Box<dyn std::any::Any + Send>>>,
}

impl Session {
    /// Whether this thread's engine has `luxe_id` open, as the session it began with or the one
    /// `/new` moved it to.
    pub(super) fn holds(&self, luxe_id: &str) -> bool {
        self.id == luxe_id
            || *self.holding.lock().unwrap_or_else(PoisonError::into_inner) == luxe_id
    }

    /// The session, and the events its pump reads.
    pub(super) fn new(started: StartedEngine) -> (Arc<Self>, mpsc::Receiver<Event>) {
        let session = Self {
            holding: Mutex::new(started.session_id.clone()),
            id: started.session_id,
            actions: started.actions,
            prompt: Mutex::new(None),
            cancelled: AtomicBool::new(false),
            starting_new: AtomicBool::new(false),
            picks: tokio::sync::Mutex::new(started.picks),
            cost: Mutex::new(CostFigures::default()),
            closer: Mutex::new(started.closer),
            _keep: Mutex::new(started.keep),
        };
        (Arc::new(session), started.events)
    }

    /// Records `id` as the prompt in flight, refusing a second while one runs.
    pub(super) fn begin_prompt(&self, id: Value) -> Result<(), RpcError> {
        let mut prompt = self.prompt.lock().unwrap_or_else(PoisonError::into_inner);
        if prompt.is_some() {
            return Err(RpcError::invalid_request()
                .data(Value::String("a prompt is already running in this session".into())));
        }
        *prompt = Some(id);
        self.cancelled.store(false, Ordering::SeqCst);
        self.starting_new.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Notes that the prompt in flight asks `action` of the engine.
    pub(super) fn note_action(&self, action: &Action) {
        self.starting_new.store(matches!(action, Action::NewSession), Ordering::SeqCst);
    }

    /// Notes that the editor cancelled, if a prompt is running to be cancelled.
    ///
    /// `begin_prompt` clears the note too; either alone keeps a cancel from outliving its prompt.
    pub(super) fn note_cancel(&self) {
        let running = self.prompt.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        if running {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// The stop a command's prompt ends with: cancelled when the editor cancelled meanwhile.
    fn command_stop(&self) -> luxe_core::event::StopReason {
        use luxe_core::event::StopReason;
        match self.cancelled.load(Ordering::SeqCst) {
            true => StopReason::Other("cancelled".into()),
            false => StopReason::EndTurn,
        }
    }

    /// The pickers' picks, locked.
    ///
    /// Held from deciding a change to writing what tells the editor of it, so the answer to a
    /// choice and the engine's later correction of it reach the editor in that order, and the
    /// correction is never undone by an answer written after it.
    pub(super) async fn lock_picks(&self) -> tokio::sync::MutexGuard<'_, Picks> {
        self.picks.lock().await
    }

    /// Keeps the spend `event` reports, if it reports one.
    pub(super) fn observe_cost(&self, event: &Event) {
        self.cost.lock().unwrap_or_else(PoisonError::into_inner).observe(event);
    }

    /// What `/cost` says now.
    pub(super) fn cost_report(&self) -> String {
        self.cost.lock().unwrap_or_else(PoisonError::into_inner).report()
    }

    /// Takes the prompt in flight, if there is one.
    pub(super) fn take_prompt(&self) -> Option<Value> {
        self.starting_new.store(false, Ordering::SeqCst);
        self.prompt.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Ends the session as `session/close` asks: any prompt in flight is cancelled and answered
    /// so, then the engine is closed.
    pub(super) async fn shut(&self, peer: &Peer) {
        if let Some(id) = self.take_prompt() {
            drop(self.actions.send(Action::Cancel).await);
            peer.respond_with(id, PromptResponse::new(StopReason::Cancelled)).await;
        }
        self.close().await;
    }

    /// Closes the engine and waits for it, bounded by its own grace period.
    pub(super) async fn close(&self) {
        let closer = self.closer.lock().unwrap_or_else(PoisonError::into_inner).take();
        match closer {
            Some(closer) => drop(closer.close(&self.actions).await),
            None => drop(self.actions.send(Action::Close).await),
        }
    }
}

/// How long a session being loaded is given to report its conversation before it is answered
/// without one.
const HISTORY_WAIT: Duration = Duration::from_secs(10);

/// The conversation an engine reports as it opens a stored session, and the events around it.
///
/// Events that arrive before the report are kept, and come out again ahead of whatever follows it,
/// so the pump sees everything in the order the engine sent it. An engine that reports no
/// conversation within [`HISTORY_WAIT`] is answered without one.
pub(super) async fn history_of(
    mut events: mpsc::Receiver<Event>,
) -> (mpsc::Receiver<Event>, Vec<SessionMessage>) {
    let mut before = Vec::new();
    let found = tokio::time::timeout(HISTORY_WAIT, async {
        while let Some(event) = events.recv().await {
            match event {
                Event::SessionLoaded { messages, .. } => return Some(messages),
                other => before.push(other),
            }
        }
        None
    })
    .await;
    let messages = found.ok().flatten().unwrap_or_default();
    (rejoin(before, events), messages)
}

/// A stream that yields `before`, then everything `rest` does.
fn rejoin(before: Vec<Event>, mut rest: mpsc::Receiver<Event>) -> mpsc::Receiver<Event> {
    let (sender, receiver) = mpsc::channel(before.len().max(1) + 64);
    tokio::spawn(async move {
        for event in before {
            if sender.send(event).await.is_err() {
                return;
            }
        }
        while let Some(event) = rest.recv().await {
            if sender.send(event).await.is_err() {
                return;
            }
        }
    });
    receiver
}

/// Forwards one session's events to the editor until the engine's stream ends.
pub(super) async fn pump(
    session: Arc<Session>,
    mut events: mpsc::Receiver<Event>,
    peer: Peer,
    mut translator: Translator,
) {
    let mut last_error = None;
    while let Some(event) = events.recv().await {
        session.observe_cost(&event);
        if let Event::SessionLoaded { session_id, .. } = &event {
            *session.holding.lock().unwrap_or_else(PoisonError::into_inner) = session_id.clone();
        }
        let mut updates = translator.translate(&event);
        if matches!(event, Event::SessionLoaded { .. })
            && session.starting_new.load(Ordering::SeqCst)
        {
            updates.push(results::paragraph(results::NEW_SESSION));
        }
        // Held while the updates are written: see `lock_picks`
        let mut picks = session.lock_picks().await;
        if let Event::StateChanged(state) = &event {
            updates.extend(picker_changes(&mut picks, state));
        }
        send_updates(&peer, &session, updates).await;
        drop(picks);
        match event {
            Event::TurnStarted => last_error = None,
            Event::Error(message) => last_error = Some(message),
            Event::TurnEnded { reason } => {
                finish_turn(&peer, &session, &reason, last_error.take()).await;
            }
            // A command isn't a turn, so this is where its prompt ends
            Event::CommandFinished => {
                finish_turn(&peer, &session, &session.command_stop(), None).await;
            }
            Event::PermissionRequested { id, tool, summary, .. } => {
                let call = translator.open_call(&tool).map(str::to_string);
                tokio::spawn(ask(peer.clone(), session.clone(), id, call, summary));
            }
            _ => {}
        }
    }
    if let Some(id) = session.take_prompt() {
        let ended = RpcError::internal_error().data(Value::String("the session ended".into()));
        peer.respond(id, Err(ended)).await;
    }
}

async fn send_updates(peer: &Peer, session: &Session, updates: Vec<SessionUpdate>) {
    for update in updates {
        let notification = SessionNotification::new(session.id.clone(), update);
        peer.notify(CLIENT_METHOD_NAMES.session_update, notification).await;
    }
}

/// The updates that bring the editor's pickers in line with `state`, remembering what it now shows.
fn picker_changes(picks: &mut Picks, state: &luxe_core::EngineState) -> Vec<SessionUpdate> {
    let after = picks.with_state(state);
    let updates = pickers::changes(picks, &after);
    *picks = after;
    updates
}

/// Answers the prompt waiting on the turn that just ended, if this client started it.
async fn finish_turn(
    peer: &Peer,
    session: &Session,
    reason: &luxe_core::event::StopReason,
    error: Option<String>,
) {
    let Some(id) = session.take_prompt() else { return };
    match stop_reason(reason) {
        Ok(stop) => peer.respond_with(id, PromptResponse::new(stop)).await,
        Err(()) => {
            let message = error.unwrap_or_else(|| "the turn failed".to_string());
            peer.respond(id, Err(RpcError::new(-32603, message))).await;
        }
    }
}

/// Answers a prompt that is a command needing nothing from the engine: `text` in the thread, then
/// the end of the prompt.
pub(super) async fn answer_in_thread(peer: &Peer, session: &Session, text: &str) {
    send_updates(peer, session, vec![results::paragraph(text)]).await;
    finish_turn(peer, session, &luxe_core::event::StopReason::EndTurn, None).await;
}

/// Puts one approval prompt to the editor and hands its answer to the engine.
///
/// On the card of the call it's about when that call is known, so the editor shows the prompt in
/// place; otherwise on a card of its own titled with what would run.
async fn ask(
    peer: Peer,
    session: Arc<Session>,
    request: PermissionRequestId,
    call: Option<String>,
    summary: String,
) {
    let tool_call = match call {
        Some(id) => ToolCallUpdate::new(id, ToolCallUpdateFields::new()),
        None => ToolCallUpdate::new(
            format!("permission-{}", request.as_str()),
            ToolCallUpdateFields::new().title(summary),
        ),
    };
    let params =
        RequestPermissionRequest::new(session.id.clone(), tool_call, super::permission::options());
    let reply = match peer.request(CLIENT_METHOD_NAMES.session_request_permission, params).await {
        Ok(answer) => super::permission::reply(answer),
        Err(error) => {
            tracing::warn!(?error, "acp: the permission prompt failed, rejecting");
            PermissionReply::Reject
        }
    };
    if session.actions.send(Action::RespondPermission { id: request, reply }).await.is_err() {
        tracing::debug!("acp: the engine closed before a permission answer reached it");
    }
}
