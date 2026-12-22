use super::*;
use crate::cli::acp::updates::Translator;
use luxe_core::context_report::{
    Calibration, ContextFinding, ContextPart, ContextSlice, FindingLevel,
};

fn report(slices: &[(ContextPart, u64)], findings: &[&str], window: u32) -> ContextComposition {
    ContextComposition {
        model: "sonnet".into(),
        context_window: window,
        used_tokens: slices.iter().map(|(_, tokens)| tokens).sum(),
        calibration: Calibration::Estimated,
        slices: slices
            .iter()
            .map(|(part, tokens)| ContextSlice { part: *part, tokens: *tokens, detail: Vec::new() })
            .collect(),
        findings: findings
            .iter()
            .map(|text| ContextFinding { level: FindingLevel::Note, text: (*text).into() })
            .collect(),
        cache_hit_pct: None,
        cache_write_pct: None,
        mcp: None,
    }
}

/// The wording is the terminal's (`compaction::started`, `done`, `stopped`), so a reader moving
/// between the two sees the same sentences.
#[test]
fn a_compaction_reads_as_the_terminal_says_it() {
    let started = Event::CompactionStarted { tokens_before: 13_672 };
    assert_eq!(
        text_of(&started).as_deref(),
        Some("Compacting the conversation — 13.7k of context…")
    );
    let done = Event::CompactionDone { tokens_before: 13_672, tokens_after: 900 };
    assert_eq!(
        text_of(&done).as_deref(),
        Some("Compacted the conversation — 13.7k → 900 of context.")
    );
    assert_eq!(text_of(&Event::CompactionStopped).as_deref(), Some("Compaction stopped."));
}

/// The text form `ConvoBlock::Context` copies (`context_report_to_plain_text`): the figures
/// without the column layout.
#[test]
fn a_context_report_reads_as_the_terminals_copyable_text() {
    let report = report(
        &[(ContextPart::Conversation, 4_006), (ContextPart::Harness, 1_355)],
        &["The conversation is 71% of what is in the window."],
        27_700,
    );
    assert_eq!(
        text_of(&Event::ContextComposition(Box::new(report))).as_deref(),
        Some(
            "[context] sonnet  5.4k of 27.7k (19%)\n  conversation   4.0k\n  harness        1.4k\n  - The conversation is 71% of what is in the window."
        )
    );
}

/// A model whose window the catalog doesn't publish has no percentage to show.
#[test]
fn a_context_report_without_a_window_has_no_fill() {
    let report = report(&[(ContextPart::Harness, 1_355)], &[], 0);
    assert_eq!(
        text_of(&Event::ContextComposition(Box::new(report))).as_deref(),
        Some("[context] sonnet  1.4k\n  harness        1.4k")
    );
}

#[test]
fn other_events_add_nothing() {
    assert_eq!(text_of(&Event::Notice("x".into())), None);
    assert_eq!(text_of(&Event::CommandFinished), None);
}

fn paragraph_text(text: &str) -> String {
    let update = serde_json::to_value(paragraph(text)).expect("serializes");
    update["content"]["text"].as_str().expect("a text block").to_string()
}

/// One line is a paragraph as it is.
#[test]
fn a_single_line_is_a_plain_paragraph() {
    assert_eq!(paragraph_text("Compaction stopped."), "\n\nCompaction stopped.\n\n");
}

/// Zed renders the text as Markdown, which runs a table's lines together into one paragraph, so
/// a report of several lines goes in a `text` block, which keeps its columns and breaks.
#[test]
fn several_lines_are_fenced_so_their_breaks_and_columns_stay() {
    assert_eq!(
        paragraph_text("Session cost\n  total        $0.50"),
        "\n\n```text\nSession cost\n  total        $0.50\n```\n\n"
    );
}

/// A report that holds a fence of its own can't end ours early.
#[test]
fn a_fence_inside_the_text_does_not_close_the_block() {
    assert_eq!(paragraph_text("a\n```\nb"), "\n\n````text\na\n```\nb\n````\n\n");
}

/// What reaches the editor for `/context`: the whole report in one `text` block, so its rows stay
/// rows. Breaks if the translator stops framing a command's result through `paragraph`.
#[test]
fn a_context_report_reaches_the_editor_fenced() {
    let report = report(&[(ContextPart::Harness, 1_355)], &[], 0);
    let mut translator = Translator::new("/work/app".into());
    let updates = translator.translate(&Event::ContextComposition(Box::new(report)));
    let sent = serde_json::to_value(&updates[0]).expect("serializes");
    assert_eq!(
        sent["content"]["text"],
        "\n\n```text\n[context] sonnet  1.4k\n  harness        1.4k\n```\n\n"
    );
}
