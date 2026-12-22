use luxe_core::event::SessionMessage;
use luxe_core::session::{Entry, EntryKind};
use serde_json::{json, Value};

use super::*;

/// A stored session as `session/load` meets it: the real lines of a `.luxe/sessions/*.jsonl`
/// (one `read` of a screenshot and the answer to it), with the screenshot's bytes and a
/// provider's reasoning token cut short. Its messages are what the engine reports as loaded.
const STORED: &str = include_str!("fixtures/stored_session.jsonl");

fn stored_messages() -> Vec<SessionMessage> {
    STORED
        .lines()
        .map(|line| serde_json::from_str::<Entry>(line).expect("a stored entry"))
        .filter_map(|entry| match entry.kind {
            EntryKind::Message(message) => Some(SessionMessage { entry_id: entry.id, message }),
            _ => None,
        })
        .collect()
}

fn replayed(messages: &[SessionMessage]) -> Vec<Value> {
    let mut translator = Translator::new("/home/me/luxe".into());
    updates(messages, &mut translator)
        .iter()
        .map(|update| serde_json::to_value(update).expect("serializes"))
        .collect()
}

fn kinds(wire: &[Value]) -> Vec<&str> {
    wire.iter().map(|update| update["sessionUpdate"].as_str().expect("a kind")).collect()
}

/// The conversation comes back in the order it was had: the person's words, the call and its
/// card, the model's reasoning, then its answer.
#[test]
fn a_stored_session_replays_in_the_order_it_was_had() {
    let wire = replayed(&stored_messages());
    assert_eq!(
        kinds(&wire),
        ["user_message_chunk", "tool_call", "agent_thought_chunk", "agent_message_chunk"]
    );
}

/// The person's message is theirs, as they typed it.
#[test]
fn the_persons_message_is_replayed_as_they_wrote_it() {
    let wire = replayed(&stored_messages());
    assert_eq!(
        wire[0]["content"]["text"],
        "Use the read tool on the file luxe-issue.png. Then tell me in one sentence what the \
         image shows — specifically, what kind of application is in the screenshot."
    );
}

/// The call is one card, already finished: a replayed history has no call still running.
#[test]
fn a_call_replays_as_one_finished_card() {
    let wire = replayed(&stored_messages());
    let card = &wire[1];
    assert_eq!(card["toolCallId"], "call_ou2iACzE1YhMNUFIjxsVBjUi");
    assert_eq!(card["kind"], "read");
    assert_eq!(card["status"], "completed");
}

/// The card shows what the tool said, as a live one does, and not the screenshot's bytes.
#[test]
fn the_card_shows_the_tools_words_not_the_images_bytes() {
    let wire = replayed(&stored_messages());
    let shown = wire[1]["content"][0]["content"]["text"].as_str().expect("text");
    assert!(shown.contains("luxe-issue.png: PNG image, 2536x1390, 257 KB."), "{shown}");
    assert!(!shown.contains("iVBOR"), "{shown}");
}

/// The model's reasoning and answer are replayed as what they are.
#[test]
fn reasoning_and_the_answer_are_replayed_as_themselves() {
    let wire = replayed(&stored_messages());
    assert!(wire[2]["content"]["text"]
        .as_str()
        .expect("text")
        .starts_with("**Identifying application type**"));
    assert_eq!(
        wire[3]["content"]["text"],
        "The screenshot shows a terminal-based AI coding assistant/chat application."
    );
}

fn message(role: &str, blocks: Value) -> SessionMessage {
    let line = json!({ "id": format!("e-{role}"), "parent_id": null, "ts": 1,
        "kind": { "kind": "message", "data": { "role": role, "content": blocks } } });
    let entry: Entry = serde_json::from_value(line).expect("an entry");
    match entry.kind {
        EntryKind::Message(message) => SessionMessage { entry_id: entry.id, message },
        other => panic!("{other:?}"),
    }
}

/// A call that never got a result (the session ended mid-call) isn't shown as still running: the
/// editor would wait on it forever. It reads as failed, the way the terminal marks it interrupted.
#[test]
fn a_call_with_no_result_is_not_left_running() {
    let call = message(
        "assistant",
        json!([{ "type": "tool_call", "content":
            { "id": "c1", "name": "bash", "arguments": { "command": "cargo test" } } }]),
    );
    let wire = replayed(&[call]);
    assert_eq!(kinds(&wire), ["tool_call"]);
    assert_eq!(wire[0]["status"], "failed");
}

/// A failed call replays failed.
#[test]
fn a_failed_call_replays_failed() {
    let call = message(
        "assistant",
        json!([{ "type": "tool_call", "content":
            { "id": "c1", "name": "bash", "arguments": { "command": "false" } } }]),
    );
    let result = message(
        "tool",
        json!([{ "type": "tool_result", "content":
            { "call_id": "c1", "is_error": true,
              "content": [{ "type": "text", "content": "exit status 1" }] } }]),
    );
    let wire = replayed(&[call, result]);
    assert_eq!(wire[0]["status"], "failed");
}

/// The note luxe adds for the model about the editor isn't the person's, and isn't replayed as
/// theirs (the first block is theirs; what rides after it is not).
#[test]
fn the_editor_note_is_not_replayed_as_the_persons_words() {
    let brief = crate::cli::acp::session_brief(None);
    let user = message(
        "user",
        json!([{ "type": "text", "content": "hello" }, { "type": "text", "content": brief }]),
    );
    let wire = replayed(&[user]);
    assert_eq!(wire.len(), 1, "{wire:?}");
    assert_eq!(wire[0]["content"]["text"], "hello");
}

/// A system message isn't part of the conversation the person had, and a message with nothing
/// to show adds nothing.
#[test]
fn what_the_person_never_saw_is_not_replayed() {
    let system = message("system", json!([{ "type": "text", "content": "You are luxe." }]));
    let empty = message("assistant", json!([{ "type": "text", "content": "" }]));
    assert_eq!(replayed(&[system, empty]).len(), 0);
}

/// The whole card, pinned to what the live path draws for the same call: the title the engine
/// gives a `read` (offset 1, limit 1 is lines 1-2), the tool's own words fenced as a `png` file's
/// are, the image as the placeholder the terminal shows, and the file to open at the line read.
#[test]
fn the_card_is_the_one_a_live_call_draws() {
    let wire = replayed(&stored_messages());
    // Built as the translator builds it, so the expectation holds where a path joins with `\\`
    let opened = std::path::Path::new("/home/me/luxe").join("luxe-issue.png");
    let opened = opened.to_string_lossy();
    assert_eq!(
        wire[1],
        json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_ou2iACzE1YhMNUFIjxsVBjUi",
            "title": "read  luxe-issue.png:1-2",
            "kind": "read",
            "status": "completed",
            "content": [{ "type": "content", "content": { "type": "text", "text":
                "```png\nluxe-issue.png: PNG image, 2536x1390, 257 KB. Shown at 1568x859 \u{2014} \
                 the file is unchanged. The image itself follows; a model without vision sees \
                 only this line.\n[image output]\n```" } }],
            "locations": [{ "path": opened, "line": 1 }]
        })
    );
}

// Split so the source holds no token-shaped literal for a secret scanner to flag
const TOKEN: &str = concat!("ghp_", "0123456789abcdefghijABCDEFGHIJklmnop");

/// A call and its result, each carrying a token: the command that was run and what it printed.
fn call_with_token_in(command: &str, output: &str) -> Vec<SessionMessage> {
    let call = message(
        "assistant",
        json!([{ "type": "tool_call", "content":
            { "id": "c1", "name": "bash", "arguments": { "command": command } } }]),
    );
    let result = message(
        "tool",
        json!([{ "type": "tool_result", "content": { "call_id": "c1", "is_error": false,
            "content": [{ "type": "text", "content": output }] } }]),
    );
    vec![call, result]
}

/// A replayed card is scrubbed as a live one is: a stored session can hold a token a tool printed
/// or a command carried, and replaying must not hand it to the editor. Breaks if the output isn't
/// redacted.
#[test]
fn a_token_in_a_tools_output_is_not_replayed() {
    let wire = replayed(&call_with_token_in("env", &format!("GITHUB_TOKEN={TOKEN}")));
    let card = wire[0].to_string();
    assert!(!card.contains(TOKEN), "{card}");
    assert!(card.contains("[REDACTED_GITHUB_TOKEN]"), "{card}");
}

/// The same for the command the card is titled with, and the arguments it keeps. Breaks if the
/// label isn't redacted.
#[test]
fn a_token_in_a_command_is_not_replayed() {
    let wire = replayed(&call_with_token_in(&format!("curl -H 'Authorization: {TOKEN}'"), "ok"));
    let card = wire[0].to_string();
    assert!(!card.contains(TOKEN), "{card}");
}

/// A very long output is cut as a live card's is, at the preview limit, with an ellipsis. Breaks
/// if the output goes into the card whole.
#[test]
fn a_long_output_is_cut_as_a_live_card_cuts_it() {
    let wire = replayed(&call_with_token_in("yes", &"x".repeat(50_000)));
    let text = wire[0]["content"][0]["content"]["text"].as_str().expect("a body");
    assert!(text.chars().count() < 2_100, "{} characters", text.chars().count());
    assert!(text.contains('…'));
}

/// A failed call's reason, shown as its card's words, is scrubbed too.
#[test]
fn a_token_in_a_failure_is_not_replayed() {
    let mut messages = call_with_token_in("env", &format!("denied for {TOKEN}"));
    messages[1] = message(
        "tool",
        json!([{ "type": "tool_result", "content": { "call_id": "c1", "is_error": true,
            "content": [{ "type": "text", "content": format!("denied for {TOKEN}") }] } }]),
    );
    let card = replayed(&messages)[0].to_string();
    assert!(!card.contains(TOKEN), "{card}");
}
