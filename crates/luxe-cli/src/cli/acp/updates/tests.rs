use super::*;
use luxe_core::activity::ToolCardBody;
use luxe_core::event::StopReason as Ended;
use luxe_core::text_files::EditorChanges;
use serde_json::{json, Value};
use std::path::Path;

/// The path the translator makes of `relative` in the session folder, built the way it builds it
/// so the expectation holds where a path joins with a backslash.
fn at(relative: &str) -> String {
    Path::new("/work/app").join(relative).to_string_lossy().into_owned()
}

fn wire(update: &SessionUpdate) -> Value {
    serde_json::to_value(update).expect("an update serializes")
}

fn card(call: &str, name: &str, state: ToolActivityState) -> Event {
    let mut activity = ToolActivity::running("s1", call, name, format!("{name} label"), 0);
    activity.state = state;
    Event::ToolActivityUpdated(Box::new(activity))
}

/// Pinned to the v1 wire shape Zed reads (`session/update` → `update`).
#[test]
fn streamed_text_is_a_message_chunk_and_thinking_a_thought_chunk() {
    let mut translator = Translator::new("/work/app".into());
    let text = translator.translate(&Event::TokenDelta { block: 0, delta: "hi".into() });
    assert_eq!(
        wire(&text[0]),
        json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "hi" } })
    );
    let thought = translator.translate(&Event::ThinkingDelta { block: 0, delta: "hmm".into() });
    assert_eq!(wire(&thought[0])["sessionUpdate"], "agent_thought_chunk");
}

#[test]
fn an_empty_delta_sends_nothing() {
    let mut translator = Translator::new("/work/app".into());
    assert!(translator.translate(&Event::TokenDelta { block: 0, delta: String::new() }).is_empty());
    assert!(translator.translate(&Event::TurnStarted).is_empty());
}

/// ACP announces a call once and changes it after; a second `tool_call` would draw a second card.
#[test]
fn a_tool_call_is_announced_once_then_updated() {
    let mut translator = Translator::new("/work/app".into());
    let first = wire(&translator.translate(&card("c1", "bash", ToolActivityState::Running))[0]);
    assert_eq!(first["sessionUpdate"], "tool_call");
    assert_eq!(first["toolCallId"], "c1");
    assert_eq!(first["title"], "bash  bash label");
    assert_eq!(first["kind"], "execute");
    assert_eq!(first["status"], "in_progress");

    let done = wire(&translator.translate(&card("c1", "bash", ToolActivityState::Succeeded))[0]);
    assert_eq!(done["sessionUpdate"], "tool_call_update");
    assert_eq!(done["toolCallId"], "c1");
    assert_eq!(done["status"], "completed");
}

#[test]
fn every_way_a_call_stops_short_is_a_failure() {
    for state in
        [ToolActivityState::Failed, ToolActivityState::Cancelled, ToolActivityState::Interrupted]
    {
        assert_eq!(status(state), ToolCallStatus::Failed, "{state:?}");
    }
    assert_eq!(status(ToolActivityState::Queued), ToolCallStatus::Pending);
    assert_eq!(status(ToolActivityState::Composing), ToolCallStatus::Pending);
}

#[test]
fn a_finished_call_shows_its_card_body_fenced() {
    let mut translator = Translator::new("/work/app".into());
    let mut activity = ToolActivity::running("s1", "c1", "grep", "grep x", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.output_preview = Some("preview".into());
    activity.card_body =
        Some(ToolCardBody { text: "a.rs:1: x\n".into(), total_lines: 1, collapsed_lines: None });
    let update = wire(&translator.translate(&Event::ToolActivityUpdated(Box::new(activity)))[0]);
    assert_eq!(update["content"][0]["content"]["text"], "```\na.rs:1: x\n```");
}

#[test]
fn a_running_call_shows_no_output_yet() {
    let mut translator = Translator::new("/work/app".into());
    let mut activity = ToolActivity::running("s1", "c1", "grep", "grep x", 0);
    activity.output_preview = Some("partial".into());
    let update = wire(&translator.translate(&Event::ToolActivityUpdated(Box::new(activity)))[0]);
    assert!(update.get("content").is_none_or(|content| content == &json!([])), "{update}");
}

/// A permission prompt lands on the card of the call it's about: the newest open call to that tool.
#[test]
fn the_open_call_is_the_newest_unfinished_one_for_that_tool() {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&card("c1", "bash", ToolActivityState::Running));
    translator.translate(&card("c1", "bash", ToolActivityState::Succeeded));
    translator.translate(&card("c2", "edit", ToolActivityState::Running));
    assert_eq!(translator.open_call("bash"), None, "c1 has ended");
    translator.translate(&card("c3", "bash", ToolActivityState::Queued));
    assert_eq!(translator.open_call("bash"), Some("c3"));
    assert_eq!(translator.open_call("edit"), Some("c2"));
}

#[test]
fn a_turn_ends_with_the_reason_the_editor_knows() {
    assert_eq!(stop_reason(&Ended::EndTurn), Ok(StopReason::EndTurn));
    assert_eq!(stop_reason(&Ended::Other("cancelled".into())), Ok(StopReason::Cancelled));
    assert_eq!(stop_reason(&Ended::Other("tool limit".into())), Ok(StopReason::MaxTurnRequests));
    assert_eq!(stop_reason(&Ended::Other("truncated".into())), Ok(StopReason::MaxTokens));
    assert_eq!(stop_reason(&Ended::Other("prompt blocked".into())), Ok(StopReason::Refusal));
    assert_eq!(stop_reason(&Ended::Other("error".into())), Err(()));
    assert_eq!(stop_reason(&Ended::Other("something new".into())), Ok(StopReason::EndTurn));
}

#[test]
fn tools_get_the_kind_that_picks_their_icon() {
    assert_eq!(kind("read"), ToolKind::Read);
    assert_eq!(kind("edit"), ToolKind::Edit);
    assert_eq!(kind("grep"), ToolKind::Search);
    assert_eq!(kind("bash"), ToolKind::Execute);
    assert_eq!(kind("web_fetch"), ToolKind::Fetch);
    assert_eq!(kind("mcp"), ToolKind::Other);
}

/// An assistant message carrying `calls` (id, tool, arguments), as the engine commits it before it
/// dispatches any of them.
fn committed(calls: &[(&str, &str, Value)]) -> Event {
    use luxe_core::message::{ContentBlock as Block, Message, Role};
    let content = calls
        .iter()
        .map(|(id, name, arguments)| Block::ToolCall {
            id: (*id).into(),
            name: (*name).into(),
            arguments: arguments.clone(),
        })
        .collect();
    Event::MessageCommitted {
        session_id: "s1".into(),
        entry_id: luxe_core::session::EntryId::default(),
        message: Message { role: Role::Assistant, content },
    }
}

/// The card announced for `call`, after `calls` were committed.
fn announced(calls: &[(&str, &str, Value)], call: &str, tool: &str) -> Value {
    let mut translator = Translator::new("/work/app".into());
    assert!(translator.translate(&committed(calls)).is_empty(), "a commit announces nothing");
    wire(&translator.translate(&card(call, tool, ToolActivityState::Running))[0])
}

/// A `read`, `edit` or `write` card names the file it touches, as the absolute path Zed opens, and
/// a `read` from an offset names the line.
///
/// Pinned to the shape Zed reads (`locations: [{ path, line }]`, `line` 1-based). Breaks if the
/// path stays relative (Zed can't open it), the line is dropped, or the key is spelled differently.
#[test]
fn a_file_tool_card_names_its_file_and_line() {
    let read = announced(
        &[("c1", "read", json!({ "path": "src/main.rs", "offset": 40, "limit": 10 }))],
        "c1",
        "read",
    );
    assert_eq!(read["locations"], json!([{ "path": at("src/main.rs"), "line": 40 }]));

    let edit =
        announced(&[("c1", "edit", json!({ "path": at("a.rs"), "edits": [] }))], "c1", "edit");
    assert_eq!(edit["locations"], json!([{ "path": at("a.rs") }]));

    let write =
        announced(&[("c1", "write", json!({ "path": "b.rs", "content": "x" }))], "c1", "write");
    assert_eq!(write["locations"], json!([{ "path": at("b.rs") }]));
}

/// A tool that isn't about one file, or a call with no path, gets no locations.
///
/// Breaks if every card is given a location (a `grep` would point at nothing) or a pathless call
/// invents one.
#[test]
fn a_card_with_no_single_file_has_no_locations() {
    let grep = announced(&[("c1", "grep", json!({ "pattern": "x", "path": "src" }))], "c1", "grep");
    assert!(grep.get("locations").is_none_or(|locations| locations == &json!([])), "{grep}");
    let bare = announced(&[("c1", "read", json!({}))], "c1", "read");
    assert!(bare.get("locations").is_none_or(|locations| locations == &json!([])), "{bare}");
}

/// A call the translator was never told about (its commit not seen) still gets a card, without
/// locations, rather than failing.
#[test]
fn a_card_for_a_call_never_committed_has_no_locations() {
    let mut translator = Translator::new("/work/app".into());
    let update = wire(&translator.translate(&card("c9", "read", ToolActivityState::Running))[0]);
    assert!(update.get("locations").is_none_or(|locations| locations == &json!([])), "{update}");
}

/// A translator for `/work/app` whose editor seam recorded one change to `a.rs`.
fn translator_with_change(old: Option<&str>, new: &str) -> Translator {
    let changes = EditorChanges::default();
    changes.record(Path::new(&at("a.rs")), old.map(str::to_string), new.to_string());
    Translator::new("/work/app".into()).with_changes(changes)
}

/// A seam that keeps changes, as the editor's does.
#[derive(Debug)]
struct Keeping(EditorChanges);

#[async_trait::async_trait]
impl TextFiles for Keeping {
    async fn read_text(&self, _: &Path) -> std::io::Result<String> {
        Ok(String::new())
    }
    async fn write_text(&self, _: &Path, _: &str) -> std::io::Result<()> {
        Ok(())
    }
    fn editor_changes(&self) -> Option<EditorChanges> {
        Some(self.0.clone())
    }
}

/// A session's translator shows the diffs of the seam the session was started with, and a session
/// with no seam, or one that keeps none, shows none.
///
/// Breaks if the session's translator is built without the seam's changes: the card would carry no
/// diff however the editor wrote.
#[test]
fn a_sessions_translator_takes_its_diffs_from_the_seam_it_started_with() {
    let changes = EditorChanges::default();
    changes.record(Path::new(&at("a.rs")), Some("1".into()), "2".into());
    let seam = Keeping(changes);
    let mut translator = Translator::for_session("/work/app".into(), Some(&seam));
    translator.translate(&committed(&[("c1", "edit", json!({ "path": "a.rs" }))]));
    translator.translate(&card("c1", "edit", ToolActivityState::Running));
    let done = wire(&translator.translate(&card("c1", "edit", ToolActivityState::Succeeded))[0]);
    assert_eq!(done["content"][0]["type"], "diff");
    for none in [None, Some(&luxe_core::text_files::DiskTextFiles as &dyn TextFiles)] {
        let mut translator = Translator::for_session("/work/app".into(), none);
        translator.translate(&committed(&[("c1", "edit", json!({ "path": "a.rs" }))]));
        translator.translate(&card("c1", "edit", ToolActivityState::Running));
        let done =
            wire(&translator.translate(&card("c1", "edit", ToolActivityState::Succeeded))[0]);
        assert!(done.get("content").is_none_or(|content| content == &json!([])), "{done}");
    }
}

/// An `edit` or `write` card that ends carries the file's old and new text as a diff, in the shape
/// Zed reads (`type: "diff"`, `path`, `oldText`, `newText`), after the card's own text.
///
/// Breaks if the diff is attached while the call still runs (its change isn't recorded yet), is
/// missing its old text, or uses another spelling for a key.
#[test]
fn a_finished_edit_card_carries_the_files_diff() {
    for tool in ["edit", "write"] {
        let mut translator = translator_with_change(Some("one\n"), "two\n");
        let call = json!({ "path": "a.rs", "content": "two\n" });
        translator.translate(&committed(&[("c1", tool, call)]));
        let running = wire(&translator.translate(&card("c1", tool, ToolActivityState::Running))[0]);
        assert!(running.get("content").is_none_or(|content| content == &json!([])), "{running}");

        let done = wire(&translator.translate(&card("c1", tool, ToolActivityState::Succeeded))[0]);
        let diff = &done["content"][0];
        assert_eq!(
            diff,
            &json!({ "type": "diff", "path": at("a.rs"), "oldText": "one\n", "newText": "two\n" }),
            "{tool}: {done}"
        );
    }
}

/// A file the call created has no old text, which the wire leaves out rather than sending empty.
///
/// Breaks if a new file is sent with `oldText: ""`, which Zed would read as an emptied file.
#[test]
fn a_new_file_diff_has_no_old_text() {
    let mut translator = translator_with_change(None, "fn main() {}\n");
    translator.translate(&committed(&[("c1", "write", json!({ "path": "a.rs", "content": "x" }))]));
    translator.translate(&card("c1", "write", ToolActivityState::Running));
    let done = wire(&translator.translate(&card("c1", "write", ToolActivityState::Succeeded))[0]);
    assert_eq!(
        done["content"][0],
        json!({ "type": "diff", "path": at("a.rs"), "newText": "fn main() {}\n" })
    );
}

/// A failed call, a call with no recorded change, and a tool that isn't `edit` or `write` get no
/// diff.
///
/// Breaks if a diff is sent for a write that failed (the file did not change) or for a `read`.
#[test]
fn only_a_successful_edit_or_write_with_a_change_gets_a_diff() {
    let diffs = |tool: &str, state: ToolActivityState, translator: &mut Translator| {
        translator.translate(&committed(&[("c1", tool, json!({ "path": "a.rs" }))]));
        translator.translate(&card("c1", tool, ToolActivityState::Running));
        let done = wire(&translator.translate(&card("c1", tool, state))[0]);
        done["content"]
            .as_array()
            .is_some_and(|content| content.iter().any(|c| c["type"] == "diff"))
    };
    let mut failed = translator_with_change(Some("a"), "b");
    assert!(!diffs("edit", ToolActivityState::Failed, &mut failed));
    let mut read = translator_with_change(Some("a"), "b");
    assert!(!diffs("read", ToolActivityState::Succeeded, &mut read));
    let mut unrecorded = Translator::new("/work/app".into()).with_changes(EditorChanges::default());
    assert!(!diffs("edit", ToolActivityState::Succeeded, &mut unrecorded));
}

/// A call's arguments are kept only while its card is open: a `write` carries the whole file, and a
/// long session would otherwise hold every one it ever made.
///
/// Breaks if the arguments stay after the card ends, or go before the last update has read them (the
/// final update is the one that takes the diff).
#[test]
fn a_calls_arguments_are_dropped_once_its_card_ends() {
    let mut translator = Translator::new("/work/app".into());
    let calls = [("c1", "write", json!({ "path": "a.rs", "content": "x".repeat(1000) }))];
    translator.translate(&committed(&calls));
    translator.translate(&card("c1", "write", ToolActivityState::Running));
    assert_eq!(translator.remembered(), 1, "still needed while it runs");
    translator.translate(&card("c1", "write", ToolActivityState::Succeeded));
    assert_eq!(translator.remembered(), 0, "nothing to keep once it is over");
}

/// A call whose first card is already over (it failed before it ran) is dropped too, and a diff
/// still comes from its arguments before they go.
///
/// Breaks if arguments are dropped before the final update reads them, which would lose the diff.
#[test]
fn a_call_that_ends_on_its_first_card_still_gets_its_diff_then_is_dropped() {
    let mut translator = translator_with_change(Some("one\n"), "two\n");
    let calls = [("c1", "edit", json!({ "path": at("a.rs"), "edits": [] }))];
    translator.translate(&committed(&calls));
    let done = translator.translate(&card("c1", "edit", ToolActivityState::Succeeded));
    assert_eq!(wire(&done[0])["content"][0]["type"], "diff", "{:?}", wire(&done[0]));
    assert_eq!(translator.remembered(), 0);
}

/// An `edit` that spells its file `file_path`, `filePath` or `file` (all of which the tool takes)
/// gets the same location and diff as one that says `path`.
///
/// Breaks if the translator reads only `path`: the card would name no file and carry no diff, though
/// the edit went through.
#[test]
fn an_edit_under_any_accepted_spelling_gets_its_location_and_diff() {
    for key in ["path", "file_path", "filePath", "file"] {
        let mut translator = translator_with_change(Some("one\n"), "two\n");
        translator.translate(&committed(&[("c1", "edit", json!({ key: "a.rs", "edits": [] }))]));
        let first = wire(&translator.translate(&card("c1", "edit", ToolActivityState::Running))[0]);
        assert_eq!(first["locations"], json!([{ "path": at("a.rs") }]), "{key}");
        let done =
            wire(&translator.translate(&card("c1", "edit", ToolActivityState::Succeeded))[0]);
        assert_eq!(done["content"][0]["type"], "diff", "{key}: {done}");
    }
}

/// A `read` of several files names each, in the order the tool opens them, and the line applies to
/// every one.
///
/// Breaks if `paths` is ignored (no locations), only the first is named, or `path` doesn't lead.
#[test]
fn a_read_of_several_files_names_each_one() {
    let call = json!({ "path": "a.rs", "paths": ["b.rs", "a.rs", "c.rs"], "offset": 5 });
    let read = announced(&[("c1", "read", call)], "c1", "read");
    assert_eq!(
        read["locations"],
        json!([
            { "path": at("a.rs"), "line": 5 },
            { "path": at("b.rs"), "line": 5 },
            { "path": at("c.rs"), "line": 5 }
        ])
    );
    let only_paths = announced(&[("c1", "read", json!({ "paths": ["b.rs"] }))], "c1", "read");
    assert_eq!(only_paths["locations"], json!([{ "path": at("b.rs") }]));
}

/// A `read` from offset 0 starts at the top of the file, as the tool treats it, so its location
/// carries no line rather than line 0 (lines are 1-based on the wire).
///
/// Breaks if 0 is sent as a line, which Zed would read as before the first line.
#[test]
fn a_read_from_offset_zero_has_no_line() {
    let read = announced(&[("c1", "read", json!({ "path": "a.rs", "offset": 0 }))], "c1", "read");
    assert_eq!(read["locations"], json!([{ "path": at("a.rs") }]));
}

fn context(used: u32, window: u32) -> Event {
    Event::ContextUsage { used_tokens: used, context_window: window }
}

fn spend(cost_usd: f64, calls: u64) -> Event {
    use luxe_core::usage::{SessionUsage, UsageSource, UsageTotals};
    let totals = UsageTotals { calls, cost_usd, ..UsageTotals::default() };
    Event::SessionUsage(SessionUsage::single(UsageSource::default(), totals))
}

/// The window's fullness goes out as `usage_update` with `used` and `size`, the keys Zed reads for
/// its context meter.
///
/// Pinned to the v1 literal. Breaks if the keys are renamed, `used` and `size` swap, or an event
/// with no window (size 0) sends a meter that divides by zero.
#[test]
fn the_context_fill_is_a_usage_update() {
    let mut translator = Translator::new("/work/app".into());
    let updates = translator.translate(&context(53_000, 200_000));
    assert_eq!(
        wire(&updates[0]),
        json!({ "sessionUpdate": "usage_update", "used": 53000, "size": 200000 })
    );
    assert!(translator.translate(&context(10, 0)).is_empty(), "no window, no meter");
}

/// The session's spend rides on the update, in USD, once luxe has priced a call.
///
/// Breaks if the cost is sent before any call is priced (a false `$0` for an unpriced model),
/// isn't in the `cost: { amount, currency }` shape, or a spend report with no context figure yet
/// sends a meter with a made-up window.
#[test]
fn the_sessions_cost_rides_on_the_usage_update() {
    let mut translator = Translator::new("/work/app".into());
    assert!(translator.translate(&spend(0.5, 1)).is_empty(), "nothing to show against yet");
    let first = translator.translate(&context(100, 1000));
    assert_eq!(wire(&first[0])["cost"], json!({ "amount": 0.5, "currency": "USD" }));
    let later = translator.translate(&spend(0.75, 2));
    assert_eq!(
        wire(&later[0]),
        json!({ "sessionUpdate": "usage_update", "used": 100, "size": 1000,
                "cost": { "amount": 0.75, "currency": "USD" } })
    );
}

/// A session with nothing priced sends no cost at all.
///
/// Breaks if `cost_usd: 0` is taken for a price (a subscription or unpriced model would show $0).
#[test]
fn an_unpriced_session_sends_no_cost() {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&context(100, 1000));
    let updates = translator.translate(&spend(0.0, 3));
    assert!(wire(&updates[0]).get("cost").is_none(), "{}", wire(&updates[0]));
}

fn message_text(update: &SessionUpdate) -> String {
    let wire = wire(update);
    assert_eq!(wire["sessionUpdate"], "agent_message_chunk");
    wire["content"]["text"].as_str().expect("a text block").to_string()
}

/// An error reads as the TUI words it, `[error] <message>`, on a line of its own, not as bold
/// Markdown.
///
/// Breaks if the `**Error:**` wording comes back, the `[error]` prefix goes, or the text isn't set
/// apart by blank lines (it would run into the reply's last words).
#[test]
fn an_error_reads_as_the_tui_words_it() {
    let mut translator = Translator::new("/work/app".into());
    let updates = translator.translate(&Event::Error("the provider went away".into()));
    assert_eq!(message_text(&updates[0]), "\n\n[error] the provider went away\n\n");
}

/// A notice is its plain words, set apart, with no italic markers.
///
/// Breaks if the `_..._` wrapping returns (a notice with an underscore in a path would italicize
/// half of it).
#[test]
fn a_notice_reads_as_plain_words() {
    let mut translator = Translator::new("/work/app".into());
    let updates = translator.translate(&Event::Notice("context_window is 90% full".into()));
    assert_eq!(message_text(&updates[0]), "\n\ncontext_window is 90% full\n\n");
}

mod cards;
