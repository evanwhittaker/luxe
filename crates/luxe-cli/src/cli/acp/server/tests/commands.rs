//! Slash commands over the wire: a prompt that names one runs it and ends when the engine says so.

use super::*;

pub(super) fn compact_prompt(id: u64, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/prompt",
        "params": { "sessionId": "s1", "prompt": [{ "type": "text", "text": text }] } })
}

/// Pinned to the prompt Zed sends for `/compact the API decisions`: one text block reading
/// `/name args`. It runs the command rather than reaching the model, with the text after the
/// name as the focus.
#[tokio::test]
async fn compact_runs_the_command_with_its_focus() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/compact the API decisions")).await;
    let action = editor.action().await;
    assert!(
        matches!(&action, Action::CompactNow { focus } if focus.as_deref() == Some("the API decisions")),
        "{action:?}"
    );
}

#[tokio::test]
async fn compact_with_nothing_after_it_has_no_focus() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/compact")).await;
    assert!(matches!(editor.action().await, Action::CompactNow { focus: None }));
}

#[tokio::test]
async fn context_asks_the_engine_for_its_report() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/context")).await;
    assert!(matches!(editor.action().await, Action::RequestContextComposition));
}

/// The prompt is answered when the engine says the command is over, and not before: Zed shows the
/// thread as busy until then and would let a second prompt in on an early answer.
#[tokio::test]
async fn a_command_prompt_ends_when_the_engine_finishes_it() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/context")).await;
    editor.action().await;
    editor.emit(Event::Notice("a result".into())).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "\n\na result\n\n");
    editor.emit(Event::CommandFinished).await;
    assert_eq!(
        editor.next().await,
        json!({ "jsonrpc": "2.0", "id": 2, "result": { "stopReason": "end_turn" } })
    );
}

/// What isn't a command is the model's, as typed: an unlisted name, a path, a slash in a sentence.
#[tokio::test]
async fn a_slash_that_is_not_a_command_goes_to_the_model_as_typed() {
    for text in ["/review the diff", "/etc/hosts is wrong", "run /compact now"] {
        let mut editor = Harness::start();
        editor.open_session().await;
        editor.send(compact_prompt(2, text)).await;
        let Action::SubmitUserMessage { content, .. } = editor.action().await else {
            panic!("{text} should reach the model");
        };
        assert_eq!(content, text);
    }
}

/// A command with something attached isn't a bare command: the attachment is the user's and goes
/// with the text to the model, so a pasted file doesn't become a compaction focus.
#[tokio::test]
async fn a_command_with_an_attachment_goes_to_the_model() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/prompt",
            "params": { "sessionId": "s1", "prompt": [
                { "type": "text", "text": "/compact" },
                { "type": "resource_link", "uri": "file:///work/app/src/lib.rs", "name": "lib.rs" }
            ] } }))
        .await;
    assert!(matches!(editor.action().await, Action::SubmitUserMessage { .. }));
}

/// A second prompt while a command runs is refused like one during a turn.
#[tokio::test]
async fn a_second_prompt_while_a_command_runs_is_refused() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/context")).await;
    editor.action().await;
    editor.send(compact_prompt(3, "hello")).await;
    assert_eq!(editor.next().await["error"]["code"], -32600);
}

/// Reports `event`, then waits until the session has handled it: an event that makes a thread
/// update follows it, and the pump handles events in order.
async fn report(editor: &mut Harness, event: Event) {
    editor.emit(event).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "ok".into() }).await;
    editor.next().await;
}

fn usage_event(calls: u64, cost_usd: f64) -> Event {
    use luxe_core::usage::{SessionUsage, UsageSource, UsageTotals};
    let totals = UsageTotals {
        calls,
        prompt_tokens: 12_300,
        completion_tokens: 900,
        cost_usd,
        ..UsageTotals::default()
    };
    Event::SessionUsage(SessionUsage::single(UsageSource::default(), totals))
}

/// `/cost` is answered from the figures the session has already reported, in the thread, with no
/// round trip to the engine, and the prompt ends at once. The text is the terminal's (`/cost` in
/// `luxe-tui`'s `cost_report`), so the two read alike.
#[tokio::test]
async fn cost_answers_from_the_sessions_figures_without_the_engine() {
    let mut editor = Harness::start();
    editor.open_session().await;
    report(&mut editor, usage_event(3, 0.5)).await;
    editor.send(compact_prompt(2, "/cost")).await;
    let said = editor.next().await["params"]["update"]["content"]["text"]
        .as_str()
        .expect("text")
        .to_string();
    assert!(
        said.starts_with("\n\n```text\nSession cost\n  total        $0.50   over 3 calls"),
        "{said}"
    );
    assert!(said.ends_with("\n```\n\n"), "{said}");
    assert!(said.contains("↑12.3k in · ↓900 out"), "{said}");
    assert_eq!(
        editor.next().await,
        json!({ "jsonrpc": "2.0", "id": 2, "result": { "stopReason": "end_turn" } })
    );
    assert!(editor.actions.try_recv().is_err(), "nothing was sent to the engine");
}

/// Before any provider call there is nothing to add up, and it says so as the terminal does.
#[tokio::test]
async fn cost_before_any_call_says_so() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/cost")).await;
    let said = editor.next().await["params"]["update"]["content"]["text"].clone();
    assert_eq!(said, "\n\nNo provider calls yet this session.\n\n");
    assert_eq!(editor.next().await["result"]["stopReason"], "end_turn");
}

/// The figures are the newest the session reported, not the first.
#[tokio::test]
async fn cost_shows_the_latest_figures() {
    let mut editor = Harness::start();
    editor.open_session().await;
    report(&mut editor, usage_event(1, 0.1)).await;
    report(&mut editor, usage_event(4, 0.9)).await;
    editor.send(compact_prompt(2, "/cost")).await;
    let said = editor.next().await["params"]["update"]["content"]["text"].clone();
    assert!(said.as_str().expect("text").contains("$0.90   over 4 calls"), "{said}");
}

/// `/new` runs `NewSession`; when the engine has loaded the fresh session the thread says what
/// happened, since the editor keeps the old messages on screen, and the prompt ends.
#[tokio::test]
async fn new_starts_a_fresh_session_and_says_so() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/new")).await;
    assert!(matches!(editor.action().await, Action::NewSession));
    editor.emit(Event::SessionLoaded { session_id: "s2".into(), messages: vec![] }).await;
    let said = editor.next().await["params"]["update"]["content"]["text"].clone();
    assert_eq!(
        said,
        "\n\nStarted a new luxe session. What is above is kept, but is no longer in context.\n\n"
    );
    editor.emit(Event::CommandFinished).await;
    assert_eq!(editor.next().await["result"]["stopReason"], "end_turn");
}

/// Words after `/new` don't turn it into a message.
#[tokio::test]
async fn new_with_words_after_it_is_still_the_command() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/new please")).await;
    assert!(matches!(editor.action().await, Action::NewSession));
}

/// A `/compact` the editor cancels answers `cancelled`, not `end_turn`: the plan maps a cancel to
/// that stop reason, and the editor shows the stop as the person's own. Breaks if a command's
/// prompt ignores that a `session/cancel` came while it ran.
#[tokio::test]
async fn a_cancelled_command_ends_cancelled() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/compact")).await;
    assert!(matches!(editor.action().await, Action::CompactNow { .. }));
    editor.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": "s1" } })).await;
    assert!(matches!(editor.action().await, Action::Cancel));
    editor.emit(Event::CommandFinished).await;
    assert_eq!(editor.next().await["result"]["stopReason"], "cancelled");
}

/// A cancel that came before the prompt, or during an earlier one, doesn't cancel this one.
#[tokio::test]
async fn an_earlier_cancel_does_not_cancel_the_next_command() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": "s1" } })).await;
    assert!(matches!(editor.action().await, Action::Cancel));
    editor.send(compact_prompt(2, "/compact")).await;
    editor.action().await;
    editor.emit(Event::CommandFinished).await;
    assert_eq!(editor.next().await["result"]["stopReason"], "end_turn");
}

/// The engine loads its session when it starts too, and a thread that was only opened has nothing
/// to announce. Breaks if every `SessionLoaded` is worded, not just the one `/new` asked for.
#[tokio::test]
async fn a_session_load_nobody_asked_for_says_nothing() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.emit(Event::SessionLoaded { session_id: "s1".into(), messages: vec![] }).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "hi".into() }).await;
    let first = editor.next().await["params"]["update"]["content"]["text"].clone();
    assert_eq!(first, "hi");
}

/// Once `/new` has ended, a later load (another front-end joined to the session switched it) is
/// not `/new`'s to announce.
#[tokio::test]
async fn a_load_after_new_has_ended_says_nothing() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(compact_prompt(2, "/new")).await;
    editor.action().await;
    editor.emit(Event::CommandFinished).await;
    editor.next().await;
    editor.emit(Event::SessionLoaded { session_id: "s3".into(), messages: vec![] }).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "hi".into() }).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "hi");
}
