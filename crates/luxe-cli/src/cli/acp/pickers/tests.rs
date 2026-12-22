use super::*;
use luxe_core::event::ModelRef;
use serde_json::json;

fn choice(provider: &str, model: &str, name: &str, levels: &[ThinkingLevel]) -> ModelChoice {
    ModelChoice {
        provider: provider.into(),
        model: model.into(),
        name: name.into(),
        thinking_levels: levels.to_vec(),
    }
}

pub(super) fn picks() -> Picks {
    let state = EngineState {
        model: ModelRef::new("anthropic", "sonnet"),
        mode: "build".into(),
        thinking: ThinkingLevel::Low,
        ..EngineState::default()
    };
    Picks {
        modes: vec!["build".into(), "plan".into()],
        models: vec![
            choice(
                "anthropic",
                "sonnet",
                "Sonnet",
                &[ThinkingLevel::Off, ThinkingLevel::Low, ThinkingLevel::High],
            ),
            choice("openai", "mini", "Mini", &[ThinkingLevel::Off]),
        ],
        state,
        chosen: Default::default(),
    }
}

fn resolve(provider: &str, id: &str) -> luxe_core::ModelInfo {
    let mut info = luxe_core::ModelInfo::default();
    info.r#ref = luxe_core::provider::ModelRef::new(provider, id);
    info
}

fn set(picks: &Picks, id: &str, value: Value) -> Result<Action, RpcError> {
    let value: SessionConfigOptionValue = serde_json::from_value(value).expect("a value");
    set_option(picks, id, &value, &resolve)
}

fn message(error: &RpcError) -> String {
    error.data.as_ref().and_then(Value::as_str).expect("a message").to_string()
}

/// Pinned to the `modes` Zed reads in a `session/new` response. A rename of `currentModeId` or
/// `availableModes` leaves the mode picker empty.
#[test]
fn the_session_modes_are_build_and_plan() {
    let modes = serde_json::to_value(picks().mode_state()).expect("serializes");
    assert_eq!(
        modes,
        json!({ "currentModeId": "build", "availableModes": [
            { "id": "build", "name": "build" }, { "id": "plan", "name": "plan" } ] })
    );
}

/// Pinned to the options Zed draws in its toolbar: it picks them by `category`, so a missing or
/// misspelled category leaves the picker in the overflow menu, and a thinking list that isn't the
/// model's would offer a level it ignores.
#[test]
fn the_options_are_mode_model_and_the_levels_the_model_honors() {
    let options = serde_json::to_value(picks().options()).expect("serializes");
    assert_eq!(
        options,
        json!([
            { "id": "mode", "name": "Mode", "category": "mode", "type": "select",
              "currentValue": "build",
              "options": [{ "value": "build", "name": "build" },
                          { "value": "plan", "name": "plan" }] },
            { "id": "model", "name": "Model", "category": "model", "type": "select",
              "currentValue": "anthropic/sonnet",
              "options": [{ "value": "anthropic/sonnet", "name": "Sonnet" },
                          { "value": "openai/mini", "name": "Mini" }] },
            { "id": "thought_level", "name": "Thinking", "category": "thought_level",
              "type": "select", "currentValue": "low",
              "options": [{ "value": "off", "name": "off" }, { "value": "low", "name": "low" },
                          { "value": "high", "name": "high" }] }
        ])
    );
}

/// A model picked outside the catalog (a local server) must still be the option's value.
#[test]
fn a_model_outside_the_catalog_is_still_listed_as_current() {
    let mut picks = picks();
    picks.state.model = ModelRef::new("local", "llama").with_display(Some("Llama".into()));
    let options = serde_json::to_value(picks.options()).expect("serializes");
    assert_eq!(options[1]["currentValue"], "local/llama");
    assert_eq!(options[1]["options"][0], json!({ "value": "local/llama", "name": "Llama" }));
    // Nothing is known of its levels but `off` and the one in force
    let levels = json!([{ "value": "off", "name": "off" }, { "value": "low", "name": "low" }]);
    assert_eq!(options[2]["options"], levels);
}

#[test]
fn set_mode_sends_the_mode() {
    assert!(matches!(set_mode(&picks(), "plan"), Ok(Action::SetMode(name)) if name == "plan"));
}

/// A mode luxe doesn't have is refused with the ones it does, so the editor can say so.
#[test]
fn an_unknown_mode_is_refused_naming_the_modes() {
    let error = set_mode(&picks(), "yolo").expect_err("refused");
    assert_eq!(i32::from(error.code), -32602);
    assert_eq!(message(&error), "no mode `yolo`; available: build, plan");
}

#[test]
fn the_mode_option_sets_the_mode_like_set_mode() {
    let action = set(&picks(), "mode", json!({ "value": "plan" })).expect("accepted");
    assert!(matches!(action, Action::SetMode(name) if name == "plan"));
}

#[test]
fn the_model_option_switches_to_the_resolved_model() {
    let action = set(&picks(), "model", json!({ "value": "openai/mini" })).expect("accepted");
    let Action::SetModel(info) = action else { panic!("a model switch") };
    assert_eq!((info.r#ref.provider.as_str(), info.r#ref.id.as_str()), ("openai", "mini"));
}

#[test]
fn an_unknown_model_is_refused_naming_the_models() {
    let error = set(&picks(), "model", json!({ "value": "openai/gpt-0" })).expect_err("refused");
    assert_eq!(
        message(&error),
        "no model `openai/gpt-0`; available: anthropic/sonnet, openai/mini"
    );
}

#[test]
fn the_thinking_option_sets_the_level() {
    let action = set(&picks(), "thought_level", json!({ "value": "high" })).expect("accepted");
    assert!(matches!(action, Action::SetThinkingLevel(ThinkingLevel::High)));
}

/// `ultra` is a luxe level but not one this model honors, so the editor is told what is.
#[test]
fn a_level_the_model_does_not_honor_is_refused_naming_the_levels() {
    let error = set(&picks(), "thought_level", json!({ "value": "ultra" })).expect_err("refused");
    assert_eq!(message(&error), "no thinking level `ultra`; available: off, low, high");
}

#[test]
fn an_unknown_option_is_refused_naming_the_options() {
    let error = set(&picks(), "speed", json!({ "value": "fast" })).expect_err("refused");
    assert_eq!(message(&error), "no option `speed`; available: mode, model, thought_level");
}

/// A switch value for a select option is a malformed request, not a missing value.
#[test]
fn a_switch_for_a_select_option_is_refused() {
    let error = set(&picks(), "mode", json!({ "type": "boolean", "value": true })).expect_err("no");
    assert!(message(&error).contains("`mode` option takes one of its listed values"));
}

/// Changed from luxe's side (plan mode finishing, `luxe join`): the mode update is the protocol's
/// own, and the options follow so the toolbar agrees.
#[test]
fn a_mode_change_sends_the_current_mode_and_the_options() {
    let before = picks();
    let mut state = before.state.clone();
    state.mode = "plan".into();
    let updates = changes(&before, &before.with_state(&state));
    let sent = serde_json::to_value(&updates).expect("serializes");
    assert_eq!(sent[0], json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" }));
    assert_eq!(sent[1]["sessionUpdate"], "config_option_update");
    assert_eq!(sent[1]["configOptions"][0]["currentValue"], "plan");
    assert_eq!(updates.len(), 2);
}

/// A model change carries the new model's levels, which differ from the last one's.
#[test]
fn a_model_change_sends_the_new_models_levels() {
    let before = picks();
    let mut state = before.state.clone();
    state.model = ModelRef::new("openai", "mini");
    state.thinking = ThinkingLevel::Off;
    let updates = changes(&before, &before.with_state(&state));
    let sent = serde_json::to_value(&updates).expect("serializes");
    assert_eq!(updates.len(), 1, "no mode update when the mode held");
    assert_eq!(sent[0]["sessionUpdate"], "config_option_update");
    assert_eq!(sent[0]["configOptions"][1]["currentValue"], "openai/mini");
    assert_eq!(sent[0]["configOptions"][2]["options"], json!([{ "value": "off", "name": "off" }]));
}

/// A state report that changes nothing the pickers show sends nothing: the engine reports state on
/// every turn and cancel.
#[test]
fn a_report_that_changes_nothing_sends_nothing() {
    let before = picks();
    let mut state = before.state.clone();
    state.status = "running".into();
    state.streaming = true;
    assert!(changes(&before, &before.with_state(&state)).is_empty());
}

/// The picks as they read once a choice is made, before the engine reports it.
#[test]
fn a_choice_shows_in_the_picks_it_leaves() {
    let picks = picks();
    let mode = picks.after(&Action::SetMode("plan".into()));
    assert_eq!(mode.state.mode, "plan");
    let level = picks.after(&Action::SetThinkingLevel(ThinkingLevel::High));
    assert_eq!(level.state.thinking, ThinkingLevel::High);
    let model = picks.after(&Action::SetModel(resolve("openai", "mini")));
    assert_eq!(
        (model.state.model.provider.as_str(), model.state.model.model.as_str()),
        ("openai", "mini")
    );
    // A model that honors fewer levels clamps the level, as the engine will
    assert_eq!(model.state.thinking, ThinkingLevel::Off);
    assert_eq!(model.state.model.display(), "Mini");
}

/// A mode the engine reports that the list lacks (a mode a config adds later) must still be the
/// value the option and the mode state hold, or the editor has nothing to show as current.
#[test]
fn a_mode_outside_the_list_is_still_listed_as_current() {
    let mut picks = picks();
    picks.state.mode = "review".into();
    let options = serde_json::to_value(picks.options()).expect("serializes");
    assert_eq!(options[0]["currentValue"], "review");
    assert_eq!(options[0]["options"][0], json!({ "value": "review", "name": "review" }));
    let modes = serde_json::to_value(picks.mode_state()).expect("serializes");
    assert_eq!(modes["currentModeId"], "review");
    assert_eq!(modes["availableModes"][0]["id"], "review");
}

/// With no model chosen the id is empty; the picker must still have a name to draw.
#[test]
fn no_model_chosen_still_has_a_name() {
    let mut picks = picks();
    picks.state.model = ModelRef::new("loopback", "");
    let options = serde_json::to_value(picks.options()).expect("serializes");
    assert_eq!(options[1]["options"][0]["name"], "no model chosen");
}

/// A reasoning model that honors only `high` and above: `off`, `minimal`, `low` and `medium` are
/// switched off in its map, as a catalog entry does with a `null`.
fn high_only(provider: &str, id: &str, default: Option<ThinkingLevel>) -> luxe_core::ModelInfo {
    let mut info = resolve(provider, id);
    info.reasoning = true;
    info.default_thinking = default;
    for level in ["off", "minimal", "low", "medium"] {
        info.thinking_level_map.insert(level.into(), None);
    }
    // `xhigh` is opt-in: a model honors it only when its map says so
    info.thinking_level_map.insert("xhigh".into(), Some("xhigh".into()));
    info
}

fn picks_with_high_only_model() -> Picks {
    let mut picks = picks();
    let levels = [ThinkingLevel::High, ThinkingLevel::XHigh];
    picks.models.push(choice("lab", "deep", "Deep", &levels));
    picks
}

/// The engine clamps a level the new model lacks upward first (`effective_thinking_level`), so
/// `low` on a model that starts at `high` is `high`, not the `off` a downward clamp would give.
/// Showing `off` would put the picker on a level the engine isn't running.
#[test]
fn a_switch_to_a_model_that_offers_only_higher_levels_clamps_up() {
    let after =
        picks_with_high_only_model().after(&Action::SetModel(high_only("lab", "deep", None)));
    assert_eq!(after.state.thinking, ThinkingLevel::High);
}

/// A model's configured starting level applies on a switch (`apply_thinking_for_model`), where
/// carrying the old level across would mislead.
#[test]
fn a_switch_applies_the_models_own_starting_level() {
    let after = picks_with_high_only_model().after(&Action::SetModel(high_only(
        "lab",
        "deep",
        Some(ThinkingLevel::XHigh),
    )));
    assert_eq!(after.state.thinking, ThinkingLevel::XHigh);
}

/// A level picked for a model earlier in the session wins when the session comes back to it,
/// over its starting level and over the level carried from the model left.
#[test]
fn a_switch_back_restores_the_level_chosen_for_that_model() {
    let deep = || high_only("lab", "deep", Some(ThinkingLevel::High));
    let picks = picks_with_high_only_model().after(&Action::SetModel(deep()));
    let picks = picks.after(&Action::SetThinkingLevel(ThinkingLevel::XHigh));
    let picks = picks.after(&Action::SetModel(resolve("anthropic", "sonnet")));
    let picks = picks.after(&Action::SetModel(deep()));
    assert_eq!(picks.state.thinking, ThinkingLevel::XHigh);
}
