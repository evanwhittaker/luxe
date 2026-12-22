//! Zed tasks — the guide's `tasks.json` examples, and the `task::Spawn` bindings that run them.
//!
//! Read as Zed's own source reads them (`task/src/task_template.rs`, `zed_actions`): a template's
//! fields are fixed and unknown ones are refused, one with an empty label or command resolves to
//! nothing without a word, and `task::Spawn` is an untagged enum, so a misspelled key in its
//! argument falls through to opening the task picker instead of failing.

use serde_json::{Map, Value};

use super::jsonc;

/// Every field a template has, per Zed's schema, which refuses any other.
const FIELDS: &[&str] = &[
    "label",
    "command",
    "args",
    "env",
    "cwd",
    "use_new_terminal",
    "allow_concurrent_runs",
    "reveal",
    "reveal_target",
    "hide",
    "tags",
    "shell",
    "show_summary",
    "show_command",
    "save",
    "hooks",
];

/// The flags of a template, and what each takes.
const BOOLEANS: &[&str] =
    &["use_new_terminal", "allow_concurrent_runs", "show_summary", "show_command"];

/// The strategies a template names, as Zed spells them.
const CHOICES: &[(&str, &[&str])] = &[
    ("reveal", &["always", "no_focus", "never"]),
    ("reveal_target", &["dock", "center"]),
    ("hide", &["never", "always", "on_success"]),
    ("save", &["all", "current", "none"]),
];

fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(&jsonc::plain(text)?).map_err(|error| error.to_string())
}

fn templates(value: &Value) -> Result<&Vec<Value>, String> {
    value.as_array().ok_or_else(|| "tasks.json is a list of tasks".to_owned())
}

/// What is wrong with `text` as Zed's `tasks.json`, if anything.
pub(in crate::guide_check) fn check(text: &str) -> Result<(), String> {
    let value = parse(text)?;
    let mut seen = Vec::new();
    for (at, task) in templates(&value)?.iter().enumerate() {
        let fields = task.as_object().ok_or(format!("task {at} is an object"))?;
        template(at, fields)?;
        let label = fields["label"].as_str().unwrap_or_default().to_owned();
        if seen.contains(&label) {
            return Err(format!(
                "the label \"{label}\" is used twice, so one can't be run by name"
            ));
        }
        seen.push(label);
    }
    Ok(())
}

fn template(at: usize, fields: &Map<String, Value>) -> Result<(), String> {
    if let Some(unknown) = fields.keys().find(|key| !FIELDS.contains(&key.as_str())) {
        return Err(format!("task {at} has {unknown}, which Zed's schema doesn't allow"));
    }
    for required in ["label", "command"] {
        let present =
            fields.get(required).and_then(Value::as_str).is_some_and(|v| !v.trim().is_empty());
        if !present {
            return Err(format!("task {at} needs a {required}, or Zed never offers it"));
        }
    }
    strings(fields.get("args"), at, "args", false)?;
    strings(fields.get("env"), at, "env", true)?;
    booleans(fields, at)?;
    choices(fields, at)
}

fn strings(value: Option<&Value>, at: usize, key: &str, map: bool) -> Result<(), String> {
    let Some(value) = value else { return Ok(()) };
    let fine = match (map, value) {
        (true, Value::Object(entries)) => entries.values().all(Value::is_string),
        (false, Value::Array(items)) => items.iter().all(Value::is_string),
        _ => false,
    };
    let shape = if map { "a map of strings" } else { "a list of strings" };
    fine.then_some(()).ok_or_else(|| format!("task {at}: {key} is {shape}"))
}

fn booleans(fields: &Map<String, Value>, at: usize) -> Result<(), String> {
    for key in BOOLEANS {
        if fields.get(*key).is_some_and(|value| !value.is_boolean()) {
            return Err(format!("task {at}: {key} is true or false"));
        }
    }
    Ok(())
}

fn choices(fields: &Map<String, Value>, at: usize) -> Result<(), String> {
    for (key, allowed) in CHOICES {
        let Some(value) = fields.get(*key) else { continue };
        if !value.as_str().is_some_and(|text| allowed.contains(&text)) {
            return Err(format!("task {at}: {key} is one of {}", allowed.join(", ")));
        }
    }
    Ok(())
}

/// The labels of the tasks in `text`, in file order.
pub(in crate::guide_check) fn labels(text: &str) -> Result<Vec<String>, String> {
    let value = parse(text)?;
    let labels = templates(&value)?.iter().filter_map(|task| task.get("label")?.as_str());
    Ok(labels.map(str::to_owned).collect())
}

/// The arguments of each task whose command is luxe.
pub(in crate::guide_check) fn luxe_commands(text: &str) -> Result<Vec<Vec<String>>, String> {
    let value = parse(text)?;
    let luxe = templates(&value)?.iter().filter(|task| super::runs_luxe(task.get("command")));
    Ok(luxe.map(|task| super::strings_of(task.get("args"))).collect())
}

/// The keymap action that runs a task.
pub(super) const SPAWN: &str = "task::Spawn";

/// Whether the argument of `task::Spawn` runs a task, as Zed reads it.
///
/// Zed's `Spawn` is untagged and its picker form has only optional fields, so an argument with a
/// misspelled key is not an error there: it is the picker. Each key is checked so none slips by.
pub(super) fn spawn_argument(argument: &Value) -> Result<(), String> {
    let fields = argument.as_object().ok_or("task::Spawn takes an object")?;
    if let Some(unknown) = fields
        .keys()
        .find(|key| !["task_name", "task_tag", "reveal_target"].contains(&key.as_str()))
    {
        return Err(format!(
            "task::Spawn has {unknown}, which Zed reads as the picker, not a task"
        ));
    }
    let named = ["task_name", "task_tag"].map(|key| fields.get(key));
    match named {
        [Some(_), Some(_)] => Err("task::Spawn takes one of task_name or task_tag".to_owned()),
        [Some(name), None] | [None, Some(name)] if name.as_str().is_some_and(|n| !n.is_empty()) => {
            reveal_target(fields)
        }
        _ => Err("task::Spawn needs a task_name or task_tag that is a non-empty string".to_owned()),
    }
}

fn reveal_target(fields: &Map<String, Value>) -> Result<(), String> {
    match fields.get("reveal_target") {
        None => Ok(()),
        Some(value) if value.as_str().is_some_and(|v| ["dock", "center"].contains(&v)) => Ok(()),
        Some(_) => Err("task::Spawn's reveal_target is dock or center".to_owned()),
    }
}

/// The `task_name` of each `task::Spawn` binding in a keymap.
pub(in crate::guide_check) fn spawned_names(text: &str) -> Result<Vec<String>, String> {
    let value = parse(text)?;
    let blocks = value.as_array().ok_or("keymap.json is a list of binding blocks")?;
    let bindings = blocks.iter().filter_map(|block| block.get("bindings")?.as_object());
    let actions = bindings.flat_map(|bindings| bindings.values());
    Ok(actions.filter_map(spawn_name).map(str::to_owned).collect())
}

/// The task a `task::Spawn` action runs by name, when it is one.
fn spawn_name(action: &Value) -> Option<&str> {
    let [name, argument] = action.as_array()?.as_slice() else { return None };
    (name == SPAWN).then_some(())?;
    argument.get("task_name")?.as_str()
}

#[cfg(test)]
mod tests;
