//! Zed — luxe's themes as a Zed theme family, for the editor's agent panel and the code beside it.
//!
//! One source, as for the site's CSS: a theme's resolved tokens (`ThemeRegistry::resolve`) are
//! mapped onto Zed's theme keys here, and the file Zed reads is written from that, so editing a
//! hex in `editors/zed/themes/luxe.json` is a mistake the next regeneration undoes. Syntax goes
//! through the terminal's own [`Role`](crate::highlight::Role)s, so code reads in the editor as it
//! does in a luxe code block.

mod chrome;
mod syntax;

use luxe_core::theme::ColorValue;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// The schema Zed validates a theme file against.
const SCHEMA: &str = "https://zed.dev/schema/themes/v0.2.0.json";

/// A theme family named `name` holding each of `themes` (a registry name and its resolved tokens),
/// as the text of a Zed theme file, ending in a newline. Each theme is listed under its
/// [`display_name`].
pub fn family(name: &str, themes: &[(&str, HashMap<String, ColorValue>)]) -> String {
    let entries: Vec<Value> = themes.iter().map(|(label, tokens)| theme(label, tokens)).collect();
    let document = json!({
        "$schema": SCHEMA,
        "name": name,
        "author": "luxe",
        "themes": entries,
    });
    let mut text = serde_json::to_string_pretty(&document).expect("a JSON value serializes");
    text.push('\n');
    text
}

/// One theme: its look (always dark: luxe's palettes are) and every key Zed styles.
fn theme(label: &str, tokens: &HashMap<String, ColorValue>) -> Value {
    let paint = Paint { tokens, label };
    let shown = display_name(label);
    let mut style = Map::new();
    chrome::add(&mut style, &paint);
    style.insert("players".into(), chrome::players(&paint));
    style.insert("syntax".into(), syntax::rules(&paint));
    json!({ "name": shown, "appearance": "dark", "style": style })
}

/// The name Zed lists a luxe theme under.
///
/// Zed keeps every theme in one flat list by name and drops the family's, so a bare `nord` or
/// `github` would sit among, or be lost behind, themes a person already has. luxe's own theme is
/// plainly `luxe`; the rest carry it as a prefix.
pub fn display_name(registry_name: &str) -> String {
    match registry_name {
        "luxe" => "luxe".to_string(),
        other => format!("luxe {other}"),
    }
}

/// The tokens of the theme being written, and a way to read one as the hex Zed takes.
pub(super) struct Paint<'a> {
    tokens: &'a HashMap<String, ColorValue>,
    label: &'a str,
}

impl Paint<'_> {
    /// `#rrggbb` for `token`.
    ///
    /// Panics on a token that isn't RGB: every token this maps is RGB in luxe's own themes, and a
    /// theme this wasn't written for would otherwise be given an invented color.
    pub(super) fn hex(&self, token: &str) -> String {
        match self.tokens.get(token) {
            Some(ColorValue::Rgb(red, green, blue)) => format!("#{red:02x}{green:02x}{blue:02x}"),
            _ => panic!("{}.{token} is not an RGB color", self.label),
        }
    }

    /// The hexes of `first` and `second`, the one further from the background first.
    pub(super) fn by_strength(&self, first: &str, second: &str) -> (String, String) {
        let background = self.rgb("background");
        let away = |token: &str| distance(self.rgb(token), background);
        let (a, b) = (self.hex(first), self.hex(second));
        match away(first) >= away(second) {
            true => (a, b),
            false => (b, a),
        }
    }

    fn rgb(&self, token: &str) -> [u8; 3] {
        let hex = self.hex(token);
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex digits");
        [byte(1), byte(3), byte(5)]
    }

    /// `token` with `alpha` (0 to 255) as `#rrggbbaa`.
    pub(super) fn hex_alpha(&self, token: &str, alpha: u8) -> String {
        format!("{}{alpha:02x}", self.hex(token))
    }
}

/// How far apart two colors are in lightness: the difference of their relative luminance, which is
/// what a reader sees of a faint line against its background.
fn distance(a: [u8; 3], b: [u8; 3]) -> f32 {
    (luminance(a) - luminance(b)).abs()
}

fn luminance(color: [u8; 3]) -> f32 {
    let linear = |raw: u8| {
        let value = f32::from(raw) / 255.0;
        match value <= 0.04045 {
            true => value / 12.92,
            false => ((value + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

#[cfg(test)]
mod tests;
