use super::{check, labels, luxe_commands, spawned_names};

/// A task the way Zed's docs write one, with the options this page uses.
const GOOD: &str = r#"[
  // luxe's review, in the terminal dock
  {
    "label": "luxe: review",
    "command": "luxe",
    "args": ["review"],
    "reveal": "always",
    "reveal_target": "dock",
    "use_new_terminal": true,
    "allow_concurrent_runs": false,
    "hide": "never",
    "env": { "A": "1" },
  },
]"#;

#[test]
fn a_task_as_zed_documents_it_passes() {
    check(GOOD).expect("the shape Zed's schema allows");
}

/// Each way a template goes wrong, one per case so none hides behind another. Zed's schema denies
/// unknown fields, and a template with an empty label or command resolves to nothing at all.
#[test]
fn each_malformed_task_is_refused_on_its_own() {
    let cases = [
        (r#"{ "label": "a", "command": "luxe" }"#, "a list"),
        (r#"[ { "command": "luxe" } ]"#, "label"),
        (r#"[ { "label": "", "command": "luxe" } ]"#, "label"),
        (r#"[ { "label": "a" } ]"#, "command"),
        (r#"[ { "label": "a", "command": " " } ]"#, "command"),
        (r#"[ { "label": "a", "command": "luxe", "arg": ["review"] } ]"#, "arg"),
        (r#"[ { "label": "a", "command": "luxe", "args": "review" } ]"#, "args"),
        (r#"[ { "label": "a", "command": "luxe", "args": [1] } ]"#, "args"),
        (r#"[ { "label": "a", "command": "luxe", "env": ["A=1"] } ]"#, "env"),
        (r#"[ { "label": "a", "command": "luxe", "reveal": "sometimes" } ]"#, "reveal"),
        (r#"[ { "label": "a", "command": "luxe", "reveal_target": "left" } ]"#, "reveal_target"),
        (r#"[ { "label": "a", "command": "luxe", "hide": "later" } ]"#, "hide"),
        (
            r#"[ { "label": "a", "command": "luxe", "use_new_terminal": "yes" } ]"#,
            "use_new_terminal",
        ),
        (
            r#"[ { "label": "a", "command": "luxe" }, { "label": "a", "command": "luxe" } ]"#,
            "twice",
        ),
    ];
    for (text, names) in cases {
        let problem = check(text).expect_err(text);
        assert!(problem.contains(names), "{text}: {problem}");
    }
}

/// Zed's reveal strategies include `no_focus` and `never`; a check that only knew `always` would
/// refuse a page that uses them.
#[test]
fn every_value_zed_allows_passes() {
    for (key, value) in [
        ("reveal", "no_focus"),
        ("reveal", "never"),
        ("reveal_target", "center"),
        ("hide", "always"),
        ("hide", "on_success"),
        ("save", "all"),
        ("save", "current"),
        ("save", "none"),
    ] {
        let text = format!(r#"[ {{ "label": "a", "command": "luxe", "{key}": "{value}" }} ]"#);
        check(&text).unwrap_or_else(|problem| panic!("{key}={value}: {problem}"));
    }
}

/// The labels are what a key binding names, so they come out in order, and only those of tasks
/// that can be reached.
#[test]
fn labels_come_out_in_file_order() {
    let text = r#"[ { "label": "b", "command": "x" }, { "label": "a", "command": "x" } ]"#;
    assert_eq!(labels(text).expect("parses"), vec!["b", "a"]);
}

/// Only the tasks that run luxe give their arguments, so another tool's are its own business, and
/// `luxe.exe` and a full path both count.
#[test]
fn only_tasks_that_run_luxe_give_their_arguments() {
    let text = r#"[
      { "label": "a", "command": "git", "args": ["review"] },
      { "label": "b", "command": "C:\\bin\\luxe.exe", "args": ["review", "base", "main"] },
      { "label": "c", "command": "luxe", "args": ["github"] },
      { "label": "d", "command": "luxury", "args": ["no"] } ]"#;
    let found = luxe_commands(text).expect("parses");
    assert_eq!(found, vec![vec!["review", "base", "main"], vec!["github"]]);
}

/// A key binding runs a task by the label it is given: `task_name` for a label and `task_tag` for a
/// tag. The names come out, so the page can hold each against a label it defines.
#[test]
fn spawn_bindings_give_the_task_names_they_run() {
    let text = r#"[ { "bindings": {
        "a": ["task::Spawn", { "task_name": "luxe: review" }],
        "b": ["task::Spawn", { "task_name": "luxe: github", "reveal_target": "center" }],
        "c": ["task::Spawn", { "task_tag": "views" }],
        "d": ["task::Spawn", {}],
        "e": "task::Spawn",
        "f": ["editor::MoveDown", { "task_name": "ignored" }] } } ]"#;
    let found = spawned_names(text).expect("parses");
    assert_eq!(found, vec!["luxe: review", "luxe: github"]);
}
