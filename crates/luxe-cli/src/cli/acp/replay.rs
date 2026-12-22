//! Replay — a stored conversation as the updates that would have shown it, for `session/load`.
//!
//! The engine reports a session's active path as messages when it opens one. The editor has no
//! transcript of its own for a session it didn't have open, so each message is told again: the
//! person's words, the model's reasoning and answer, and a card for each call in the state it
//! ended in. Cards go through the translator that draws live ones, so a replayed card reads as
//! it did when it ran.

use agent_client_protocol_schema::v1::SessionUpdate;
use luxe_core::activity::failure_reason;
use luxe_core::event::SessionMessage;
use luxe_core::message::{ContentBlock, Role, ToolOutput};
use luxe_core::{describe_call, tool_card_body, ToolActivity, ToolActivityState};

use crate::activity_projector::bounded_display;

use super::updates::{chunk, Translator};

/// The updates that replay `messages`, in the order they were had.
pub(super) fn updates(
    messages: &[SessionMessage],
    translator: &mut Translator,
) -> Vec<SessionUpdate> {
    let mut told = Vec::new();
    let mut open: Vec<ToolActivity> = Vec::new();
    for stored in messages {
        match stored.message.role {
            Role::User => told.extend(person(&stored.message.content)),
            Role::Assistant => told.extend(model(stored, translator, &mut open)),
            Role::Tool => told.extend(results(&stored.message.content, translator, &mut open)),
            Role::System => {}
        }
    }
    told.extend(interrupted(translator, open));
    told
}

/// The person's words, by block, as they typed them.
fn person(content: &[ContentBlock]) -> Vec<SessionUpdate> {
    luxe_core::briefs::readers_words(content)
        .into_iter()
        .map(|(_, text)| SessionUpdate::UserMessageChunk(chunk(&text)))
        .collect()
}

/// The model's reasoning and answer, and a card opened for each call it made.
fn model(
    stored: &SessionMessage,
    translator: &mut Translator,
    open: &mut Vec<ToolActivity>,
) -> Vec<SessionUpdate> {
    let root = luxe_core::ToolContext::working_dir();
    let mut told = Vec::new();
    for block in &stored.message.content {
        match block {
            ContentBlock::Thinking { text, .. } if !text.is_empty() => {
                told.push(SessionUpdate::AgentThoughtChunk(chunk(text)));
            }
            ContentBlock::Text(text) if !text.is_empty() => {
                told.push(SessionUpdate::AgentMessageChunk(chunk(text)));
            }
            ContentBlock::ToolCall { id, name, arguments } => {
                translator.remember_arguments(id, arguments);
                let label = bounded_display(&describe_call(name, arguments, &root));
                let mut call = ToolActivity::running("replay", id.clone(), name.clone(), label, 0);
                call.card_body = tool_card_body(name, arguments, &root);
                open.push(call);
            }
            _ => {}
        }
    }
    told
}

/// A finished card for each call `content` answers, in the state its result put it in.
fn results(
    content: &[ContentBlock],
    translator: &mut Translator,
    open: &mut Vec<ToolActivity>,
) -> Vec<SessionUpdate> {
    let mut told = Vec::new();
    for block in content {
        let ContentBlock::ToolResult { call_id, content, is_error } = block else { continue };
        let Some(at) = open.iter().position(|call| &call.call_id == call_id) else { continue };
        let mut call = open.remove(at);
        let output = bounded_display(&output_text(content));
        call.state =
            if *is_error { ToolActivityState::Failed } else { ToolActivityState::Succeeded };
        call.summary = Some(match is_error {
            true => failure_reason(&output),
            false => "Completed".to_string(),
        });
        call.output_preview = Some(output);
        told.push(translator.card(&call));
    }
    told
}

/// A card for each call that never got a result, ended as the terminal marks it.
fn interrupted(translator: &mut Translator, open: Vec<ToolActivity>) -> Vec<SessionUpdate> {
    open.into_iter()
        .map(|mut call| {
            call.state = ToolActivityState::Interrupted;
            call.summary = Some("Interrupted after session ended".to_string());
            translator.card(&call)
        })
        .collect()
}

/// What a tool said, with an image as the placeholder the terminal shows for one.
fn output_text(content: &[ToolOutput]) -> String {
    let words = |output: &ToolOutput| match output {
        ToolOutput::Text(text) => text.clone(),
        ToolOutput::Image { .. } => "[image output]".to_string(),
    };
    content.iter().map(words).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests;
