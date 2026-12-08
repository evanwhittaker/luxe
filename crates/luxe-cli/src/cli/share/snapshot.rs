//! What a client joining mid-session has missed, kept current from the event stream.
//!
//! A joiner opens on the same frames a resume would show: the transcript so far, whether a turn is
//! running and a summary being written, then the latest state, usage and workspace, the tool cards
//! of a turn still running, and any prompt still waiting for an answer. Text a reply has already
//! streamed is not replayed; it arrives whole once the message commits. A turn under way comes with
//! how long it has run, so a joiner's timer agrees with the TUI's rather than starting at the join.

use super::super::rpc::SharedTranscript;
use luxe_core::custom_dock::DockAnswer;
use luxe_core::event::SessionMessage;
use luxe_core::Event;
use std::mem::discriminant;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The session as a client joining now should first see it.
pub(super) struct Snapshot {
    session_id: String,
    /// Shared with the joiners being sent it, so a join costs a reference, not a copy
    transcript: Arc<Vec<SessionMessage>>,
    /// The turn started and not yet ended, timed
    turn: Option<TurnClock>,
    /// The start of a summary still being written, which can take a minute with nothing streaming
    compacting: Option<Event>,
    /// The newest event of each kind where only the newest matters
    latest: Vec<Event>,
    /// Tool cards of the turn in flight, by call id
    activity: Vec<Event>,
    /// Permission prompts and questions nobody has answered yet
    waiting: Vec<Event>,
}

impl Snapshot {
    /// An empty snapshot of `session_id`, before the engine has said anything.
    pub(super) fn new(session_id: String) -> Self {
        Self {
            session_id,
            transcript: Arc::default(),
            turn: None,
            compacting: None,
            latest: Vec::new(),
            activity: Vec::new(),
            waiting: Vec::new(),
        }
    }

    /// The session the stream is about now.
    pub(super) fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Whether the prompt `id` names is still waiting for an answer.
    pub(super) fn is_waiting(&self, id: &str) -> bool {
        self.waiting.iter().any(|prompt| prompt_id(prompt) == id)
    }

    /// Fold one event in.
    pub(super) fn observe(&mut self, event: &Event) {
        self.observe_at(event, Instant::now());
    }

    /// [`Self::observe`], at `now`.
    pub(super) fn observe_at(&mut self, event: &Event, now: Instant) {
        self.time_turn(event, now);
        match event {
            Event::SessionLoaded { session_id, messages } => self.load(session_id, messages),
            Event::MessageCommitted { entry_id, message, .. } => {
                let message =
                    SessionMessage { entry_id: entry_id.clone(), message: message.clone() };
                // Copies the list only if a joiner is still being sent it, which is brief
                Arc::make_mut(&mut self.transcript).push(message);
            }
            Event::StateChanged(_)
            | Event::SessionUsage(_)
            | Event::ContextUsage { .. }
            | Event::PlanUsage(_)
            | Event::WorkspaceUpdated(_) => replace_kind(&mut self.latest, event),
            Event::DockSection(answer) | Event::StatuslineModule(answer) => {
                replace_custom_answer(&mut self.latest, answer, event);
            }
            Event::ToolActivityUpdated(activity) => self.track_activity(&activity.call_id, event),
            Event::PermissionRequested { .. } | Event::QuestionAsked { .. } => {
                self.waiting.push(event.clone());
            }
            Event::PromptClosed { id } => self.waiting.retain(|prompt| prompt_id(prompt) != id),
            Event::TurnStarted => self.turn = Some(TurnClock::starting(now)),
            Event::TurnEnded { .. } => self.end_turn(),
            Event::CompactionStarted { .. } => self.compacting = Some(event.clone()),
            Event::CompactionDone { .. } | Event::CompactionStopped => self.compacting = None,
            _ => {}
        }
    }

    /// The transcript so far, which a new client is sent first, as its `session_loaded` frame.
    pub(super) fn transcript(&self) -> SharedTranscript {
        SharedTranscript {
            session_id: self.session_id.clone(),
            messages: Arc::clone(&self.transcript),
        }
    }

    /// The frames that bring a new client up to now after the transcript, oldest first.
    pub(super) fn frames(&self) -> Vec<Event> {
        self.frames_at(Instant::now())
    }

    /// [`Self::frames`], at `now`.
    pub(super) fn frames_at(&self, now: Instant) -> Vec<Event> {
        let turn = self.turn.as_ref().map(|clock| clock.running(now));
        let turn = turn.map(|running| [Event::TurnStarted, running]).into_iter().flatten();
        turn.chain(self.compacting.clone())
            .chain(self.latest.iter().cloned())
            .chain(self.activity.iter().cloned())
            .chain(self.waiting.iter().cloned())
            .collect()
    }

    /// Start over on a loaded session, which replaces everything a front-end shows.
    fn load(&mut self, session_id: &str, messages: &[SessionMessage]) {
        self.session_id = session_id.to_string();
        self.transcript = Arc::new(messages.to_vec());
        self.compacting = None;
        self.end_turn();
    }

    /// Stop the turn's clock while a prompt waits on a person, and start it again when the last
    /// one closes, before the event changes what's waiting.
    fn time_turn(&mut self, event: &Event, now: Instant) {
        let Some(clock) = self.turn.as_mut() else { return };
        match event {
            Event::PermissionRequested { .. } | Event::QuestionAsked { .. } => clock.hold(now),
            Event::PromptClosed { id } => {
                let still_waiting = self.waiting.iter().any(|prompt| prompt_id(prompt) != id);
                if !still_waiting {
                    clock.release(now);
                }
            }
            _ => {}
        }
    }

    /// Nothing of a finished turn is still running or waiting.
    fn end_turn(&mut self) {
        self.turn = None;
        self.activity.clear();
        self.waiting.clear();
    }

    /// Keep only the newest card for `call_id`.
    fn track_activity(&mut self, call_id: &str, event: &Event) {
        self.activity.retain(|kept| activity_call(kept) != Some(call_id));
        self.activity.push(event.clone());
    }
}

/// A turn's running time, counted the way the TUI counts it: time spent waiting on a person's
/// answer is left out.
struct TurnClock {
    started: Instant,
    /// Waiting already over
    waited: Duration,
    /// When the wait under way began
    waiting_since: Option<Instant>,
}

impl TurnClock {
    fn starting(now: Instant) -> Self {
        Self { started: now, waited: Duration::ZERO, waiting_since: None }
    }

    fn hold(&mut self, now: Instant) {
        self.waiting_since.get_or_insert(now);
    }

    fn release(&mut self, now: Instant) {
        if let Some(since) = self.waiting_since.take() {
            self.waited += now.saturating_duration_since(since);
        }
    }

    /// The `TurnRunning` a joiner gets at `now`.
    fn running(&self, now: Instant) -> Event {
        let open =
            self.waiting_since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let ran = now.saturating_duration_since(self.started).saturating_sub(self.waited + open);
        Event::TurnRunning { elapsed_ms: u64::try_from(ran.as_millis()).unwrap_or(u64::MAX) }
    }
}

/// Replace the kept event of `event`'s kind, or keep it as the first of its kind.
fn replace_kind(kept: &mut Vec<Event>, event: &Event) {
    let kind = discriminant(event);
    kept.retain(|old| discriminant(old) != kind);
    kept.push(event.clone());
}

/// Keeps a custom dock section's or statusline module's newest rows and any failure since them. A
/// failure carries no rows and a front-end keeps the last good ones, so a joiner needs both to draw
/// what everyone else sees. Answers match by kind and name, since a section and a module may share
/// a name.
fn replace_custom_answer(kept: &mut Vec<Event>, answer: &DockAnswer, event: &Event) {
    let failed = answer.failure.is_some();
    let kind = discriminant(event);
    kept.retain(|old| {
        let Some(old_answer) = custom_answer(old) else { return true };
        let same = discriminant(old) == kind && old_answer.name == answer.name;
        !same || (failed && old_answer.failure.is_none())
    });
    kept.push(event.clone());
}

fn custom_answer(event: &Event) -> Option<&DockAnswer> {
    match event {
        Event::DockSection(answer) | Event::StatuslineModule(answer) => Some(answer),
        _ => None,
    }
}

/// The id a waiting prompt answers to, in the form `PromptClosed` carries.
fn prompt_id(prompt: &Event) -> &str {
    match prompt {
        Event::PermissionRequested { id, .. } => id.as_str(),
        Event::QuestionAsked { id, .. } => id.as_str(),
        _ => "",
    }
}

/// The tool call a kept card belongs to.
fn activity_call(event: &Event) -> Option<&str> {
    match event {
        Event::ToolActivityUpdated(activity) => Some(&activity.call_id),
        _ => None,
    }
}
