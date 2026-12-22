//! Results — what a command prints into the thread, worded as the terminal words it.
//!
//! A compaction and a context report arrive as events of their own. The terminal rewrites one line
//! in place and draws the other as a table; a thread can only append text, so each is a plain
//! paragraph like the notices, and the figures read the same as in the terminal's copyable form.

use agent_client_protocol_schema::v1::SessionUpdate;
use luxe_core::context_report::{format_tokens, ContextComposition};
use luxe_core::Event;

use super::fence;

/// What the thread says once `/new` has loaded its session: the editor keeps the old messages on
/// screen, so the thread says they are no longer what the model sees.
pub(in crate::cli::acp) const NEW_SESSION: &str =
    "Started a new luxe session. What is above is kept, but is no longer in context.";

/// `text` as a paragraph of the agent's message, apart from what comes before and after.
///
/// The editor draws message text as Markdown, which joins a report's lines into one paragraph and
/// loses its columns, so text of several lines goes in a `text` block.
pub(in crate::cli::acp) fn paragraph(text: &str) -> SessionUpdate {
    let body = match text.contains('\n') {
        true => fence::fenced_as("text", text),
        false => text.to_string(),
    };
    SessionUpdate::AgentMessageChunk(super::chunk(&format!("\n\n{body}\n\n")))
}

/// The text `event` adds to the thread, for the events that are a command's result.
pub(super) fn text_of(event: &Event) -> Option<String> {
    match event {
        Event::CompactionStarted { tokens_before } => Some(format!(
            "Compacting the conversation — {} of context…",
            format_tokens(*tokens_before)
        )),
        Event::CompactionDone { tokens_before, tokens_after } => Some(format!(
            "Compacted the conversation — {} → {} of context.",
            format_tokens(*tokens_before),
            format_tokens(*tokens_after)
        )),
        Event::CompactionStopped => Some("Compaction stopped.".to_string()),
        Event::ContextComposition(report) => Some(context_text(report)),
        _ => None,
    }
}

/// A `/context` report: the model and fill, a line a part, then what to do about it.
fn context_text(report: &ContextComposition) -> String {
    let mut out = format!("[context] {}  {}", report.model, format_tokens(report.used_tokens));
    match report.used_pct() {
        Some(pct) => {
            let window = format_tokens(u64::from(report.context_window));
            out.push_str(&format!(" of {window} ({pct:.0}%)\n"));
        }
        None => out.push('\n'),
    }
    for slice in &report.slices {
        out.push_str(&format!("  {:<14} {}\n", slice.part.label(), format_tokens(slice.tokens)));
    }
    for finding in &report.findings {
        out.push_str(&format!("  - {}\n", finding.text));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests;
