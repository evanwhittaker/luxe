//! Launch picks — what a new session's pickers show, from the launch's settings and the catalog.
//!
//! The engine reports no state until something changes, so the editor's first picture of the
//! pickers is built here from the same settings the engine starts on.

use luxe_core::event::{EngineState, ModelChoice, ModelRef};

use super::pickers::Picks;
use crate::engine_setup::AgentSettings;

/// The modes luxe has, which are the only ones a session can be in.
const MODES: [&str; 2] = [luxe_core::mode::BUILD, luxe_core::mode::PLAN];

/// The pickers for a session started with `settings`.
pub(super) fn for_launch(settings: &AgentSettings) -> Picks {
    picks_from(settings, crate::model_catalog::choices(settings))
}

/// The pickers for `settings`, offering `models`.
fn picks_from(settings: &AgentSettings, models: Vec<ModelChoice>) -> Picks {
    let model = settings.launch_model();
    let reference = ModelRef::new(model.r#ref.provider.clone(), model.r#ref.id.clone())
        .with_display(Some(model.display().to_string()));
    let state = EngineState {
        model: reference,
        mode: starting_mode(settings),
        thinking: settings.starting_thinking(),
        ..EngineState::default()
    };
    Picks { modes: MODES.map(String::from).to_vec(), models, state, chosen: Default::default() }
}

fn starting_mode(settings: &AgentSettings) -> String {
    let asked = settings.initial_mode.as_deref();
    let known = asked.filter(|mode| MODES.contains(mode));
    known.unwrap_or(luxe_core::mode::BUILD).to_string()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::engine_setup::test_model::{in_isolation, settings_for};
    use luxe_core::provider::ThinkingLevel;

    fn picks_with(change: impl FnOnce(&mut AgentSettings)) -> Picks {
        in_isolation(|root, port| async move {
            let mut settings = settings_for(&root, port);
            change(&mut settings);
            picks_from(&settings, Vec::new())
        })
    }

    /// The editor's first picture is the model the launch named, in build mode: a session that
    /// showed another would switch the moment the person touched a picker.
    #[test]
    fn a_session_starts_on_the_launch_model_in_build() {
        let picks = picks_with(|_| {});
        assert_eq!(picks.state.model.model, "test-model");
        assert_eq!(picks.state.model.provider, "loopback");
        assert_eq!(picks.state.mode, "build");
        assert_eq!(picks.modes, ["build", "plan"]);
    }

    /// `--plan` or `agent.default_mode` starts the engine in plan, so the editor must say so.
    #[test]
    fn a_launch_in_plan_mode_shows_plan() {
        let picks = picks_with(|settings| settings.initial_mode = Some("plan".into()));
        assert_eq!(picks.state.mode, "plan");
    }

    /// A mode the picker doesn't list can't be the current one: Zed would have no value to show.
    #[test]
    fn a_launch_mode_luxe_lacks_shows_build() {
        let picks = picks_with(|settings| settings.initial_mode = Some("yolo".into()));
        assert_eq!(picks.state.mode, "build");
    }

    /// A reasoning model, which honors the levels below `xhigh` unless its map says otherwise.
    fn reasoning(settings: &mut AgentSettings) -> &mut luxe_core::ModelInfo {
        let model = settings.model.as_mut().expect("these settings chose a model");
        model.reasoning = true;
        model
    }

    /// The level the launch asked for (`--thinking`), where the default is `off`: dropping
    /// `starting_thinking()` shows `off` and fails this.
    #[test]
    fn a_launch_thinking_level_is_shown() {
        let picks = picks_with(|settings| {
            reasoning(settings);
            settings.initial_thinking = Some(ThinkingLevel::High);
        });
        assert_eq!(picks.state.thinking, ThinkingLevel::High);
    }

    /// With no flag, the model's own starting level is what the engine runs on.
    #[test]
    fn a_models_own_starting_level_is_shown_when_nothing_was_asked() {
        let picks = picks_with(|settings| {
            reasoning(settings).default_thinking = Some(ThinkingLevel::Medium);
        });
        assert_eq!(picks.state.thinking, ThinkingLevel::Medium);
    }

    /// A level the model lacks is shown as the level it falls to, which is what the engine runs:
    /// `xhigh` is opt-in, so a model that doesn't declare it runs `high`.
    #[test]
    fn a_level_the_model_lacks_is_shown_as_it_clamps() {
        let picks = picks_with(|settings| {
            reasoning(settings);
            settings.initial_thinking = Some(ThinkingLevel::XHigh);
        });
        assert_eq!(picks.state.thinking, ThinkingLevel::High);
    }
}
