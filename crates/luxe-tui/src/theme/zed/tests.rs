use super::*;
use luxe_core::theme::ThemeRegistry;
use serde_json::Value;

fn luxe() -> Value {
    let resolved = ThemeRegistry::new().resolve("luxe").expect("a built-in");
    let family = family("luxe", &[("luxe", resolved)]);
    serde_json::from_str(&family).expect("the family is JSON")
}

fn style(family: &Value) -> &Value {
    &family["themes"][0]["style"]
}

/// The family names itself, points at Zed's schema, and holds one dark theme named for luxe.
/// Breaks if the schema line is dropped (Zed's editor stops validating the file) or the mode is
/// wrong, which makes Zed pick the light chrome around a dark palette.
#[test]
fn the_family_is_a_zed_theme_file_with_one_dark_theme() {
    let family = luxe();
    assert_eq!(family["$schema"], "https://zed.dev/schema/themes/v0.2.0.json");
    assert_eq!(family["name"], "luxe");
    assert_eq!(family["themes"].as_array().expect("themes").len(), 1);
    assert_eq!(family["themes"][0]["name"], "luxe");
    assert_eq!(family["themes"][0]["appearance"], "dark");
}

/// The default theme's three colors the plan names, each on the Zed key that shows it: the
/// editor's background and foreground, and the accent on the text and the focused border.
/// Breaks if the mapping reads another token or the palette moves without the file following.
#[test]
fn the_default_themes_palette_lands_on_the_keys_that_show_it() {
    let family = luxe();
    let style = style(&family);
    assert_eq!(style["editor.background"], "#12100e");
    assert_eq!(style["editor.foreground"], "#e4dfd6");
    assert_eq!(style["text"], "#e4dfd6");
    assert_eq!(style["text.accent"], "#ddc084");
    assert_eq!(style["border.focused"], "#ddc084");
    assert_eq!(style["terminal.background"], "#12100e");
}

/// The editor and its whole frame share one background, for one calm surface, and muted text is
/// luxe's muted. Breaks if any panel, header, bar or tab is painted a shade off the editor, or
/// muted and plain text are swapped.
#[test]
fn the_frame_shares_the_editors_background_and_muted_text_is_muted() {
    let family = luxe();
    let style = style(&family);
    let editor = &style["editor.background"];
    for key in FRAME {
        assert_eq!(&style[key], editor, "{key}");
    }
    assert_eq!(style["text.muted"], "#97938c");
}

/// With one background, lines and popovers are what set things apart: a pane's border and the
/// raised surface of a menu or modal stay off the background. Breaks if either is flattened too.
#[test]
fn borders_and_popovers_stand_off_the_one_background() {
    let family = luxe();
    let style = style(&family);
    let editor = &style["editor.background"];
    assert_ne!(&style["border"], editor);
    assert_ne!(&style["elevated_surface.background"], editor);
}

/// Every surface of Zed's frame: panels and their headers, bars, tabs, the terminal.
const FRAME: &[&str] = &[
    "background",
    "surface.background",
    "panel.background",
    "title_bar.background",
    "title_bar.inactive_background",
    "status_bar.background",
    "toolbar.background",
    "tab_bar.background",
    "tab.active_background",
    "tab.inactive_background",
    "editor.gutter.background",
    "editor.subheader.background",
    "terminal.background",
];

/// Status colors are luxe's: the same red, amber, green and cyan the terminal shows for an
/// error, a warning, a success and a note.
#[test]
fn status_colors_are_luxes() {
    let family = luxe();
    let style = style(&family);
    assert_eq!(style["error"], "#e68485");
    assert_eq!(style["warning"], "#faaa51");
    assert_eq!(style["success"], "#81caa0");
    assert_eq!(style["info"], "#85c7d7");
}

/// Syntax follows the terminal's own roles: a keyword is `accentSecondary` here as in a code
/// block there, a string is success green, a comment is muted and italic. Breaks if the table
/// reads a different role for a capture, or loses a comment's italics.
#[test]
fn syntax_is_colored_as_the_terminal_colors_it() {
    let family = luxe();
    let syntax = &style(&family)["syntax"];
    assert_eq!(syntax["keyword"]["color"], "#d2a5cd");
    assert_eq!(syntax["string"]["color"], "#81caa0");
    assert_eq!(syntax["function"]["color"], "#ddc084");
    assert_eq!(syntax["comment"]["color"], "#97938c");
    assert_eq!(syntax["comment"]["font_style"], "italic");
    assert_eq!(syntax["keyword"]["font_style"], Value::Null);
}

/// Every syntax color is text on the editor's background and clears the floor the rest of the
/// palette does, and none is `dim`, the rule color. Breaks if a capture is given a color a
/// reader can't read.
#[test]
fn every_syntax_color_is_readable_and_none_is_dim() {
    let family = luxe();
    let style = style(&family);
    let background = style["editor.background"].as_str().expect("a background");
    for (name, rule) in style["syntax"].as_object().expect("syntax") {
        let color = rule["color"].as_str().expect("a color");
        assert!(contrast(color, background) >= 4.5, "{name}: {color} on {background}");
        assert_ne!(color, "#4d4a45", "{name} is colored with dim");
    }
}

/// Every color in the file is a hex Zed reads: `#rrggbb`, or `#rrggbbaa` for the translucent
/// ones. Breaks if a token that isn't RGB (an ANSI index or the default) leaks in as a word.
#[test]
fn every_color_is_a_hex() {
    let family = luxe();
    let mut found = 0;
    walk(&family, &mut |text| {
        let Some(digits) = text.strip_prefix('#') else { return };
        found += 1;
        assert!(matches!(digits.len(), 6 | 8), "{text}");
        assert!(digits.chars().all(|c| c.is_ascii_hexdigit()), "{text}");
    });
    assert!(found > 100, "only {found} colors");
}

/// The selection color of each player is its cursor color with transparency, so text under a
/// selection stays readable. Breaks if a selection is opaque.
#[test]
fn player_selections_are_translucent() {
    let family = luxe();
    let players = style(&family)["players"].as_array().expect("players");
    assert!(players.len() >= 4);
    for player in players {
        let (cursor, selection) = (
            player["cursor"].as_str().expect("cursor"),
            player["selection"].as_str().expect("sel"),
        );
        assert_eq!(selection.len(), 9, "{selection}");
        assert!(selection.starts_with(cursor), "{selection} is not {cursor} with alpha");
    }
}

/// The same input gives the same bytes, and the file ends in a newline: the check compares text,
/// so a wobble would read as a stale file.
#[test]
fn the_document_is_stable_and_ends_in_a_newline() {
    let resolved = ThemeRegistry::new().resolve("luxe").expect("a built-in");
    let again = family("luxe", &[("luxe", resolved.clone())]);
    assert_eq!(again, family("luxe", &[("luxe", resolved)]));
    assert!(again.ends_with("}\n"));
}

fn walk(value: &Value, visit: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => visit(text),
        Value::Array(items) => items.iter().for_each(|item| walk(item, visit)),
        Value::Object(map) => map.values().for_each(|item| walk(item, visit)),
        _ => {}
    }
}

fn luminance(hex: &str) -> f32 {
    let channel = |raw: u8| {
        let value = f32::from(raw) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex");
    0.2126 * channel(byte(1)) + 0.7152 * channel(byte(3)) + 0.0722 * channel(byte(5))
}

fn contrast(fore: &str, back: &str) -> f32 {
    let (a, b) = (luminance(fore), luminance(back));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The keys Zed's theme schema (v0.2.0, `https://zed.dev/schema/themes/v0.2.0.json`) lists for a
/// theme's style, copied from it. The schema doesn't forbid others, but Zed ignores a key it
/// doesn't read, so one outside the list is a color that does nothing.
const SCHEMA_KEYS: &str = include_str!("fixtures/schema_keys.txt");

/// Every key the file sets is one Zed reads. Breaks if a key is invented or misspelled
/// (`panel.backgrond`), which Zed would skip without a word.
#[test]
fn every_style_key_is_one_zeds_schema_lists() {
    let known: Vec<&str> = SCHEMA_KEYS.lines().collect();
    let family = luxe();
    for key in style(&family).as_object().expect("a style").keys() {
        assert!(known.contains(&key.as_str()), "{key} is not in Zed's theme schema");
    }
}

/// The schema is the one the file names, and the copy of its keys has what a theme can't do
/// without. Breaks if the copy is truncated, which would let any key through the test above.
#[test]
fn the_copy_of_the_schemas_keys_is_whole() {
    let known: Vec<&str> = SCHEMA_KEYS.lines().collect();
    assert!(known.len() > 120, "{} keys", known.len());
    for key in ["editor.background", "syntax", "players", "terminal.ansi.red", "text.accent"] {
        assert!(known.contains(&key), "{key} is missing from the copy");
    }
}

/// The captures follow Zed's own: no key outside the set a Zed theme is known to style.
#[test]
fn syntax_captures_are_ones_zed_names() {
    let known = [
        "attribute",
        "boolean",
        "comment",
        "comment.doc",
        "constant",
        "constructor",
        "embedded",
        "emphasis",
        "emphasis.strong",
        "enum",
        "function",
        "hint",
        "keyword",
        "label",
        "link_text",
        "link_uri",
        "number",
        "operator",
        "predictive",
        "preproc",
        "primary",
        "property",
        "punctuation",
        "punctuation.bracket",
        "punctuation.delimiter",
        "punctuation.list_marker",
        "punctuation.special",
        "string",
        "string.escape",
        "string.regex",
        "string.special",
        "string.special.symbol",
        "tag",
        "text.literal",
        "title",
        "type",
        "variable",
        "variable.special",
        "variant",
    ];
    let family = luxe();
    let syntax = style(&family)["syntax"].as_object().expect("syntax").clone();
    for capture in syntax.keys() {
        assert!(known.contains(&capture.as_str()), "{capture} is not a capture Zed names");
    }
    assert_eq!(syntax.len(), known.len(), "a capture was dropped");
}

fn every_built_in() -> Vec<(String, Value)> {
    let registry = ThemeRegistry::new();
    registry
        .names()
        .into_iter()
        .map(|name| {
            let tokens = registry.resolve(&name).expect("a built-in");
            let text = family("luxe", &[(&name, tokens)]);
            (name, serde_json::from_str(&text).expect("JSON"))
        })
        .collect()
}

/// Every built-in theme generates: each token the mapping reads is an RGB color in each of them,
/// and each comes out a complete dark theme. Breaks when a theme is added whose palette leaves a
/// mapped token as an ANSI index or the default, which would otherwise show up as a panic in the
/// generator on someone else's machine.
#[test]
fn every_built_in_theme_generates_a_complete_theme() {
    let reference = style(&luxe()).as_object().expect("a style").len();
    let all = every_built_in();
    assert!(all.len() >= 30, "only {} themes", all.len());
    for (name, family) in &all {
        let style = style(family).as_object().expect("a style");
        assert_eq!(style.len(), reference, "{name} has {} keys", style.len());
        assert_eq!(family["themes"][0]["appearance"], "dark", "{name}");
    }
}

/// The family holds one theme per built-in, each under its own name and in the registry's order,
/// so Zed's picker lists them the way luxe's does.
#[test]
fn the_family_lists_every_built_in_in_the_registry_s_order() {
    let registry = ThemeRegistry::new();
    let themes: Vec<_> = registry
        .names()
        .into_iter()
        .map(|name| {
            let tokens = registry.resolve(&name).expect("a built-in");
            (name, tokens)
        })
        .collect();
    let borrowed: Vec<(&str, _)> = themes.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
    let parsed: Value = serde_json::from_str(&family("luxe", &borrowed)).expect("JSON");
    let listed: Vec<&str> = parsed["themes"]
        .as_array()
        .expect("themes")
        .iter()
        .map(|t| t["name"].as_str().expect("n"))
        .collect();
    let expected: Vec<String> = registry.names().iter().map(|n| display_name(n)).collect();
    assert_eq!(listed, expected);
}

/// In every theme, the wrap guide of the line being edited stands out more than the others, and a
/// pane's border more than the rule inside it. "More" is distance from the editor's background.
/// Breaks if the two are swapped, which draws the active guide fainter than the inactive ones.
#[test]
fn the_active_wrap_guide_and_the_focused_border_stand_out() {
    for (name, family) in every_built_in() {
        let style = style(&family);
        let background = style["editor.background"].as_str().expect("a background");
        let away =
            |key: &str| (luminance(style[key].as_str().expect(key)) - luminance(background)).abs();
        assert!(away("editor.active_wrap_guide") > away("editor.wrap_guide"), "{name}: guides");
        assert!(away("border") > away("border.variant"), "{name}: borders");
    }
}

/// The file that ships, `editors/zed/themes/luxe.json`, as committed.
const SHIPPED: &str = include_str!("../../../../../editors/zed/themes/luxe.json");

/// The committed file has every built-in, and its `luxe` theme has the colors the plan names for
/// the default theme. This reads the file itself rather than a fresh generation, so a hand edit
/// that the staleness script would also catch is caught here too, in a `cargo test` run.
#[test]
fn the_shipped_file_has_every_theme_and_luxes_colors() {
    let shipped: Value = serde_json::from_str(SHIPPED).expect("the shipped file is JSON");
    let names: Vec<&str> = shipped["themes"]
        .as_array()
        .expect("themes")
        .iter()
        .map(|theme| theme["name"].as_str().expect("a name"))
        .collect();
    let expected: Vec<String> =
        ThemeRegistry::new().names().iter().map(|n| display_name(n)).collect();
    assert_eq!(names, expected);
    let luxe = shipped["themes"].as_array().expect("themes").iter().find(|t| t["name"] == "luxe");
    let style = &luxe.expect("a luxe theme")["style"];
    assert_eq!(style["editor.background"], "#12100e");
    assert_eq!(style["editor.foreground"], "#e4dfd6");
    assert_eq!(style["text.accent"], "#ddc084");
}

/// The shipped file is exactly what the generator writes, byte for byte. The script
/// `scripts/zed-theme.sh --check` says the same from a shell; this says it in `cargo test`.
#[test]
fn the_shipped_file_is_what_the_generator_writes() {
    let registry = ThemeRegistry::new();
    let themes: Vec<(String, _)> = registry
        .names()
        .into_iter()
        .map(|name| {
            let tokens = registry.resolve(&name).expect("a built-in");
            (name, tokens)
        })
        .collect();
    let borrowed: Vec<(&str, _)> = themes.iter().map(|(n, t)| (n.as_str(), t.clone())).collect();
    assert!(SHIPPED == family("luxe", &borrowed), "run scripts/zed-theme.sh");
}

/// A theme whose mapped token isn't an RGB color is refused, naming the theme and the token,
/// rather than given an invented color: the generator is written for luxe's own palettes. Breaks if
/// a non-RGB token is quietly turned into some hex.
#[test]
#[should_panic(expected = "broken.accent is not an RGB color")]
fn a_theme_with_a_non_rgb_token_is_refused_by_name() {
    let mut tokens = ThemeRegistry::new().resolve("luxe").expect("a built-in");
    tokens.insert("accent".into(), luxe_core::theme::ColorValue::Ansi(3));
    family("luxe", &[("broken", tokens)]);
}

/// Zed keeps themes in one flat list by name and drops the family's, so a bare `nord` or `github`
/// would sit among, or be lost behind, themes people already have. Every theme but luxe's own
/// carries the marker, and luxe's own is simply `luxe`: "luxe luxe" would say it twice.
#[test]
fn a_theme_is_named_for_luxe_so_it_is_found_among_zeds_others() {
    assert_eq!(display_name("luxe"), "luxe");
    assert_eq!(display_name("nord"), "luxe nord");
    assert_eq!(display_name("tokyo-night"), "luxe tokyo-night");
}

/// No two themes share a name, since Zed would keep one and drop the other, and none is a bare
/// name another extension is likely to use: only luxe's own and the marked ones appear. Breaks if
/// the marker is lost for some theme, or two names fold into one.
#[test]
fn every_name_in_the_family_is_unique_and_marked() {
    let names: Vec<String> = ThemeRegistry::new().names().iter().map(|n| display_name(n)).collect();
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "two themes share a name");
    for name in &names {
        assert!(name == "luxe" || name.starts_with("luxe "), "{name} is not marked");
    }
}
