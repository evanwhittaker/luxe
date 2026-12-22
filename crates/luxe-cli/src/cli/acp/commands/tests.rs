use super::*;
use serde_json::json;

/// Pinned to the update Zed reads (`AvailableCommandsUpdate`): names without the slash, which Zed
/// adds when it draws them and sends back, a description, and an `input` hint only where the
/// command takes text. A slash in the name would be drawn as `//compact`.
#[test]
fn the_commands_are_listed_the_way_zed_reads_them() {
    assert_eq!(
        serde_json::to_value(available()).expect("serializes"),
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [
            { "name": "compact",
              "description": "Summarizes the conversation now, whatever the occupancy.",
              "input": { "hint": "what the summary should keep" } },
            { "name": "context",
              "description": "What is occupying the context window, ranked, with what to do about each." },
            { "name": "cost",
              "description": "What this session has cost, by model and by kind of token." },
            { "name": "new",
              "description": "Starts a fresh session; the one you leave is kept, and can be resumed." },
        ] })
    );
}

#[test]
fn each_listed_command_is_read_back_from_its_prompt() {
    for command in Command::ALL {
        let prompt = format!("/{}", command.name());
        assert_eq!(parse(&prompt), Some((command, "")), "{prompt}");
    }
}

/// What follows the name is the command's argument, as Zed sends it (`/compact the API decisions`).
#[test]
fn a_command_carries_what_follows_its_name() {
    assert_eq!(parse("/compact the API decisions"), Some((Command::Compact, "the API decisions")));
    assert_eq!(
        parse("  /compact   keep the schema  \n"),
        Some((Command::Compact, "keep the schema"))
    );
    assert_eq!(
        parse("/compact\nline one\nline two"),
        Some((Command::Compact, "line one\nline two"))
    );
}

/// Anything else starting with `/` is the model's: a command luxe has but an editor doesn't list,
/// a skill, a path, a typo.
#[test]
fn a_slash_that_is_not_a_listed_command_is_not_one() {
    for text in
        ["/review", "/model plan", "/etc/hosts", "/", "/ compact", "/compactnow", "/Compact"]
    {
        assert_eq!(parse(text), None, "{text}");
    }
}

/// A command has to be the whole prompt's start; text before it makes a sentence.
#[test]
fn a_command_inside_text_is_not_one() {
    for text in ["please /compact", "run /new", "", "   ", "compact"] {
        assert_eq!(parse(text), None, "{text:?}");
    }
}
