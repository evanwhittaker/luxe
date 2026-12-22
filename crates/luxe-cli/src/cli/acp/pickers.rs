//! ACP pickers — luxe's mode, model and thinking level as Zed's session controls (pure).
//!
//! The mode goes out twice on purpose. `modes` is what the protocol has for it, and Zed ignores that
//! field whenever `configOptions` is present, so the same choice is also a `mode` option that Zed
//! draws in its toolbar and fills from `default_config_options`.

use agent_client_protocol_schema::v1::{
    ConfigOptionUpdate, CurrentModeUpdate, Error as RpcError, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigOptionValue, SessionConfigSelectOption, SessionMode,
    SessionModeState, SessionUpdate,
};
use luxe_core::engine::Action;
use luxe_core::event::{EngineState, ModelChoice};
use luxe_core::provider::ThinkingLevel;
use serde_json::Value;
use std::collections::HashMap;

/// The id of the mode option.
pub(super) const MODE: &str = "mode";
/// The id of the model option.
pub(super) const MODEL: &str = "model";
/// The id of the thinking level option.
pub(super) const THINKING: &str = "thought_level";

/// What a session offers and where it stands, as the editor draws it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picks {
    /// Every mode's name, in the order the editor lists them
    pub(super) modes: Vec<String>,
    /// The models that can be switched to
    pub(super) models: Vec<ModelChoice>,
    /// The mode, model and thinking level in force
    pub(super) state: EngineState,
    /// The level picked for each model this session, by `provider/model`, which the engine
    /// restores when the session returns to that model
    pub(super) chosen: HashMap<String, ThinkingLevel>,
}

impl Picks {
    /// The session's modes, for `session/new`.
    pub(super) fn mode_state(&self) -> SessionModeState {
        let modes = self.mode_names().iter().map(|name| mode_entry(name)).collect();
        SessionModeState::new(self.state.mode.clone(), modes)
    }

    /// The mode, model and thinking level as options, for `session/new` and for every change.
    pub(super) fn options(&self) -> Vec<SessionConfigOption> {
        vec![self.mode_option(), self.model_option(), self.thinking_option()]
    }

    /// The same picks after the engine reported `state`.
    pub(super) fn with_state(&self, state: &EngineState) -> Self {
        Self { state: state.clone(), ..self.clone() }
    }

    /// The picks once `action` has taken effect, which is what the engine will report.
    ///
    /// Anything that isn't a picker's action leaves them as they are.
    pub(super) fn after(&self, action: &Action) -> Self {
        let mut next = self.clone();
        match action {
            Action::SetMode(mode) => next.state.mode = mode.clone(),
            Action::SetThinkingLevel(level) => next.choose_level(*level),
            Action::SetModel(model) => next.switch_model(model),
            _ => {}
        }
        next
    }

    /// Records a level picked for the model in force, as the engine does.
    fn choose_level(&mut self, level: ThinkingLevel) {
        self.chosen.insert(model_key(&self.state), level);
        self.state.thinking = level;
    }

    /// Moves to `model` the way the engine does: the level picked for it earlier, else its own
    /// starting level, else the one in force, then clamped to what it honors.
    fn switch_model(&mut self, model: &luxe_core::ModelInfo) {
        let key = format!("{}/{}", model.r#ref.provider, model.r#ref.id);
        let named = self.models.iter().find(|choice| choice_key(choice) == key);
        let name = named.map_or_else(|| model.display().to_string(), |choice| choice.name.clone());
        self.state.model = luxe_core::event::ModelRef::new(&model.r#ref.provider, &model.r#ref.id)
            .with_display(Some(name));
        let wanted = self.chosen.get(&key).copied().or(model.default_thinking);
        self.state.thinking = model.effective_thinking_level(wanted.unwrap_or(self.state.thinking));
    }

    fn mode_option(&self) -> SessionConfigOption {
        let names = self.mode_names();
        let entries = names.iter().map(|name| select_entry(name, name)).collect::<Vec<_>>();
        SessionConfigOption::select(MODE, "Mode", self.state.mode.clone(), entries)
            .category(SessionConfigOptionCategory::Mode)
    }

    /// The modes, with the current one first when the list lacks it.
    fn mode_names(&self) -> Vec<String> {
        let mut names = self.modes.clone();
        if !names.contains(&self.state.mode) {
            names.insert(0, self.state.mode.clone());
        }
        names
    }

    fn model_option(&self) -> SessionConfigOption {
        let current = model_key(&self.state);
        let mut entries: Vec<_> = self
            .models
            .iter()
            .map(|choice| select_entry(&choice_key(choice), &choice.name))
            .collect();
        // A model chosen outside the catalog still has to be a value the option can hold
        if !entries.iter().any(|entry| entry.value.0.as_ref() == current) {
            entries.insert(0, select_entry(&current, &model_name(&self.state)));
        }
        SessionConfigOption::select(MODEL, "Model", current, entries)
            .category(SessionConfigOptionCategory::Model)
    }

    fn thinking_option(&self) -> SessionConfigOption {
        let current = self.state.thinking;
        let mut levels = self.levels_of_current_model();
        if !levels.contains(&current) {
            levels.push(current);
        }
        let entries = levels.iter().map(|level| select_entry(level.as_str(), level.as_str()));
        SessionConfigOption::select(
            THINKING,
            "Thinking",
            current.as_str(),
            entries.collect::<Vec<_>>(),
        )
        .category(SessionConfigOptionCategory::ThoughtLevel)
    }

    /// The levels the active model honors; only `off` when the catalog doesn't know it.
    fn levels_of_current_model(&self) -> Vec<ThinkingLevel> {
        let key = model_key(&self.state);
        let known = self.models.iter().find(|choice| choice_key(choice) == key);
        known.map_or_else(|| vec![ThinkingLevel::Off], |choice| choice.thinking_levels.clone())
    }
}

/// The update that tells the editor `after` differs from `before`, if it does.
///
/// A model change sends all the options, since the thinking levels on offer depend on the model.
pub(super) fn changes(before: &Picks, after: &Picks) -> Vec<SessionUpdate> {
    let mut updates = Vec::new();
    if before.state.mode != after.state.mode {
        let mode = CurrentModeUpdate::new(after.state.mode.clone());
        updates.push(SessionUpdate::CurrentModeUpdate(mode));
    }
    if before.options() != after.options() {
        let options = ConfigOptionUpdate::new(after.options());
        updates.push(SessionUpdate::ConfigOptionUpdate(options));
    }
    updates
}

/// The action for `session/set_mode`, or a refusal naming the modes there are.
pub(super) fn set_mode(picks: &Picks, mode: &str) -> Result<Action, RpcError> {
    if !picks.modes.iter().any(|name| name == mode) {
        return Err(unknown("mode", mode, &picks.modes));
    }
    Ok(Action::SetMode(mode.to_string()))
}

/// The action for `session/set_config_option`, or a refusal naming what's available.
///
/// `resolve` turns a provider and model id into the full model the engine switches to.
pub(super) fn set_option(
    picks: &Picks,
    id: &str,
    value: &SessionConfigOptionValue,
    resolve: &dyn Fn(&str, &str) -> luxe_core::ModelInfo,
) -> Result<Action, RpcError> {
    let Some(value) = value.as_value_id().map(|value| value.0.as_ref()) else {
        return Err(invalid(format!(
            "the `{id}` option takes one of its listed values, not a switch"
        )));
    };
    match id {
        MODE => set_mode(picks, value),
        MODEL => set_model(picks, value, resolve),
        THINKING => set_thinking(picks, value),
        other => Err(unknown("option", other, &[MODE, MODEL, THINKING])),
    }
}

fn set_model(
    picks: &Picks,
    value: &str,
    resolve: &dyn Fn(&str, &str) -> luxe_core::ModelInfo,
) -> Result<Action, RpcError> {
    let on_offer = picks.models.iter().any(|choice| choice_key(choice) == value);
    let Some((provider, model)) = value.split_once('/').filter(|_| on_offer) else {
        let keys: Vec<_> = picks.models.iter().map(choice_key).collect();
        return Err(unknown("model", value, &keys));
    };
    Ok(Action::SetModel(resolve(provider, model)))
}

fn set_thinking(picks: &Picks, value: &str) -> Result<Action, RpcError> {
    let levels = picks.levels_of_current_model();
    let Some(level) = levels.iter().find(|level| level.as_str() == value) else {
        let names: Vec<_> = levels.iter().map(|level| level.as_str()).collect();
        return Err(unknown("thinking level", value, &names));
    };
    Ok(Action::SetThinkingLevel(*level))
}

fn unknown(what: &str, got: &str, available: &[impl AsRef<str>]) -> RpcError {
    let names: Vec<_> = available.iter().map(AsRef::as_ref).collect();
    invalid(format!("no {what} `{got}`; available: {}", names.join(", ")))
}

fn invalid(message: String) -> RpcError {
    RpcError::invalid_params().data(Value::String(message))
}

fn mode_entry(name: &str) -> SessionMode {
    SessionMode::new(name.to_string(), name.to_string())
}

fn select_entry(value: &str, name: &str) -> SessionConfigSelectOption {
    SessionConfigSelectOption::new(value.to_string(), name.to_string())
}

fn choice_key(choice: &ModelChoice) -> String {
    format!("{}/{}", choice.provider, choice.model)
}

/// What to call the model in force; an empty id means none is chosen.
fn model_name(state: &EngineState) -> String {
    match state.model.display() {
        "" => "no model chosen".to_string(),
        name => name.to_string(),
    }
}

fn model_key(state: &EngineState) -> String {
    format!("{}/{}", state.model.provider, state.model.model)
}

#[cfg(test)]
impl Picks {
    /// Build and plan, on one model with a few levels, for tests that need some picks.
    pub(super) fn fixture() -> Self {
        tests::picks()
    }
}

#[cfg(test)]
mod tests;
