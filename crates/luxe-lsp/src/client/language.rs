//! Languages — which `languageId` a file is opened under, by its extension and a few known names.

/// The LSP `languageId` for the document at `uri`: a known comment-allowing JSON file, or else
/// whatever its extension says.
pub(super) fn language_id_for_uri(uri: &str) -> Option<&'static str> {
    if is_jsonc_file(uri) {
        return Some("jsonc");
    }
    uri.rsplit('.')
        .next()
        .filter(|extension| !extension.contains('/'))
        .and_then(language_id_for_extension)
}

/// Whether `uri` names a `.json` file that its tools read with comments allowed.
///
/// The same names Zed and VS Code treat as JSONC. Sent as `json`, the server reports every
/// comment in them as an error, so a model editing a Zed keymap reads a page of false problems.
fn is_jsonc_file(uri: &str) -> bool {
    let Some((folder, name)) = uri.rsplit_once('/') else { return false };
    if !name.ends_with(".json") {
        return false;
    }
    let parent = folder.rsplit('/').next().unwrap_or("");
    let zed_config = matches!(parent, "zed" | "Zed")
        && matches!(name, "settings.json" | "keymap.json" | "tasks.json" | "debug.json");
    zed_config
        || parent == ".zed"
        || folder.contains("/.vscode")
        || name.starts_with("tsconfig")
        || name.starts_with("jsconfig")
        || matches!(name, "devcontainer.json" | ".devcontainer.json" | "pyrightconfig.json")
}

/// The LSP `languageId` for a document, by extension.
///
/// These are the identifiers the specification enumerates, not free-form names: `typescriptreact`
/// for `.tsx`, `c` and `cpp` as separate languages, `csharp` rather than `cs`. A server is entitled
/// to reject or mishandle one it does not know, and the wrong one is worse than a missing one
/// because it asserts something false about the file.
fn language_id_for_extension(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "py" | "pyi" => "python",
        "go" => "go",
        "c" => "c",
        "cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" => "cpp",
        "h" => "c",
        "java" => "java",
        "rb" => "ruby",
        "php" => "php",
        "cs" => "csharp",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" | "sc" => "scala",
        "lua" => "lua",
        "zig" => "zig",
        "sh" | "bash" => "shellscript",
        "json" => "json",
        "jsonc" => "jsonc",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "html" => "html",
        "css" => "css",
        _ => return None,
    })
}
