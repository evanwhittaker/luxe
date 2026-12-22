//! Env vars — expands the `${VAR}` and `$env:VAR` markers config values carry.
//!
//! MCP server `env` and `headers` and provider keys in `models.json` name luxe's environment this
//! way, so a secret stays out of the file that names it.

/// Expands `${VAR}` and `$env:VAR` from the environment, left to right, whichever marker comes
/// first; what a variable held is never read again. An unset variable becomes empty, with a
/// warning naming it, so a half-configured header degrades rather than sending the literal.
pub fn expand_env(input: &str) -> String {
    expand(input, false)
}

/// [`expand_env`], and a bare `$NAME` as well — left as written when unset, since a key may hold
/// a `$` of its own. What `models.json` values take.
pub fn expand_env_with_bare(input: &str) -> String {
    expand(input, true)
}

fn expand(input: &str, bare: bool) -> String {
    let name_end = |text: &str| {
        text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len())
    };
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let marker = &rest[at..];
        let (name, skip, keep_unset) = if let Some(body) = marker.strip_prefix("${") {
            match body.find('}') {
                Some(end) => (&body[..end], end + 3, false),
                None => ("", 0, true),
            }
        } else if let Some(body) = marker.strip_prefix("$env:") {
            let end = name_end(body);
            (&body[..end], end + 5, false)
        } else if bare && marker[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            let end = name_end(&marker[1..]);
            (&marker[1..=end], end + 1, true)
        } else {
            ("", 0, true)
        };
        if skip == 0 {
            out.push('$');
            rest = &marker[1..];
            continue;
        }
        match std::env::var(name) {
            Ok(value) => out.push_str(&value),
            Err(_) if keep_unset => out.push_str(&marker[..skip]),
            Err(_) => tracing::warn!(
                variable = name,
                "a configured variable is not set; it expands to nothing"
            ),
        }
        rest = &marker[skip..];
    }
    out.push_str(rest);
    out
}
