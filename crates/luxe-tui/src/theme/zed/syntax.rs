//! Syntax — the colors for Zed's syntax captures, from the terminal's own roles.
//!
//! Zed names the things a tree-sitter grammar finds (`keyword`, `string`, `function`); luxe's code
//! blocks color by [`Role`]. Each capture is given the role it is, and the role says which token
//! colors it, so a keyword is the same violet in the editor and in a luxe code block.

use super::Paint;
use crate::highlight::Role;
use ratatui::style::Modifier;
use serde_json::{json, Map, Value};

/// Zed's captures and the role each is colored as.
const CAPTURES: &[(&str, Role)] = &[
    ("attribute", Role::Tag),
    ("boolean", Role::Constant),
    ("comment", Role::Comment),
    ("comment.doc", Role::Comment),
    ("constant", Role::Constant),
    ("constructor", Role::Type),
    ("embedded", Role::Text),
    ("emphasis", Role::Emphasis),
    ("emphasis.strong", Role::Strong),
    ("enum", Role::Type),
    ("function", Role::Function),
    ("hint", Role::Escape),
    ("keyword", Role::Keyword),
    ("label", Role::Function),
    ("link_text", Role::Link),
    ("link_uri", Role::LinkUrl),
    ("number", Role::Constant),
    ("operator", Role::Punctuation),
    ("predictive", Role::Comment),
    ("preproc", Role::Keyword),
    ("primary", Role::Text),
    ("property", Role::Type),
    ("punctuation", Role::Punctuation),
    ("punctuation.bracket", Role::Punctuation),
    ("punctuation.delimiter", Role::Punctuation),
    ("punctuation.list_marker", Role::ListMarker),
    ("punctuation.special", Role::Punctuation),
    ("string", Role::String),
    ("string.escape", Role::Escape),
    ("string.regex", Role::Escape),
    ("string.special", Role::Escape),
    ("string.special.symbol", Role::Escape),
    ("tag", Role::Tag),
    ("text.literal", Role::Code),
    ("title", Role::Heading),
    ("type", Role::Type),
    ("variable", Role::Text),
    ("variable.special", Role::Constant),
    ("variant", Role::Type),
];

/// The `syntax` object: each capture with its color, and its weight and slant from the role.
pub(super) fn rules(paint: &Paint<'_>) -> Value {
    let mut rules = Map::new();
    for (capture, role) in CAPTURES {
        let (token, modifier) = role.token();
        rules.insert(
            (*capture).into(),
            json!({
                "color": paint.hex(token),
                "font_style": modifier.contains(Modifier::ITALIC).then_some("italic"),
                "font_weight": modifier.contains(Modifier::BOLD).then_some(700),
            }),
        );
    }
    Value::Object(rules)
}
