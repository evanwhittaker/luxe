//! The pickers over the wire: what `session/new` offers, as Zed reads it.

use super::*;

/// Pinned to the `session/new` answer Zed reads (`config_state` in `agent_servers::acp`): the
/// session id, the modes, and the options it draws in its toolbar. Dropping `configOptions` would
/// leave the model and thinking pickers out; dropping `modes` would leave other clients without a
/// mode picker.
#[tokio::test]
async fn session_new_offers_modes_and_options() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": ROOT, "mcpServers": [] } }))
        .await;
    let result = editor.next().await["result"].clone();
    assert_eq!(result["sessionId"], "s1");
    assert_eq!(result["modes"]["currentModeId"], "build");
    assert_eq!(result["modes"]["availableModes"][1], json!({ "id": "plan", "name": "plan" }));
    let ids: Vec<_> = result["configOptions"]
        .as_array()
        .expect("options")
        .iter()
        .map(|option| (option["id"].as_str().expect("id"), option["category"].as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("mode", Some("mode")),
            ("model", Some("model")),
            ("thought_level", Some("thought_level"))
        ]
    );
    assert_eq!(result["configOptions"][1]["currentValue"], "anthropic/sonnet");
}

fn set_mode(id: u64, mode: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/set_mode",
        "params": { "sessionId": "s1", "modeId": mode } })
}

fn set_option(id: u64, option: &str, value: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/set_config_option",
        "params": { "sessionId": "s1", "configId": option, "value": value } })
}

/// Pinned to the request Zed sends from its mode picker. A wrong field name would answer
/// invalid params, and the picker would do nothing.
#[tokio::test]
async fn set_mode_sends_the_mode_to_the_engine() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_mode(2, "plan")).await;
    assert!(matches!(editor.action().await, Action::SetMode(mode) if mode == "plan"));
    assert_eq!(editor.next().await, json!({ "jsonrpc": "2.0", "id": 2, "result": {} }));
}

/// A mode luxe doesn't have changes nothing, and the answer says which there are.
#[tokio::test]
async fn set_mode_refuses_an_unknown_mode_naming_the_modes() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_mode(2, "yolo")).await;
    let refused = editor.next().await;
    assert_eq!(refused["error"]["code"], -32602);
    assert_eq!(refused["error"]["data"], "no mode `yolo`; available: build, plan");
    assert!(editor.actions.try_recv().is_err(), "nothing reached the engine");
}

/// Each option reaches the engine as the action luxe's own pickers send.
#[tokio::test]
async fn set_config_option_sends_the_mode_model_and_thinking_choices() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "mode", "plan")).await;
    assert!(matches!(editor.action().await, Action::SetMode(mode) if mode == "plan"));
    editor.send(set_option(3, "thought_level", "high")).await;
    assert!(matches!(
        editor.action().await,
        Action::SetThinkingLevel(luxe_core::provider::ThinkingLevel::High)
    ));
    editor.send(set_option(4, "model", "openai/mini")).await;
    let Action::SetModel(info) = editor.action().await else { panic!("a model switch") };
    assert_eq!(info.r#ref.id, "mini");
    // The answers carry the options, which is how Zed redraws
    for id in [2, 3, 4] {
        let answer = editor.next().await;
        assert_eq!(answer["id"], id);
        assert_eq!(answer["result"]["configOptions"][0]["id"], "mode");
    }
}

#[tokio::test]
async fn set_config_option_refuses_an_unknown_option_and_value() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "speed", "fast")).await;
    assert_eq!(
        editor.next().await["error"]["data"],
        "no option `speed`; available: mode, model, thought_level"
    );
    editor.send(set_option(3, "model", "x/y")).await;
    assert_eq!(
        editor.next().await["error"]["data"],
        "no model `x/y`; available: anthropic/sonnet, openai/mini"
    );
    assert!(editor.actions.try_recv().is_err(), "nothing reached the engine");
}

/// A request for a session that isn't open is refused like a prompt for one.
#[tokio::test]
async fn a_picker_request_for_an_unknown_session_is_refused() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 2, "method": "session/set_mode",
            "params": { "sessionId": "nope", "modeId": "plan" } }))
        .await;
    assert_eq!(editor.next().await["error"]["code"], -32002);
}

/// Zed replaces its options with the answer, so the answer shows the choice just made. Stale ones
/// would snap the picker back until the engine's own report arrived.
#[tokio::test]
async fn the_answer_to_a_choice_already_shows_it() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "mode", "plan")).await;
    editor.action().await;
    assert_eq!(editor.next().await["result"]["configOptions"][0]["currentValue"], "plan");
    editor.send(set_option(3, "thought_level", "high")).await;
    editor.action().await;
    let options = editor.next().await["result"]["configOptions"].clone();
    assert_eq!(options[2]["currentValue"], "high");
    assert_eq!(options[0]["currentValue"], "plan", "the earlier choice holds");
}

/// After a switch to a model that honors fewer levels, a level it doesn't honor is refused: the
/// choices are checked against the model the session is on now, not the one it started on.
#[tokio::test]
async fn a_level_is_checked_against_the_model_switched_to() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "model", "openai/mini")).await;
    editor.action().await;
    editor.next().await;
    editor.send(set_option(3, "thought_level", "high")).await;
    let refused = editor.next().await;
    assert_eq!(refused["error"]["data"], "no thinking level `high`; available: off");
}

fn state_in(
    mode: &str,
    model: (&str, &str),
    thinking: luxe_core::provider::ThinkingLevel,
) -> Event {
    Event::StateChanged(luxe_core::EngineState {
        model: luxe_core::ModelRef::new(model.0, model.1),
        mode: mode.into(),
        thinking,
        ..luxe_core::EngineState::default()
    })
}

/// A change made from luxe's side (plan mode finishing, `luxe join`) reaches the editor as the
/// protocol's own mode update, then the options, in the shape Zed reads
/// (`handle_session_notification`). Without it the toolbar keeps showing the old mode.
#[tokio::test]
async fn a_mode_changed_from_luxes_side_goes_out_as_updates() {
    use luxe_core::provider::ThinkingLevel::Low;
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.emit(state_in("plan", ("anthropic", "sonnet"), Low)).await;
    let mode = editor.next().await;
    assert_eq!(mode["method"], "session/update");
    assert_eq!(mode["params"]["sessionId"], "s1");
    assert_eq!(
        mode["params"]["update"],
        json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" })
    );
    let options = editor.next().await["params"]["update"].clone();
    assert_eq!(options["sessionUpdate"], "config_option_update");
    assert_eq!(options["configOptions"][0]["currentValue"], "plan");
}

/// The model and the level change from luxe's side too (`/model` in a joined terminal).
#[tokio::test]
async fn a_model_changed_from_luxes_side_goes_out_with_its_levels() {
    use luxe_core::provider::ThinkingLevel::Off;
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.emit(state_in("build", ("openai", "mini"), Off)).await;
    let update = editor.next().await["params"]["update"].clone();
    assert_eq!(update["sessionUpdate"], "config_option_update");
    assert_eq!(update["configOptions"][1]["currentValue"], "openai/mini");
    assert_eq!(update["configOptions"][2]["options"], json!([{ "value": "off", "name": "off" }]));
}

/// What the editor already shows is not sent again: the engine reports state on every turn and
/// cancel, and a choice made from the editor comes back as a report.
#[tokio::test]
async fn a_report_that_changes_nothing_sends_no_update() {
    use luxe_core::provider::ThinkingLevel::Low;
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.emit(state_in("build", ("anthropic", "sonnet"), Low)).await;
    editor.send(set_option(2, "mode", "plan")).await;
    editor.action().await;
    assert_eq!(editor.next().await["id"], 2, "no update came before the answer");
    // The engine's report of the choice just made
    editor.emit(state_in("plan", ("anthropic", "sonnet"), Low)).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "marker".into() }).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "marker");
}

/// The engine may land somewhere other than the guess (a mode brings its own model), and the
/// editor is corrected.
#[tokio::test]
async fn a_report_that_differs_from_the_choice_corrects_the_editor() {
    use luxe_core::provider::ThinkingLevel::Off;
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "mode", "plan")).await;
    editor.action().await;
    editor.next().await;
    editor.emit(state_in("plan", ("openai", "mini"), Off)).await;
    let update = editor.next().await["params"]["update"].clone();
    assert_eq!(update["configOptions"][1]["currentValue"], "openai/mini");
}

/// The same change reported twice (the engine reports state on every turn) is sent once: the
/// editor's picture is remembered, so a repeat is no change.
#[tokio::test]
async fn a_change_from_luxes_side_is_sent_once() {
    use luxe_core::provider::ThinkingLevel::Low;
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.emit(state_in("plan", ("anthropic", "sonnet"), Low)).await;
    editor.next().await;
    editor.next().await;
    editor.emit(state_in("plan", ("anthropic", "sonnet"), Low)).await;
    editor.emit(Event::TokenDelta { block: 0, delta: "marker".into() }).await;
    assert_eq!(editor.next().await["params"]["update"]["content"]["text"], "marker");
}

/// Zed's `default_config_options` (`apply_default_config_options`): right after `session/new` it
/// calls `session/set_config_option` for each default, with the value Zed read from its settings,
/// and takes each answer's options as the picture. `{"mode": "plan", "thought_level": "high"}` has
/// to land, in whatever order Zed walks the options, and the last answer shows both.
#[tokio::test]
async fn zeds_default_config_options_apply_through_the_setters() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_option(2, "thought_level", "high")).await;
    editor.send(set_option(3, "mode", "plan")).await;
    assert!(matches!(editor.action().await, Action::SetThinkingLevel(_)));
    assert!(matches!(editor.action().await, Action::SetMode(mode) if mode == "plan"));
    editor.next().await;
    let last = editor.next().await["result"]["configOptions"].clone();
    assert_eq!(
        (last[0]["currentValue"].as_str(), last[2]["currentValue"].as_str()),
        (Some("plan"), Some("high"))
    );
}

/// Zed's `default_mode` is read against `modes` only when no `configOptions` came back, so it is
/// never applied here; a setting that names a mode luxe lacks is refused with the list, which Zed
/// logs. This is what Zed sends for it when it does apply.
#[tokio::test]
async fn a_default_mode_luxe_lacks_is_refused_with_the_modes() {
    let mut editor = Harness::start();
    editor.open_session().await;
    editor.send(set_mode(2, "manual")).await;
    let refused = editor.next().await;
    assert_eq!(refused["error"]["data"], "no mode `manual`; available: build, plan");
}

/// A launch in plan mode makes the engine report state at once, before the editor has its
/// `session/new` answer. An update naming a session the editor doesn't know yet would be dropped,
/// and the picker would stay wrong, so the answer comes first and the correction after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_to_session_new_comes_before_any_update() {
    use luxe_core::provider::ThinkingLevel::Off;
    let mut editor = Harness::start();
    editor.emit(state_in("plan", ("openai", "mini"), Off)).await;
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": ROOT, "mcpServers": [] } }))
        .await;
    let answer = editor.next().await;
    assert_eq!(answer["id"], 1, "the answer is first: {answer}");
    assert_eq!(answer["result"]["modes"]["currentModeId"], "build");
    let listed = editor.next().await;
    assert_eq!(listed["params"]["update"]["sessionUpdate"], "available_commands_update");
    let correction = editor.next().await;
    assert_eq!(correction["params"]["update"]["currentModeId"], "plan");
}

/// The engine can answer a choice with a report that differs (a mode brings its own model) before
/// the choice's answer is written. Zed replaces its options with the answer, so an answer written
/// after the correction would undo it. The answer goes first, then the correction.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_to_a_choice_is_written_before_the_engines_correction() {
    use luxe_core::provider::ThinkingLevel::Off;
    for round in 0..20 {
        let mut editor = Harness::start();
        editor.open_session().await;
        editor.send(set_option(2, "mode", "plan")).await;
        editor.action().await;
        // The engine's report is already on its way when the answer is written
        editor.emit(state_in("plan", ("openai", "mini"), Off)).await;
        let answer = editor.next().await;
        assert_eq!(answer["id"], 2, "round {round}: the answer is first: {answer}");
        assert_eq!(answer["result"]["configOptions"][0]["currentValue"], "plan");
        let correction = editor.next().await["params"]["update"].clone();
        assert_eq!(correction["configOptions"][1]["currentValue"], "openai/mini", "round {round}");
    }
}

/// The commands are listed once the editor knows the session, as the first update after the
/// `session/new` answer: Zed fills its `/` menu from this and has no other way to learn them.
#[tokio::test]
async fn the_commands_are_listed_right_after_the_session_is_answered() {
    let mut editor = Harness::start();
    editor
        .send(json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new",
            "params": { "cwd": ROOT, "mcpServers": [] } }))
        .await;
    assert_eq!(editor.next().await["id"], 1);
    let listed = editor.next().await;
    assert_eq!(listed["method"], "session/update");
    assert_eq!(listed["params"]["sessionId"], "s1");
    let update = &listed["params"]["update"];
    assert_eq!(update["sessionUpdate"], "available_commands_update");
    let names: Vec<_> = update["availableCommands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(|command| command["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["compact", "context", "cost", "new"]);
}
