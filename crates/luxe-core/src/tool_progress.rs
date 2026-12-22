//! tool_progress — how a running tool reports its output so far, when a front-end asked for it.
//!
//! A tool doesn't know its own call id, and giving every [`crate::ToolContext`] a field for it
//! would touch every place one is built. Dispatch instead scopes the call with a [`ToolProgress`]
//! and the tool reads it with [`current`]. Streaming is off unless the registry was told to
//! (`ToolRegistry::with_progress_streaming`), so only a front-end that shows live output pays for
//! it.

use tokio::sync::mpsc;

use crate::event::Event;

tokio::task_local! {
    static CURRENT: ToolProgress;
}

/// Where the call this task is running reports its output so far.
#[derive(Debug, Clone)]
pub struct ToolProgress {
    call_id: String,
    events: mpsc::Sender<Event>,
}

impl ToolProgress {
    /// A reporter for `call_id` that sends on `events`.
    pub fn new(call_id: impl Into<String>, events: mpsc::Sender<Event>) -> Self {
        Self { call_id: call_id.into(), events }
    }

    /// Reports `chunk` as the output the call has produced so far.
    ///
    /// Drops it when the channel is full rather than waiting: output so far is replaced by the
    /// next report, so a slow reader loses nothing it needs, and a tool never blocks on a UI.
    pub fn report(&self, chunk: String) {
        let event = Event::ToolProgress { call_id: self.call_id.clone(), chunk };
        // A full or closed channel means the reader is behind or gone; the next report supersedes
        let _ = self.events.try_send(event);
    }
}

/// Runs `future` with `progress` as the reporter [`current`] returns inside it.
pub async fn scope<F: std::future::Future>(progress: ToolProgress, future: F) -> F::Output {
    CURRENT.scope(progress, future).await
}

/// The reporter for the call the calling task is running, when streaming was asked for.
pub fn current() -> Option<ToolProgress> {
    CURRENT.try_with(Clone::clone).ok()
}

#[cfg(test)]
mod tests;
