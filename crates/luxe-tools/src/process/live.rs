//! Live — a running command's output so far, reported to the front-end that asked to see it.
//!
//! The readers already fill the captures as bytes arrive, so a ticker only has to look. It
//! reports the end of the output, bounded, and only when it changed, so a noisy command costs one
//! small event per interval rather than one per line.

use std::time::Duration;

use luxe_core::tool_progress::ToolProgress;

use super::{Capture, Sink};

/// How often a running command's output is looked at.
pub(super) const LIVE_INTERVAL: Duration = Duration::from_millis(500);

/// How much of the end of the output a report carries.
pub(super) const LIVE_TAIL_BYTES: usize = 4_000;

/// The reporting task, which goes when the call does.
pub(super) struct Ticker(tokio::task::JoinHandle<()>);

impl Drop for Ticker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Starts reporting `stdout` and `stderr` to `progress` every `interval`.
pub(super) fn start(
    progress: ToolProgress,
    stdout: Sink,
    stderr: Sink,
    interval: Duration,
) -> Ticker {
    Ticker(tokio::spawn(async move {
        let mut last = String::new();
        let mut clock = tokio::time::interval(interval);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            clock.tick().await;
            let shown = live_text(&stdout, &stderr);
            if shown.is_empty() || shown == last {
                continue;
            }
            progress.report(shown.clone());
            last = shown;
        }
    }))
}

/// The end of what both streams hold, as a card shows it: stdout then stderr, cut to the last
/// [`LIVE_TAIL_BYTES`] at a character boundary with a mark where it was cut.
pub(super) fn live_text(stdout: &Sink, stderr: &Sink) -> String {
    let both = [text_of(stdout), text_of(stderr)]
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let both = both.trim_end();
    if both.len() <= LIVE_TAIL_BYTES {
        return both.to_string();
    }
    let start = crate::output_limit::ceil_boundary(both, both.len() - LIVE_TAIL_BYTES);
    format!("… {}", &both[start..])
}

fn text_of(sink: &Sink) -> String {
    sink.lock()
        .map(|capture: std::sync::MutexGuard<'_, Capture>| capture.text())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
