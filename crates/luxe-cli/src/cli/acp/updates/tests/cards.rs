//! Cards — what a tool card shows: its title, its fenced output, a running command's live output
//! and a bash card's command block.

use super::*;

/// The text a finished `tool` card sends, after its call carried `arguments`, for `output`.
fn finished_text(tool: &str, arguments: Value, output: &str) -> String {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&committed(&[("c1", tool, arguments)]));
    let mut activity = ToolActivity::running("s1", "c1", tool, format!("{tool} label"), 0);
    activity.state = ToolActivityState::Succeeded;
    activity.output_preview = Some(output.into());
    let update = wire(&translator.translate(&Event::ToolActivityUpdated(Box::new(activity)))[0]);
    update["content"][0]["content"]["text"].as_str().expect("a text block").to_string()
}

/// A shell tool's output is fenced `sh`, the tag Zed highlights.
///
/// Pinned to the text block Zed renders as Markdown. Breaks if `bash` or `test` loses its tag or
/// a tool that isn't a shell gets one.
#[test]
fn shell_output_is_fenced_sh() {
    let bash = finished_text("bash", json!({ "command": "ls" }), "a.rs\n");
    assert_eq!(bash, "```sh\na.rs\n```");
    let test = finished_text("test", json!({}), "ok\n");
    assert_eq!(test, "```sh\nok\n```");
    let grep = finished_text("grep", json!({ "pattern": "x" }), "a.rs:1: x\n");
    assert_eq!(grep, "```\na.rs:1: x\n```");
}

/// A `read` is fenced in the file's language, the way the TUI picks its highlighter.
///
/// Breaks if the tag comes from the wrong path (a `paths` list, no path), a file with no extension
/// loses its name token, or a read with no file is given a tag.
#[test]
fn a_read_is_fenced_in_its_files_language() {
    let rust = finished_text("read", json!({ "path": "src/main.rs" }), "1: fn main() {}\n");
    assert_eq!(rust, "```rs\n1: fn main() {}\n```");
    let named = finished_text("read", json!({ "path": "Makefile" }), "1: all:\n");
    assert_eq!(named, "```makefile\n1: all:\n```");
    let none = finished_text("read", json!({}), "1: x\n");
    assert_eq!(none, "```\n1: x\n```");
}

/// Output that is a unified diff is fenced `diff`, whichever tool made it.
///
/// Breaks if a `git diff` stays plain or a shell command that merely prints a line starting with
/// `-` is taken for a diff.
#[test]
fn a_unified_diff_is_fenced_diff() {
    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b\n";
    let git = finished_text("git", json!({ "action": "diff" }), patch);
    assert_eq!(git, format!("```diff\n{}\n```", patch.trim_end()));
    let bash = finished_text("bash", json!({ "command": "git diff" }), patch);
    assert!(bash.starts_with("```diff\n"), "{bash}");
    let dashes = finished_text("bash", json!({ "command": "echo" }), "--- not a patch\n");
    assert!(dashes.starts_with("```sh\n"), "{dashes}");
}

fn titled(tool: &str, label: &str, body: Option<ToolCardBody>) -> String {
    let mut translator = Translator::new("/work/app".into());
    let mut activity = ToolActivity::running("s1", "c1", tool, label, 0);
    activity.card_body = body;
    let update = wire(&translator.translate(&Event::ToolActivityUpdated(Box::new(activity)))[0]);
    update["title"].as_str().expect("a title").to_string()
}

fn body(text: &str, collapsed_lines: Option<usize>) -> Option<ToolCardBody> {
    Some(ToolCardBody { text: text.into(), total_lines: 2, collapsed_lines })
}

/// A card's title leads with the tool's name, then its subject, as the TUI's header does
/// (`{tool}  {subject}`), so `src/main.rs` isn't left to say whether it was read or written.
///
/// Breaks if the tool name is dropped, the two-space gap changes, or a call with no label gets a
/// trailing gap.
#[test]
fn a_title_is_the_tool_then_what_it_was_about() {
    assert_eq!(titled("read", "src/main.rs", None), "read  src/main.rs");
    assert_eq!(titled("edit", "src/main.rs", None), "edit  src/main.rs");
    assert_eq!(titled("bash", "cargo test", None), "bash  cargo test");
    assert_eq!(titled("test", "", None), "test");
    assert_eq!(titled("test", "   ", None), "test");
}

/// A `bash` or `web_search` whose body already shows the whole payload gets no subject, since the
/// header would only repeat the first line of it; a described `bash` (folded body) keeps its
/// description, and a `write` keeps its path.
///
/// Breaks if the restated-subject rule is dropped, applied to every tool with a body, or applied
/// to a body that is folded.
#[test]
fn a_title_leaves_out_a_subject_its_body_restates() {
    assert_eq!(titled("bash", "make\\nmake test", body("make\nmake test", None)), "bash");
    assert_eq!(titled("web_search", "a, b", body("a\nb", None)), "web_search");
    assert_eq!(titled("bash", "build it", body("make\nmake test", Some(1))), "bash  build it");
    assert_eq!(titled("write", "a.rs", body("fn main() {}\n", None)), "write  a.rs");
}

/// Control characters never reach a title, as the TUI drops them from its header.
///
/// Breaks if an escape sequence in a command label is passed through to the editor.
#[test]
fn a_title_drops_control_characters() {
    assert_eq!(titled("bash", "echo \u{1b}[31mhi", None), "bash  echo [31mhi");
}

/// A running card of `tool` whose output so far is `preview`.
fn running_with(tool: &str, preview: &str) -> Event {
    let mut activity = ToolActivity::running("s1", "c1", tool, "label", 0);
    activity.output_preview = Some(preview.into());
    Event::ToolActivityUpdated(Box::new(activity))
}

/// A running `bash` or `test` card shows its output so far, fenced `sh`, as it arrives.
///
/// Pinned to the `tool_call_update` literal. Breaks if a running card stays blank, the live output
/// isn't fenced, or it is sent as an addition rather than a replacement (content in an update
/// replaces the card's, so each one is the whole tail, not a new line).
#[test]
fn a_running_shell_card_streams_its_output() {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&card("c1", "bash", ToolActivityState::Running));
    let update = wire(&translator.translate(&running_with("bash", "compiling a\n"))[0]);
    assert_eq!(update["sessionUpdate"], "tool_call_update");
    assert_eq!(update["status"], "in_progress");
    assert_eq!(update["content"][0]["content"]["text"], "```sh\ncompiling a\n```");
    let test = Translator::new("/work/app".into()).translate(&running_with("test", "ok\n"));
    assert_eq!(wire(&test[0])["content"][0]["content"]["text"], "```sh\nok\n```");
}

/// The same output twice sends nothing the second time, so a quiet command doesn't repeat itself.
///
/// Breaks if every card update re-sends the preview (an editor re-rendering a block per heartbeat).
#[test]
fn unchanged_output_is_not_sent_again() {
    let mut translator = Translator::new("/work/app".into());
    assert_eq!(translator.translate(&running_with("bash", "a\n")).len(), 1);
    let again = translator.translate(&running_with("bash", "a\n"));
    let content = again.first().map(|update| wire(update).get("content").cloned());
    assert!(content.is_none_or(|content| content.is_none()), "{again:?}");
    let changed = wire(&translator.translate(&running_with("bash", "a\nb\n"))[0]);
    assert_eq!(changed["content"][0]["content"]["text"], "```sh\na\nb\n```");
}

/// Only a shell's preview is live output; another tool's is a bounded echo of its result, which
/// the finished card shows in full.
///
/// Breaks if every running card with a preview streams it (a `grep`'s would flash then repeat).
#[test]
fn a_running_card_of_another_tool_shows_no_output() {
    let mut translator = Translator::new("/work/app".into());
    let update = wire(&translator.translate(&running_with("grep", "a.rs:1: x\n"))[0]);
    assert!(update.get("content").is_none_or(|content| content == &json!([])), "{update}");
}

/// The texts of a card update's content blocks, in order.
fn content_texts(update: &SessionUpdate) -> Vec<String> {
    wire(update)["content"]
        .as_array()
        .map(|blocks| {
            blocks.iter().filter_map(|b| b["content"]["text"].as_str().map(String::from)).collect()
        })
        .unwrap_or_default()
}

/// A `bash` card for a command written over two lines, in `state`, with `output` so far.
fn two_line_bash(state: ToolActivityState, output: Option<&str>) -> Event {
    let mut activity = ToolActivity::running("s1", "c1", "bash", "make", 0);
    activity.state = state;
    activity.card_body = body("make\nmake test", None);
    activity.output_preview = output.map(String::from);
    Event::ToolActivityUpdated(Box::new(activity))
}

/// A multi-line `bash` shows its command while it runs and keeps showing it, with the output after
/// it, when it ends. The command is never swapped for the output, nor the output for the command.
///
/// Pinned to the content blocks Zed renders. Breaks if a finished card shows the command in place
/// of what it printed (the card body is the command, not the result), the command is missing from
/// a running card, or the output isn't fenced `sh`.
#[test]
fn a_multi_line_bash_keeps_its_command_and_shows_its_output() {
    let mut translator = Translator::new("/work/app".into());
    let running = translator
        .translate(&two_line_bash(ToolActivityState::Running, Some("building\n")))
        .remove(0);
    assert_eq!(content_texts(&running), ["```sh\nmake\nmake test\n```", "```sh\nbuilding\n```"]);
    assert_eq!(wire(&running)["title"], "bash");

    let done = translator
        .translate(&two_line_bash(ToolActivityState::Succeeded, Some("building\nok\n")))
        .remove(0);
    assert_eq!(content_texts(&done), ["```sh\nmake\nmake test\n```", "```sh\nbuilding\nok\n```"]);
}

/// A multi-line `bash` that has printed nothing yet shows just its command.
///
/// Breaks if an empty output adds an empty block (Zed would draw an empty code fence).
#[test]
fn a_multi_line_bash_with_no_output_shows_only_its_command() {
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&two_line_bash(ToolActivityState::Running, None)).remove(0);
    assert_eq!(content_texts(&update), ["```sh\nmake\nmake test\n```"]);
}

/// A described `bash` keeps its description as the title and its command as a block, so the
/// reader sees both, and the output after.
///
/// Breaks if the description is dropped from the title (a folded body doesn't restate it) or the
/// command is left out of the card.
#[test]
fn a_described_bash_has_its_description_title_and_its_command_block() {
    let mut activity = ToolActivity::running("s1", "c1", "bash", "build it", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.card_body = body("make test", Some(1));
    activity.output_preview = Some("ok\n".into());
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert_eq!(wire(&update)["title"], "bash  build it");
    assert_eq!(content_texts(&update), ["```sh\nmake test\n```", "```sh\nok\n```"]);
}

/// A one-line `bash` has no body: its title is the command, and its content is just the output.
///
/// Breaks if the one-liner's command is added a second time as a block.
#[test]
fn a_one_line_bash_shows_its_command_in_the_title_and_only_its_output() {
    let mut activity = ToolActivity::running("s1", "c1", "bash", "ls", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.output_preview = Some("a.rs\n".into());
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert_eq!(wire(&update)["title"], "bash  ls");
    assert_eq!(content_texts(&update), ["```sh\na.rs\n```"]);
}

/// A multi-line `bash` sends its command once while quiet, then command and output as it prints,
/// and nothing between two identical readings.
///
/// Breaks if the command is re-sent on every quiet heartbeat, or is lost when output first arrives
/// (an update's content replaces the card's, so the second update must carry both).
#[test]
fn a_quiet_then_chatty_bash_sends_its_command_once_then_both() {
    let mut translator = Translator::new("/work/app".into());
    let sent = |translator: &mut Translator, output: Option<&str>| {
        let event = two_line_bash(ToolActivityState::Running, output);
        content_texts(&translator.translate(&event).remove(0))
    };
    assert_eq!(sent(&mut translator, None), ["```sh\nmake\nmake test\n```"]);
    assert!(sent(&mut translator, None).is_empty(), "a quiet heartbeat sends nothing new");
    assert_eq!(
        sent(&mut translator, Some("a\n")),
        ["```sh\nmake\nmake test\n```", "```sh\na\n```"]
    );
    assert!(sent(&mut translator, Some("a\n")).is_empty(), "an unchanged reading sends nothing");
}

/// A `write` card still shows what it wrote, not an empty output: its card body is its content.
///
/// Breaks if the `bash` split is applied to every tool with a body.
#[test]
fn a_write_still_shows_its_body_as_its_content() {
    let mut activity = ToolActivity::running("s1", "c1", "write", "a.rs", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.card_body = body("fn main() {}\n", None);
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert_eq!(content_texts(&update), ["```\nfn main() {}\n```"]);
}

/// A finished `write` with both a body and a result keeps showing only its body, as before; the
/// command-then-output split belongs to `bash`.
///
/// Breaks if the split is applied to every tool: the `write`'s outcome line would be added as a
/// second block under its file.
#[test]
fn a_tool_with_a_body_and_a_result_still_shows_only_the_body() {
    let mut activity = ToolActivity::running("s1", "c1", "write", "a.rs", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.card_body = body("fn main() {}\n", None);
    activity.output_preview = Some("wrote 13 bytes".into());
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert_eq!(content_texts(&update), ["```\nfn main() {}\n```"]);
}

/// A multi-line `bash` card as it grows while the model is still writing the call.
fn composing_bash(command_so_far: &str) -> Event {
    let mut activity = ToolActivity::composing("s1", "c1", "bash", "", 0);
    activity.card_body = body(command_so_far, None);
    Event::ToolActivityUpdated(Box::new(activity))
}

/// A command that is still being written shows what has been written so far, and keeps up as it
/// grows, rather than freezing at the first few lines.
///
/// The projector sends a new card each time the body grows. Breaks if the command is sent once and
/// later versions are ignored (the card would show half a command until output arrived, and for a
/// command with no output, until it ended), or an unchanged body is sent again.
#[test]
fn a_command_still_being_written_keeps_up_as_it_grows() {
    let mut translator = Translator::new("/work/app".into());
    let shown = |translator: &mut Translator, command: &str| {
        let updates = translator.translate(&composing_bash(command));
        updates.first().map(content_texts).unwrap_or_default()
    };
    assert_eq!(shown(&mut translator, "make"), ["```sh\nmake\n```"]);
    assert_eq!(shown(&mut translator, "make\nmake test"), ["```sh\nmake\nmake test\n```"]);
    assert!(shown(&mut translator, "make\nmake test").is_empty(), "unchanged, nothing new");
    assert_eq!(
        shown(&mut translator, "make\nmake test\nmake install"),
        ["```sh\nmake\nmake test\nmake install\n```"]
    );
}

/// The command written over a call's whole life ends as one card: the last body the card grew to,
/// then the output, then the finished card, each replacing the one before.
///
/// Breaks if the finished card shows a stale command, or the output arriving drops the command.
#[test]
fn a_grown_command_is_what_the_running_and_finished_cards_show() {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&composing_bash("make"));
    translator.translate(&composing_bash("make\nmake test"));
    let running = translator
        .translate(&two_line_bash(ToolActivityState::Running, Some("building\n")))
        .remove(0);
    assert_eq!(content_texts(&running), ["```sh\nmake\nmake test\n```", "```sh\nbuilding\n```"]);
    let done = translator
        .translate(&two_line_bash(ToolActivityState::Succeeded, Some("building\nok\n")))
        .remove(0);
    assert_eq!(content_texts(&done), ["```sh\nmake\nmake test\n```", "```sh\nbuilding\nok\n```"]);
}

/// A running shell call with nothing to show yet sends no content, not an empty list, and not
/// again on each heartbeat.
///
/// Breaks if a card with no command and no output is taken for a change from "never shown".
#[test]
fn a_quiet_shell_call_with_nothing_to_show_sends_no_content() {
    let mut translator = Translator::new("/work/app".into());
    for _ in 0..2 {
        let update =
            translator.translate(&card("c1", "test", ToolActivityState::Running)).remove(0);
        assert!(content_texts(&update).is_empty(), "{:?}", wire(&update));
    }
    assert_eq!(
        translator.shown.get("c1"),
        None,
        "nothing was remembered for a card with no content"
    );
}

/// What `cat README.md` or a `write` of a Markdown file would put in a card: text with fences of
/// its own.
const MARKDOWN: &str = "# Usage\n\n```sh\nluxe --acp\n```\n";

/// A fence is longer than any run of backticks in the text, so the text can't close it early.
///
/// Pinned to the literal Zed renders as Markdown. Breaks if the fence stays three backticks (the
/// README's own closing fence would end the card's block and the rest would render as prose), or
/// is longer than it needs to be.
#[test]
fn a_fence_is_longer_than_any_backtick_run_in_the_text() {
    let output = finished_text("bash", json!({ "command": "cat README.md" }), MARKDOWN);
    assert_eq!(output, format!("````sh\n{}\n````", MARKDOWN.trim_end()));
}

/// Each length of run in the text gets a fence one longer, and no more.
///
/// Breaks if the length is fixed at four (a run of four closes it), counts only runs at the start
/// of a line (a run mid-line is harmless to a CommonMark fence but not to every renderer), or
/// counts runs shorter than three (inline code is no reason to lengthen it).
#[test]
fn the_fence_is_one_longer_than_the_longest_run() {
    let tool = |text: &str| finished_text("bash", json!({ "command": "x" }), text);
    assert_eq!(tool("plain\n"), "```sh\nplain\n```");
    assert_eq!(tool("use `ls` or ``ls``\n"), "```sh\nuse `ls` or ``ls``\n```");
    assert_eq!(tool("a ``` b\n"), "````sh\na ``` b\n````");
    assert_eq!(tool("`````\n"), "``````sh\n`````\n``````");
}

/// A diff of a Markdown file is fenced `diff` with room for the fences inside it.
///
/// Breaks if the diff tag and the longer fence don't compose.
#[test]
fn a_diff_of_markdown_keeps_its_tag_and_gets_a_longer_fence() {
    let patch = "diff --git a/R.md b/R.md\n--- a/R.md\n+++ b/R.md\n@@ -1 +1 @@\n-```sh\n+```bash\n";
    let output = finished_text("git", json!({ "action": "diff" }), patch);
    assert_eq!(output, format!("````diff\n{}\n````", patch.trim_end()));
}

/// A `write` of a Markdown file shows the file whole, fences and all.
///
/// Breaks if the body's own fence ends the card's block.
#[test]
fn a_written_markdown_file_is_shown_whole() {
    let mut activity = ToolActivity::running("s1", "c1", "write", "R.md", 0);
    activity.state = ToolActivityState::Succeeded;
    activity.card_body = body(MARKDOWN, None);
    let mut translator = Translator::new("/work/app".into());
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert_eq!(content_texts(&update), [format!("````\n{}\n````", MARKDOWN.trim_end())]);
}

/// A file name that can't be a language token gives the block no tag, instead of corrupting it.
///
/// A backtick fence's info string can't hold a backtick, and a space or newline would split the
/// tag from the text. Breaks if the extension goes onto the opening line as it is.
#[test]
fn a_read_of_an_oddly_named_file_gets_no_tag() {
    let read = |path: &str| finished_text("read", json!({ "path": path }), "1: x\n");
    assert_eq!(read("notes.a`b"), "```\n1: x\n```");
    assert_eq!(read("notes.a b"), "```\n1: x\n```");
    assert_eq!(read("notes.a\nb"), "```\n1: x\n```");
    assert_eq!(read("src/main.rs"), "```rs\n1: x\n```");
    assert_eq!(read("c++.h"), "```h\n1: x\n```");
    assert_eq!(read("a.c++"), "```c++\n1: x\n```");
}

/// A shell call that ends badly still shows what it printed, and its status says it failed.
///
/// A failing `test` is the card that matters most. Breaks if only a succeeded call gets its output,
/// or the failed status is lost with the content.
#[test]
fn a_failed_or_cancelled_shell_call_shows_its_output_and_fails() {
    for state in [ToolActivityState::Failed, ToolActivityState::Cancelled] {
        let mut translator = Translator::new("/work/app".into());
        translator.translate(&running_with("test", "1 passed\n"));
        let mut activity = ToolActivity::running("s1", "c1", "test", "label", 0);
        activity.state = state;
        activity.output_preview = Some("1 passed\n1 failed\n".into());
        let update =
            translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
        assert_eq!(wire(&update)["status"], "failed", "{state:?}");
        assert_eq!(content_texts(&update), ["```sh\n1 passed\n1 failed\n```"], "{state:?}");
    }
}

/// A call that ends with no new output keeps the card's last output: the end sends no content.
///
/// An update without `content` leaves the card's as it was, so a cancel that has nothing more to
/// say must not blank it. Breaks if an empty end sends an empty block list.
#[test]
fn a_call_cancelled_with_nothing_new_leaves_its_output() {
    let mut translator = Translator::new("/work/app".into());
    translator.translate(&running_with("bash", "partial\n"));
    let mut activity = ToolActivity::running("s1", "c1", "bash", "label", 0);
    activity.state = ToolActivityState::Cancelled;
    let update = translator.translate(&Event::ToolActivityUpdated(Box::new(activity))).remove(0);
    assert!(wire(&update).get("content").is_none(), "{}", wire(&update));
}
