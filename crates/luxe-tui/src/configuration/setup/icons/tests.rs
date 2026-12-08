use super::*;
use std::path::PathBuf;

fn config(json: &str) -> Config {
    serde_json::from_str(json).expect("config parses")
}

fn hint() -> TerminalHint {
    TerminalHint {
        terminal: Some("Alacritty"),
        setting: "In alacritty.toml: font.normal.family = \"JetBrainsMono NFM\"".into(),
    }
}

fn font() -> InstalledFont {
    InstalledFont { folder: PathBuf::from("/fonts"), files: vec![] }
}

/// The cursor opens where the reader most likely answers. Breaks if a reader who chose plain
/// shapes is pointed at an install, or one whose icons already show is.
#[test]
fn the_cursor_opens_on_the_likeliest_answer() {
    let plain = IconsStep::open(&config(r#"{"glyphs":"unicode"}"#), true);
    assert_eq!(plain.row(), IconsRow::Plain, "a chosen plain tier wins over detection");
    let seen = IconsStep::open(&config("{}"), true);
    assert_eq!(seen.row(), IconsRow::SeeThemAll, "detection found every icon");
    let said = IconsStep::open(&config(r#"{"brand_icons":true}"#), false);
    assert_eq!(said.row(), IconsRow::SeeThemAll, "the reader said so before");
    let unknown = IconsStep::open(&config("{}"), false);
    assert_eq!(unknown.row(), IconsRow::Install, "nothing says the font is there");
}

/// Enter on the install row starts one install, and a second Enter while it runs starts none.
/// Breaks if a double press downloads twice, or another row starts an install.
#[test]
fn the_install_row_starts_one_install_at_a_time() {
    let mut step = IconsStep::open(&config("{}"), false);
    assert_eq!(step.activate(), Some(ConfigOutcome::InstallFont));
    assert_eq!(step.install, FontInstall::Running);
    assert_eq!(step.activate(), Some(ConfigOutcome::Consumed), "already running");
    step.select(0);
    assert_eq!(step.activate(), None, "any other row moves on");
}

/// A finished install shows the setting and puts the cursor on "I can see them all"; a failure
/// keeps it on the install row so Enter tries again. Breaks if either outcome is dropped.
#[test]
fn an_install_ends_in_the_setting_or_the_reason() {
    let mut step = IconsStep::open(&config("{}"), false);
    step.activate();
    step.installed(Err("`curl` failed".into()), hint());
    assert_eq!(step.install, FontInstall::Failed("`curl` failed".into()));
    assert_eq!(step.row(), IconsRow::Install);
    assert_eq!(step.activate(), Some(ConfigOutcome::InstallFont), "enter tries again");

    step.installed(Ok(font()), hint());
    assert!(matches!(&step.install, FontInstall::Done { hint: shown, .. } if *shown == hint()));
    assert_eq!(step.row(), IconsRow::SeeThemAll);
}

/// Each answer writes what it says, and the install row writes nothing. Breaks if "I can see them
/// all" stops turning the brand marks on, which is the only way macOS gets them.
#[test]
fn each_answer_writes_its_own_settings() {
    let mut step = IconsStep::open(&config("{}"), false);
    assert_eq!(step.choice(), (None, None), "the install row says nothing about what shows");
    step.select(0);
    assert_eq!(step.choice(), (Some(GlyphStyle::Nerd), Some(true)));
    step.select(2);
    assert_eq!(step.choice(), (Some(GlyphStyle::Unicode), None));
}
