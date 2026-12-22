//! The reviewer as an agent — a real turn, with the real tools, in a session of its own.
//!
//! A review is a model driving luxe. It gets the same pipeline every other turn gets: the tool
//! registry, the permission engine, per-tool deadlines, cancellation, the hook chain. What makes it
//! a *review* is how its engine is built — the reviewer's model, the reviewer's tools and no others,
//! and a mode that refuses every write — and the brief it is handed, which says who it is.
//!
//! It has tools because a reviewer asked whether an implementation is any good has to be able to
//! look at the code that *calls* it, the test that claims to cover it, and the file the plan forgot
//! to mention. A curated bundle alone answers the questions somebody thought to anticipate and no
//! others.
//!
//! The curated bundle is still there, as the opening context: the phase's plan section, the diff, the
//! gate's output, and the files either of those named. Starting informed is cheaper than starting
//! with a `grep`. The tools are for going further.
//!
//! # Limits are backstops
//!
//! A review has a reading budget and a deadline so an unattended loop can never wait on it forever.
//! Both sit far above what a working review uses, and reaching one is not a failure: the turn is
//! stopped and the reviewer is asked for its verdict from what it has already read, in the same
//! session. Only a reviewer that still cannot answer leaves the gate without a verdict.
//!
//! # Why a second engine
//!
//! Because "fresh context" and "the full pipeline" are both requirements, and one engine cannot give
//! both: a review turn in the developer's session would inherit the developer's transcript, which is
//! the reasoning the reviewer is supposed to be checking. A second engine is cheap here — the heavy
//! services (`SharedLspService`, the code graph, the DAP service) are process-wide singletons, and the
//! HTTP client is shared — so what it actually costs is a session file and a provider adapter.

use std::time::Duration;

use luxe_core::engine::Action;
use luxe_core::event::Event;
use luxe_core::phase_review::{
    parse_verdict, review_brief, PhaseReviewOutcome, PhaseReviewRequest, PhaseReviewer,
};
use tokio::sync::{mpsc, Mutex};

/// How far one review may go before it is asked to answer with what it has.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ReviewLimits {
    /// Round trips: replies that ask for tools, however many tools each one calls
    rounds: usize,
    /// The whole reading turn
    deadline: Duration,
    /// The verdict asked for once a limit is reached
    answer_deadline: Duration,
}

impl Default for ReviewLimits {
    /// Set well above what a careful review of a large phase uses (about 20 round trips and 10
    /// minutes in practice), so they only stop a reviewer that has lost its way.
    fn default() -> Self {
        Self {
            rounds: 60,
            deadline: Duration::from_secs(30 * 60),
            answer_deadline: Duration::from_secs(5 * 60),
        }
    }
}

/// Why a review could not go on when the engine stopped taking actions.
const ENGINE_GONE: &str = "the review engine is gone";

/// How long a stopped turn may take to wind down before the engine is treated as stuck.
const STOP_GRACE: Duration = Duration::from_secs(30);

/// How a review turn ended.
#[derive(Debug, PartialEq, Eq)]
enum ReviewTurn {
    /// The turn ended; what the reviewer said.
    ///
    /// Args: the reviewer's text across the turn.
    Answered(String),
    /// The reviewer asked for tools past its round budget, and its turn is still running
    OutOfRounds,
}

/// A reviewer that takes real turns.
pub(crate) struct ReviewAgent {
    /// Actions into the review engine.
    actions: mpsc::Sender<Action>,
    /// Events out of it. Behind a mutex because a review is one turn at a time by construction.
    events: Mutex<mpsc::Receiver<Event>>,
    limits: ReviewLimits,
}

impl std::fmt::Debug for ReviewAgent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ReviewAgent").finish_non_exhaustive()
    }
}

impl ReviewAgent {
    /// Spawn the review engine.
    ///
    /// `settings` are the session's or the loop's, with the reviewer's model substituted when
    /// `reviewer.model` names one, and `review_engine` set, which is what makes the engine read-only.
    pub(crate) async fn spawn(
        settings: crate::engine_setup::AgentSettings,
    ) -> anyhow::Result<Self> {
        // No loop hooks: a review is not an iteration of the loop, and self-continuation firing on
        // its `AgentEnd` would have the reviewer drive a loop of its own.
        let handle = crate::engine_setup::build_engine(
            &settings,
            luxe_core::HookRegistry::new(),
            // A reviewer cannot answer a prompt, so an `ask` resolves the way the loop's does. Every
            // `deny` still applies, and the engine's one mode is what keeps it read-only.
            settings.unattended_ask(),
        )
        .await?;
        debug_assert!(settings.review_engine, "a review engine that may write is not a reviewer");

        Ok(Self::over(handle.actions, handle.events, ReviewLimits::default()))
    }

    /// A reviewer over an engine's channels.
    fn over(
        actions: mpsc::Sender<Action>,
        events: mpsc::Receiver<Event>,
        limits: ReviewLimits,
    ) -> Self {
        Self { actions, events: Mutex::new(events), limits }
    }

    /// Run one review to a verdict.
    async fn review_once(&self, request: PhaseReviewRequest) -> PhaseReviewOutcome {
        let mut events = self.events.lock().await;
        // A session per review: the previous phase's review is not context for this one, and the
        // developer's transcript is not context for either.
        let started = match self.actions.send(Action::NewSession).await {
            Ok(()) => self.submit(review_brief(&request)).await,
            Err(_) => Err(ENGINE_GONE),
        };
        if let Err(reason) = started {
            return PhaseReviewOutcome::Unavailable(reason.into());
        }
        let reading = collect_reply(&mut events, self.limits.rounds);
        match tokio::time::timeout(self.limits.deadline, reading).await {
            Ok(Ok(ReviewTurn::Answered(reply))) => parse_verdict(&reply),
            Ok(Ok(ReviewTurn::OutOfRounds)) => {
                let why = format!("read for {} round trips", self.limits.rounds);
                self.ask_for_verdict(&mut events, &why).await
            }
            Ok(Err(reason)) => PhaseReviewOutcome::Unavailable(reason),
            Err(_) => {
                let why = format!("reached its {}s deadline", self.limits.deadline.as_secs());
                self.ask_for_verdict(&mut events, &why).await
            }
        }
    }

    /// Stop a review that hit a limit and ask for its verdict on what it has read so far.
    async fn ask_for_verdict(
        &self,
        events: &mut mpsc::Receiver<Event>,
        why: &str,
    ) -> PhaseReviewOutcome {
        tracing::info!(why, "the review reached a limit; asking for its verdict");
        if let Err(reason) = self.stop_turn(events).await {
            return PhaseReviewOutcome::Unavailable(reason);
        }
        if let Err(reason) = self.submit(verdict_now(why)).await {
            return PhaseReviewOutcome::Unavailable(reason.into());
        }
        let answering = collect_reply(events, 0);
        match tokio::time::timeout(self.limits.answer_deadline, answering).await {
            Ok(Ok(ReviewTurn::Answered(reply))) => parse_verdict(&reply),
            Ok(Err(reason)) => PhaseReviewOutcome::Unavailable(reason),
            Ok(Ok(ReviewTurn::OutOfRounds)) | Err(_) => self.unanswered(events, why).await,
        }
    }

    /// A reviewer that kept reading, or kept silent, when asked for its verdict.
    async fn unanswered(
        &self,
        events: &mut mpsc::Receiver<Event>,
        why: &str,
    ) -> PhaseReviewOutcome {
        if let Err(reason) = self.stop_turn(events).await {
            tracing::warn!(%reason, "the review turn would not stop");
        }
        PhaseReviewOutcome::Unavailable(format!(
            "the review {why} and gave no verdict when asked for one"
        ))
    }

    /// Cancel the running turn and wait for it to end, so none of its events reach the next one.
    async fn stop_turn(&self, events: &mut mpsc::Receiver<Event>) -> Result<(), String> {
        self.actions.send(Action::Cancel).await.map_err(|_| ENGINE_GONE)?;
        let ended = async {
            while let Some(event) = events.recv().await {
                if matches!(event, Event::TurnEnded { .. }) {
                    return Ok(());
                }
            }
            Err("the review engine closed before the turn ended".to_string())
        };
        tokio::time::timeout(STOP_GRACE, ended).await.unwrap_or_else(|_| {
            Err(format!("the review did not stop within {}s", STOP_GRACE.as_secs()))
        })
    }

    async fn submit(&self, content: String) -> Result<(), &'static str> {
        let message = Action::SubmitUserMessage { content, images: Vec::new(), remediation: None };
        self.actions.send(message).await.map_err(|_| ENGINE_GONE)
    }
}

/// What a reviewer that reached a limit is told.
fn verdict_now(why: &str) -> String {
    format!(
        "Stop reading: the review {why}. Give your verdict now from what you have already read, \
         without calling any tools. End with the same verdict line as before."
    )
}

#[async_trait::async_trait]
impl PhaseReviewer for ReviewAgent {
    async fn review(&self, request: PhaseReviewRequest) -> PhaseReviewOutcome {
        let phase = request.phase;
        let outcome = self.review_once(request).await;
        if let PhaseReviewOutcome::Unavailable(reason) = &outcome {
            tracing::warn!(phase, %reason, "the review did not produce a verdict");
        }
        outcome
    }
}

/// Read the review engine's events until its turn ends or it asks for tools past `rounds`.
///
/// Only assistant text counts toward the verdict. Tool calls and their results are the reviewer
/// working, not the reviewer answering, and folding them in would let a `grep` for "VERDICT" decide a
/// phase.
async fn collect_reply(
    events: &mut mpsc::Receiver<Event>,
    rounds: usize,
) -> Result<ReviewTurn, String> {
    let mut reply = String::new();
    let mut used = 0usize;
    while let Some(event) = events.recv().await {
        match event {
            Event::MessageCommitted { message, .. }
                if message.role == luxe_core::message::Role::Assistant =>
            {
                reply.push_str(&said(&message));
                if asks_for_tools(&message) {
                    used += 1;
                    tracing::debug!(rounds = used, "the reviewer is reading");
                    if used > rounds {
                        return Ok(ReviewTurn::OutOfRounds);
                    }
                }
            }
            Event::Error(message) => return Err(message),
            Event::TurnEnded { .. } => {
                tracing::info!(rounds = used, "the review turn ended");
                return Ok(ReviewTurn::Answered(reply));
            }
            _ => {}
        }
    }
    Err("the review engine closed before the turn ended".into())
}

/// The text blocks of a reply, each followed by a newline.
fn said(message: &luxe_core::message::Message) -> String {
    let mut text = String::new();
    for block in &message.content {
        if let luxe_core::ContentBlock::Text(part) = block {
            text.push_str(part);
            text.push('\n');
        }
    }
    text
}

fn asks_for_tools(message: &luxe_core::message::Message) -> bool {
    message.content.iter().any(|block| matches!(block, luxe_core::ContentBlock::ToolCall { .. }))
}

#[cfg(test)]
mod tests;
