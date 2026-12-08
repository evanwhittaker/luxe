#![allow(clippy::unwrap_used)]

use super::*;
use crossterm::event::KeyModifiers;
use luxe_core::auth::LoginScope;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn themes() -> Vec<String> {
    vec!["luxe".into(), "nord".into(), "gruvbox".into()]
}

/// Past the theme and the icons, saying every icon shows, onto the provider step.
fn to_provider(setup: &mut SetupState, configured: bool) {
    setup.on_key(&key(KeyCode::Enter), configured);
    assert_eq!(setup.step(), Step::Icons);
    setup.select(0);
    setup.on_key(&key(KeyCode::Enter), configured);
}

fn fresh(desktop: Option<&str>) -> SetupState {
    SetupState::open(
        SetupMode::FirstRun,
        &Config::default(),
        themes(),
        desktop.map(str::to_string),
        "luxe".into(),
    )
}

/// Moving through the themes repaints the screen in each, and the one chosen is what is
/// written; following the desktop is a choice to write nothing.
#[test]
fn the_theme_step_previews_as_it_moves_and_records_the_choice() {
    let mut setup = fresh(Some("tokyo-night"));
    assert_eq!(setup.choices().theme, None, "the desktop leads when there is one");
    assert_eq!(setup.previewed_theme(), "tokyo-night");
    assert_eq!(
        setup.on_key(&key(KeyCode::Down), false),
        ConfigOutcome::PreviewTheme("luxe".into())
    );
    setup.on_key(&key(KeyCode::Down), false);
    assert_eq!(setup.choices().theme.as_deref(), Some("nord"));

    let plain = fresh(None);
    assert_eq!(plain.choices().theme.as_deref(), Some("luxe"), "no desktop: luxe's own");
}

#[test]
fn enter_walks_the_steps_and_the_last_one_finishes() {
    let mut setup = fresh(None);
    to_provider(&mut setup, true);
    assert_eq!(setup.step(), Step::Provider);
    // Past the sign-in rows to "continue"
    for _ in 0..3 {
        setup.on_key(&key(KeyCode::Down), true);
    }
    setup.on_key(&key(KeyCode::Enter), true);
    assert_eq!(setup.step(), Step::Tools);
    setup.on_key(&key(KeyCode::Enter), true);
    assert_eq!(setup.step(), Step::Start);
    match setup.on_key(&key(KeyCode::Enter), true) {
        ConfigOutcome::FinishSetup(choices) => {
            assert_eq!(choices.start, StartScreen::Launcher);
            assert!(choices.disabled_tools.is_empty(), "every tool stays on by default");
        }
        other => panic!("expected the end of setup, got {other:?}"),
    }
}

/// The sign-in rows are the Configuration surface's own, so each opens the wizard on the list
/// it names.
#[test]
fn the_provider_step_signs_in_through_the_surfaces_own_wizard() {
    let mut setup = fresh(None);
    to_provider(&mut setup, false);
    assert_eq!(
        setup.on_key(&key(KeyCode::Enter), false),
        ConfigOutcome::SignIn(LoginScope::Subscription)
    );
    setup.on_key(&key(KeyCode::Down), false);
    assert_eq!(
        setup.on_key(&key(KeyCode::Enter), false),
        ConfigOutcome::SignIn(LoginScope::ApiKey)
    );
}

/// A credential found in the environment means the provider step can be passed with Enter.
#[test]
fn with_a_provider_already_answering_enter_moves_past_the_provider_step() {
    let mut setup = fresh(None);
    to_provider(&mut setup, true);
    assert_eq!(setup.step(), Step::Provider);
    setup.on_key(&key(KeyCode::Enter), true);
    assert_eq!(setup.step(), Step::Tools);
}

#[test]
fn space_turns_a_tool_off_and_the_choice_names_it() {
    let mut setup = fresh(None);
    to_provider(&mut setup, true);
    for _ in 0..3 {
        setup.on_key(&key(KeyCode::Down), true);
    }
    setup.on_key(&key(KeyCode::Enter), true);
    assert_eq!(setup.step(), Step::Tools);
    setup.on_key(&key(KeyCode::Char(' ')), true);
    let first = luxe_core::tool_catalog::toggleable()[0].name;
    assert_eq!(setup.choices().disabled_tools, vec![first.to_string()]);
}

/// Re-running `luxe init` opens on what the file already says, so finishing without touching
/// anything changes nothing.
#[test]
fn every_answer_starts_from_the_config_in_force() {
    let config: Config = serde_json::from_str(
        r#"{"theme":"gruvbox","tools":{"disabled":["debug"]},"dashboard":{"style":"minimal"}}"#,
    )
    .unwrap();
    let setup = SetupState::open(SetupMode::Init, &config, themes(), None, "gruvbox".into());
    let choices = setup.choices();
    assert_eq!(choices.theme.as_deref(), Some("gruvbox"));
    assert_eq!(choices.disabled_tools, vec!["debug".to_string()]);
    assert_eq!(choices.start, StartScreen::Minimal);
}

#[test]
fn s_skips_from_anywhere_and_esc_steps_back_until_it_leaves() {
    let mut setup = fresh(None);
    assert_eq!(setup.on_key(&key(KeyCode::Char('s')), false), ConfigOutcome::SkipSetup);
    setup.on_key(&key(KeyCode::Enter), false);
    assert_eq!(setup.on_key(&key(KeyCode::Esc), false), ConfigOutcome::Consumed);
    assert_eq!(setup.step(), Step::Theme);
    assert_eq!(setup.on_key(&key(KeyCode::Esc), false), ConfigOutcome::SkipSetup);
}

/// The install row asks the app for an install instead of moving on, and its outcome lands on the
/// step. Breaks if Enter there skips to the provider step without installing.
#[test]
fn the_icons_step_installs_before_it_moves_on() {
    let mut setup = fresh(None);
    setup.on_key(&key(KeyCode::Enter), false);
    setup.select(1);
    assert_eq!(setup.on_key(&key(KeyCode::Enter), false), ConfigOutcome::InstallFont);
    assert_eq!(setup.step(), Step::Icons, "still asking what shows");
    let hint = luxe_core::font_setup::terminal_hint(&|_| None);
    let font = InstalledFont { folder: "/fonts".into(), files: vec![] };
    setup.font_installed(Ok(font), hint);
    assert_eq!(setup.step_list().0, 0, "on to 'I can see them all'");
}

/// The stepper names every step when they fit, and only the one here when they don't. Breaks if a
/// narrow window cuts the last steps off instead.
#[test]
fn a_narrow_stepper_names_only_the_step_here() {
    let mut setup = fresh(None);
    setup.on_key(&key(KeyCode::Enter), false);
    let resolved = luxe_core::theme::ThemeRegistry::new().resolve("dark").expect("dark resolves");
    let theme = crate::theme::styles::ThemeStyles::from_resolved(&resolved, "dark");
    let text = |line: ratatui::text::Line<'static>| line.to_string();
    let wide = text(setup.stepper(&theme, 120));
    assert!(wide.contains("Theme") && wide.contains("5 Start"), "{wide}");
    let narrow = setup.stepper(&theme, 60);
    assert!(narrow.width() <= 60, "{}", text(narrow.clone()));
    let narrow = text(narrow);
    assert!(narrow.contains("2 Icons") && narrow.contains(" 5 "), "{narrow}");
    assert!(!narrow.contains("Provider"), "{narrow}");
}
