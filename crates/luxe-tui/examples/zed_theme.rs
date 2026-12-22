//! zed_theme — luxe's built-in themes as one Zed theme family.
//!
//! Zed's agent panel is where luxe runs when it is an agent in Zed, so the editor around it should
//! be the same colors, in whichever of luxe's themes the person uses. `luxe-core`'s theme JSON is
//! the source, as it is for the site's CSS, and this writes Zed's copy from it: editing the
//! generated file by hand is a mistake the next run undoes, and `scripts/zed-theme.sh --check`
//! fails until it does.
//!
//! ```sh
//! cargo run -p luxe-tui --example zed_theme > editors/zed/themes/luxe.json
//! ```

use luxe_core::theme::ThemeRegistry;
use luxe_tui::theme::zed::family;

/// The family's name. Zed lists themes by name in one flat list, so each carries a `luxe` marker
/// (`luxe nord`) rather than leaning on the family to say whose it is.
const FAMILY: &str = "luxe";

fn main() {
    let registry = ThemeRegistry::new();
    let themes: Vec<_> = registry
        .names()
        .into_iter()
        .map(|name| {
            let tokens = registry.resolve(&name).expect("a name the registry lists resolves");
            (name, tokens)
        })
        .collect();
    let themes: Vec<(&str, _)> =
        themes.iter().map(|(name, tokens)| (name.as_str(), tokens.clone())).collect();
    print!("{}", family(FAMILY, &themes));
}
