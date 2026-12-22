//! Zed files — the guide's `settings.json` and `keymap.json` examples, read as Zed reads them.
//!
//! luxe doesn't own these files, so their keys can't be held to luxe's types. What the guide can
//! get wrong, and Zed then skips without a word, is the shape of the entries luxe's page tells
//! people to add: an `agent_servers` entry, and the keybinding that opens a thread with it. Both
//! are checked against how Zed's own source reads them (`settings_content/src/agent.rs` and
//! `agent_ui/src/agent_ui.rs`, whose tests pin the keybinding's argument).

use serde_json::Value;

use super::jsonc;

pub(in crate::guide_check) mod tasks;

/// What is wrong with `text` as Zed's `settings.json` or `keymap.json` (by `file`), if anything.
pub(super) fn check(file: &str, text: &str) -> Result<(), String> {
    let plain = jsonc::plain(text)?;
    let value: Value = serde_json::from_str(&plain).map_err(|error| error.to_string())?;
    match file {
        "settings.json" => settings(&value),
        "keymap.json" => keymap(&value),
        other => Err(format!("{other} is not a Zed file this check knows")),
    }
}

/// The arguments of each `agent_servers` entry whose command is luxe, for the caller to hold
/// against luxe's own flags.
pub(super) fn luxe_arguments(text: &str) -> Result<Vec<Vec<String>>, String> {
    let value: Value = serde_json::from_str(&jsonc::plain(text)?).map_err(|e| e.to_string())?;
    let servers = value.get("agent_servers").and_then(Value::as_object);
    let entries = servers.into_iter().flatten().map(|(_, entry)| entry);
    let is_luxe = |entry: &&Value| runs_luxe(entry.get("command"));
    Ok(entries.filter(is_luxe).map(|entry| strings_of(entry.get("args"))).collect())
}

/// Whether a `command` is luxe: the bare name, a full path to it, or its Windows `.exe`.
fn runs_luxe(command: Option<&Value>) -> bool {
    let command = command.and_then(Value::as_str).unwrap_or_default();
    let name = command.rsplit(['/', '\\']).next().unwrap_or_default();
    name.trim_end_matches(".exe") == "luxe"
}

fn strings_of(value: Option<&Value>) -> Vec<String> {
    let items = value.and_then(Value::as_array).into_iter().flatten();
    items.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// `agent_servers`, if the settings have it: each entry a `custom` agent with a command.
fn settings(value: &Value) -> Result<(), String> {
    let object = value.as_object().ok_or("settings.json is an object")?;
    let Some(servers) = object.get("agent_servers") else { return Ok(()) };
    let servers = servers.as_object().ok_or("agent_servers is an object keyed by agent id")?;
    servers.iter().try_for_each(|(id, entry)| agent_server(id, entry))
}

fn agent_server(id: &str, entry: &Value) -> Result<(), String> {
    let kind = entry.get("type").and_then(Value::as_str);
    if kind != Some("custom") {
        return Err(format!("agent_servers.{id}.type is \"custom\", not {kind:?}"));
    }
    if entry.get("command").and_then(Value::as_str).is_none_or(str::is_empty) {
        return Err(format!("agent_servers.{id} needs a \"command\" that is a path"));
    }
    strings(entry.get("args"), &format!("agent_servers.{id}.args"), false)?;
    strings(entry.get("env"), &format!("agent_servers.{id}.env"), true)?;
    option_defaults(entry.get("default_config_options"), id)
}

/// `default_config_options` maps an option id to a value id or a boolean, as Zed reads it.
fn option_defaults(value: Option<&Value>, id: &str) -> Result<(), String> {
    let Some(value) = value else { return Ok(()) };
    let at = format!("agent_servers.{id}.default_config_options");
    let options = value.as_object().ok_or(format!("{at} is a map of option ids to values"))?;
    for (option, default) in options {
        if !default.is_string() && !default.is_boolean() {
            return Err(format!("{at}.{option} is a value id or a boolean"));
        }
    }
    Ok(())
}

/// `value`, if present, is a list of strings, or with `map` a map to strings.
fn strings(value: Option<&Value>, at: &str, map: bool) -> Result<(), String> {
    let Some(value) = value else { return Ok(()) };
    let all_strings = match (map, value) {
        (true, Value::Object(entries)) => entries.values().all(Value::is_string),
        (false, Value::Array(items)) => items.iter().all(Value::is_string),
        _ => false,
    };
    let shape = if map { "a map of strings" } else { "a list of strings" };
    all_strings.then_some(()).ok_or_else(|| format!("{at} is {shape}"))
}

/// Each context block's bindings, with the arguments of `agent::NewExternalAgentThread` checked.
fn keymap(value: &Value) -> Result<(), String> {
    let blocks = value.as_array().ok_or("keymap.json is a list of binding blocks")?;
    for block in blocks {
        let bindings = block.get("bindings").and_then(Value::as_object);
        let bindings = bindings.ok_or("each keymap block has a \"bindings\" object")?;
        bindings.iter().try_for_each(|(keys, action)| binding(keys, action))?;
    }
    Ok(())
}

const NEW_THREAD: &str = "agent::NewExternalAgentThread";

fn binding(keys: &str, action: &Value) -> Result<(), String> {
    let (name, argument) = match action {
        Value::String(name) => (Some(name.as_str()), None),
        Value::Array(parts) => (parts.first().and_then(Value::as_str), parts.get(1)),
        _ => return Ok(()),
    };
    match (name, argument) {
        (Some(NEW_THREAD), argument) => new_thread(keys, argument),
        (Some(tasks::SPAWN), Some(argument)) => {
            tasks::spawn_argument(argument).map_err(|why| format!("{keys}: {why}"))
        }
        _ => Ok(()),
    }
}

fn new_thread(keys: &str, argument: Option<&Value>) -> Result<(), String> {
    match argument.and_then(|argument| argument.get("agent")) {
        Some(Value::String(id)) if !id.is_empty() => Ok(()),
        _ => Err(format!("{keys}: {NEW_THREAD} takes {{ \"agent\": \"<id>\" }}")),
    }
}

#[cfg(test)]
mod tests;
