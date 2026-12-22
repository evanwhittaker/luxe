use super::{check, luxe_arguments};

/// The entry Zed's docs and the user's own settings use for a custom agent, written the way Zed
/// writes the file: comments and trailing commas included.
const GOOD_SETTINGS: &str = r#"{
  // luxe, as a custom agent
  "agent_servers": {
    "luxe": {
      "type": "custom",
      "command": "luxe",
      "args": ["--acp"],
      "env": { "LUXE_THEME": "luxe", },
    },
  },
}"#;

/// Zed reads each default as a value id or a boolean, so both are fine and nothing else is.
#[test]
fn default_config_options_take_strings_and_booleans() {
    let text = r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe",
        "default_config_options": { "mode": "plan", "thought_level": "high", "fast": true } } } }"#;
    check("settings.json", text).expect("string and boolean values");
}

#[test]
fn a_custom_agent_entry_passes() {
    check("settings.json", GOOD_SETTINGS).expect("the entry Zed documents");
}

/// Settings with no `agent_servers` at all pass: the page may show only fonts or a theme.
#[test]
fn settings_without_agent_servers_pass() {
    check("settings.json", r#"{ "agent_ui_font_family": "JetBrains Mono" }"#).expect("fonts only");
}

/// Each way an `agent_servers` entry goes wrong, which Zed then skips without a word. Every case
/// is its own, so one can't hide behind another.
#[test]
fn each_malformed_agent_entry_is_refused_on_its_own() {
    let cases = [
        (r#"{ "agent_servers": { "luxe": { "command": "luxe" } } }"#, "type"),
        (r#"{ "agent_servers": { "luxe": { "type": "registry", "command": "luxe" } } }"#, "type"),
        (r#"{ "agent_servers": { "luxe": { "type": "custom" } } }"#, "command"),
        (r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "" } } }"#, "command"),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "args": "--acp" } } }"#,
            "args",
        ),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "args": [1] } } }"#,
            "args",
        ),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "env": ["A=1"] } } }"#,
            "env",
        ),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "env": { "A": 1 } } } }"#,
            "env",
        ),
        (r#"{ "agent_servers": [ { "name": "luxe" } ] }"#, "agent_servers"),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "default_config_options": ["plan"] } } }"#,
            "default_config_options",
        ),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "default_config_options": { "mode": 3 } } } }"#,
            "default_config_options.mode",
        ),
        (
            r#"{ "agent_servers": { "luxe": { "type": "custom", "command": "luxe", "default_config_options": { "mode": ["plan"] } } } }"#,
            "default_config_options.mode",
        ),
    ];
    for (text, names) in cases {
        let problem = check("settings.json", text).expect_err(text);
        assert!(problem.contains(names), "{text}: {problem}");
    }
}

/// A settings file that isn't JSON with comments is refused with the parser's reason, so the page
/// can't ship an example that Zed would fail to read.
#[test]
fn text_that_is_not_jsonc_is_refused() {
    assert!(check("settings.json", "{ \"a\": }").is_err());
    assert!(check("settings.json", "{ a: 1 }").is_err());
    assert!(check("settings.json", "[1, 2]").is_err(), "settings are an object");
}

const GOOD_KEYMAP: &str = r#"[
  {
    "bindings": {
      // a thread with luxe
      "ctrl-alt-l": ["agent::NewExternalAgentThread", { "agent": "luxe" }],
    },
  },
]"#;

#[test]
fn the_keybinding_with_an_agent_id_passes() {
    check("keymap.json", GOOD_KEYMAP).expect("the current form");
}

/// Zed's own test accepts `{"agent":{"custom":…}}` as a legacy form and `{}` as an error. The page
/// teaches the current form only: a legacy one is refused so it isn't copied, and so is each way
/// the argument can be wrong. Breaks if the argument isn't looked at.
#[test]
fn the_keybinding_argument_must_be_an_agent_id() {
    let bad = [
        r#"["agent::NewExternalAgentThread", { "agent": { "custom": { "name": "luxe" } } }]"#,
        r#"["agent::NewExternalAgentThread", {}]"#,
        r#"["agent::NewExternalAgentThread"]"#,
        r#""agent::NewExternalAgentThread""#,
        r#"["agent::NewExternalAgentThread", { "agent": "" }]"#,
        r#"["agent::NewExternalAgentThread", { "agent": 3 }]"#,
        r#"["agent::NewExternalAgentThread", { "id": "luxe" }]"#,
    ];
    for action in bad {
        let text = format!(r#"[ {{ "bindings": {{ "ctrl-alt-l": {action} }} }} ]"#);
        let problem = check("keymap.json", &text).expect_err(&text);
        assert!(problem.contains("ctrl-alt-l"), "{problem}");
    }
}

/// Other actions are none of this check's business, with or without an argument, and a bare
/// string action (no argument) is a valid binding.
#[test]
fn other_actions_are_left_alone() {
    let text = r#"[ { "bindings": { "ctrl-n": "agent::NewThread",
        "ctrl-p": ["editor::MoveDown", { "x": 1 }] } } ]"#;
    check("keymap.json", text).expect("not ours to judge");
}

/// The shape of the keymap: a list of blocks, each with a `bindings` object.
#[test]
fn a_keymap_is_a_list_of_blocks_with_bindings() {
    assert!(check("keymap.json", r#"{ "bindings": {} }"#).is_err());
    assert!(check("keymap.json", r#"[ { "context": "Workspace" } ]"#).is_err());
    assert!(check("keymap.json", r#"[ { "bindings": [] } ]"#).is_err());
}

#[test]
fn an_unknown_file_is_refused() {
    assert!(check("tasks.json", "{}").unwrap_err().contains("tasks.json"));
}

/// Only entries that run luxe are held to luxe's flags: another agent's arguments are its own, and
/// `luxe.exe` and a full path both count as luxe. Breaks if the command isn't looked at.
#[test]
fn only_entries_that_run_luxe_give_their_arguments() {
    let text = r#"{ "agent_servers": {
        "a": { "type": "custom", "command": "/usr/bin/gemini", "args": ["--experimental-acp"] },
        "b": { "type": "custom", "command": "C:\\bin\\luxe.exe", "args": ["--acp"] },
        "c": { "type": "custom", "command": "luxe", "args": ["--acp", "-c", "x"] },
        "d": { "type": "custom", "command": "luxury", "args": ["--no"] } } }"#;
    let mut found = luxe_arguments(text).expect("parses");
    found.sort();
    assert_eq!(found, vec![vec!["--acp"], vec!["--acp", "-c", "x"]]);
}

/// `task::Spawn` runs a task by `task_name` or `task_tag`. Zed reads the argument as an untagged
/// enum whose third form takes no fields, so a misspelled key doesn't fail: it opens the task
/// picker instead. The page's bindings are held to the two keys that run something.
#[test]
fn a_spawn_binding_names_a_task_by_name_or_tag() {
    let ok = [
        r#"["task::Spawn", { "task_name": "luxe: review" }]"#,
        r#"["task::Spawn", { "task_tag": "views" }]"#,
        r#"["task::Spawn", { "task_name": "a", "reveal_target": "center" }]"#,
    ];
    for action in ok {
        let text = format!(r#"[ {{ "bindings": {{ "ctrl-alt-r": {action} }} }} ]"#);
        check("keymap.json", &text).unwrap_or_else(|problem| panic!("{action}: {problem}"));
    }
}

/// Each way the argument goes wrong is its own case. Breaks if the keys aren't looked at.
#[test]
fn each_malformed_spawn_binding_is_refused_on_its_own() {
    let bad = [
        (r#"["task::Spawn", { "task_nam": "a" }]"#, "task_nam"),
        (r#"["task::Spawn", { "name": "a" }]"#, "has name"),
        (r#"["task::Spawn", { "task_name": "" }]"#, "task_name"),
        (r#"["task::Spawn", { "task_name": 3 }]"#, "task_name"),
        (r#"["task::Spawn", { "task_name": "a", "task_tag": "b" }]"#, "one of"),
        (r#"["task::Spawn", { "task_name": "a", "reveal_targt": "dock" }]"#, "reveal_targt"),
        (r#"["task::Spawn", { "task_name": "a", "reveal_target": "left" }]"#, "reveal_target"),
        (r#"["task::Spawn", {}]"#, "task_name"),
    ];
    for (action, names) in bad {
        let text = format!(r#"[ {{ "bindings": {{ "ctrl-alt-r": {action} }} }} ]"#);
        let problem = check("keymap.json", &text).expect_err(action);
        assert!(problem.contains("ctrl-alt-r") && problem.contains(names), "{action}: {problem}");
    }
}

/// With no argument at all, `task::Spawn` is the task picker, which is a fine binding of its own.
#[test]
fn spawn_with_no_argument_opens_the_picker() {
    check("keymap.json", r#"[ { "bindings": { "ctrl-alt-r": "task::Spawn" } } ]"#).expect("picker");
}
