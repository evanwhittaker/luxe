use super::review_opening;
use crate::main_loop::Opening;
use luxe_core::guided_review::ReviewTarget;

fn target(words: &[&str]) -> ReviewTarget {
    let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    match review_opening(&words).expect("valid words") {
        Opening::Review(target) => target,
        other => panic!("{words:?} opened on {other:?}"),
    }
}

fn refusal(words: &[&str]) -> String {
    let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    review_opening(&words).expect_err("refused").to_string()
}

/// The words after `luxe review` name the same sources `/diff` does. Breaks if a form is dropped
/// or its value is read into the wrong field.
#[test]
fn the_words_pick_the_review_source() {
    assert_eq!(target(&[]), ReviewTarget::WorkingTree);
    assert_eq!(
        target(&["base", "origin/main"]),
        ReviewTarget::Base { reference: "origin/main".into() }
    );
    assert_eq!(target(&["commit", "deadbeef"]), ReviewTarget::Commit { oid: "deadbeef".into() });
    assert_eq!(target(&["pr", "7"]), ReviewTarget::PullRequest { number: 7, repository: None });
    assert_eq!(
        target(&["pr", "https://github.com/a/b/pull/7"]),
        ReviewTarget::PullRequest { number: 7, repository: Some("a/b".into()) }
    );
}

/// A shell may deliver `base main` as one argument or two, and the words are one source either way.
#[test]
fn one_quoted_argument_reads_like_separate_words() {
    assert_eq!(target(&["base main"]), target(&["base", "main"]));
}

/// `turn` and `refresh` mean something inside a running session: the last turn, and the review
/// already open. A new process has neither, so they are refused with words that fit the command
/// line, not the slash command's usage line.
#[test]
fn words_that_need_a_running_session_are_refused() {
    for word in ["turn", "refresh"] {
        let why = refusal(&[word]);
        assert!(why.contains(word), "{why}");
        assert!(!why.contains("/diff"), "worded for the command line: {why}");
    }
}

/// A malformed source says what the command line takes.
#[test]
fn a_malformed_source_names_the_command_line_forms() {
    for words in [&["base"][..], &["patch", "@@"], &["base", "a", "b"], &["commit"]] {
        let why = refusal(words);
        assert!(why.contains("luxe review"), "{why}");
        assert!(why.contains("base <ref>") && why.contains("pr <number or URL>"), "{why}");
        assert!(!why.contains("/diff"), "{why}");
    }
}
