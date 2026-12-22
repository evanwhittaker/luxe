//! `luxe mcp` — list, add, remove and log in to MCP servers, and list their tools.

use super::super::args::McpCommand;
use crate::output::{out, outln};

/// Run an MCP subcommand against the durable `.luxe/mcp.json` config store.
pub(crate) async fn run_mcp_command(
    cmd: McpCommand,
    settings: &crate::engine_setup::AgentSettings,
) -> anyhow::Result<()> {
    use luxe_core::mcp_client::{McpServerConfig, McpTransport};
    use luxe_core::mcp_config::McpConfigStore;

    let cwd = std::env::current_dir()?;
    let store = McpConfigStore::for_repo(&cwd);

    match cmd {
        McpCommand::List => {
            let servers = McpConfigStore::resolved(&cwd);
            if servers.is_empty() {
                outln!("No MCP servers configured. Add one with `luxe mcp add`.");
                return Ok(());
            }
            outln!("Configured MCP servers ({}):", servers.len());
            for s in &servers {
                let (kind, detail) = match &s.transport {
                    McpTransport::Stdio { command, args, .. } => {
                        ("stdio", format!("{} {}", command, args.join(" ")).trim().to_string())
                    }
                    McpTransport::HttpSse { url } => ("http", url.clone()),
                };
                let state = if s.enabled { "enabled" } else { "disabled" };
                let origin = if s.declared_by_user { "" } else { " not started (project)" };
                outln!("  {} [{}] ({}) {}{} — {}", s.id, s.name, kind, state, origin, detail);
            }
        }
        McpCommand::Add { id, name, command, url } => {
            let transport = match (command, url) {
                (Some(_), Some(_)) => {
                    anyhow::bail!("cannot specify both --command and --url");
                }
                (Some(command), None) => stdio_transport(&command)?,
                (None, Some(url)) => McpTransport::HttpSse { url },
                (None, None) => anyhow::bail!("provide either --command (stdio) or --url (http)"),
            };
            store.add(McpServerConfig {
                id: id.clone(),
                name,
                transport,
                enabled: true,
                ..Default::default()
            })?;
            outln!("Added MCP server '{id}' to {}.", store.path().display());
        }
        McpCommand::Remove { id } => {
            if store.remove(&id)? {
                outln!("Removed MCP server '{id}'.");
            } else {
                outln!("No MCP server '{id}' was configured.");
            }
        }
        McpCommand::Tools => run_mcp_tools(settings).await,
        McpCommand::Login { id } => {
            use luxe_mcp::ServerRegistry;
            let servers = mcp_command_servers(settings);
            let manager = ServerRegistry::new(servers, None);
            let client = manager.oauth_client(&id).ok_or_else(|| {
                anyhow::anyhow!("'{id}' is not an OAuth-configured HTTP MCP server")
            })?;
            // flat on purpose: the chain would print the OS error a second time under `Caused by`
            client.interactive_login().await.map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }

    Ok(())
}

fn mcp_command_servers(
    settings: &crate::engine_setup::AgentSettings,
) -> Vec<luxe_core::mcp_client::McpServerConfig> {
    use crate::engine_setup::{mcp_servers_for_run, note_project_servers, project_servers_allowed};
    let config = luxe_core::config::Config::load(&settings.state_root);
    note_project_servers(project_servers_allowed(
        config.lsp.project_servers.unwrap_or_default(),
        false,
        settings.trust_project,
    ));
    let (servers, refused) = mcp_servers_for_run(&settings.state_root);
    if !refused.is_empty() {
        outln!(
            "Not starting project MCP servers: {}. Use --trust-project, or set lsp.project_servers in your own config.",
            refused.join(", ")
        );
    }
    servers
}

async fn run_mcp_tools(settings: &crate::engine_setup::AgentSettings) {
    let enabled: Vec<_> = mcp_command_servers(settings).into_iter().filter(|s| s.enabled).collect();
    if enabled.is_empty() {
        outln!("No enabled MCP servers. Add one with `luxe mcp add`.");
        return;
    }
    for server in &enabled {
        print_server_tools(server).await;
    }
}

/// Connect to one server, list its tools, and print them (namespaced). Best-effort:
/// connection failures are reported, not fatal.
///
/// Both transports, over the same [`McpConnection`](luxe_core::mcp_client::McpConnection) the
/// engine uses, so a remote server the runtime connects to is listed too. A listing that disagrees
/// with the runtime is worse than no listing: it reads as "this will not work".
pub(crate) async fn print_server_tools(server: &luxe_core::mcp_client::McpServerConfig) {
    let connect =
        tokio::time::timeout(std::time::Duration::from_secs(15), luxe_mcp::connect(server)).await;

    let client = match connect {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            outln!("{}: failed to connect — {e}", server.id);
            return;
        }
        Err(_) => {
            outln!("{}: timed out connecting", server.id);
            return;
        }
    };

    match client.list_tools().await {
        Ok(tools) => out!("{}", server_tools_listing(server, &tools)),
        Err(e) => outln!("{}: failed to list tools — {e}", server.id),
    }
}

/// What `luxe mcp tools` prints for one server: each tool the agent can call, by the name a
/// permission rule matches (`asana/create_task`), and how many `exclude_tools` hides.
///
/// Never a flattened `mcp_asana_create_task`, a name nothing else uses — a rule copied from the
/// listing would never match. Hidden tools are counted rather than listed: the reader chose them,
/// and the listing is for what is left.
fn server_tools_listing(
    server: &luxe_core::mcp_client::McpServerConfig,
    tools: &[luxe_core::mcp_client::McpTool],
) -> String {
    use std::fmt::Write as _;
    let excluded = |name: &str| server.exclude_tools.iter().any(|hidden| hidden == name);
    let callable: Vec<_> = tools.iter().filter(|tool| !excluded(&tool.name)).collect();
    let hidden = match tools.len() - callable.len() {
        0 => String::new(),
        count => format!("; {count} more hidden by exclude_tools"),
    };
    let mut out = match callable.len() {
        0 => format!("{}: (no tools{hidden})\n", server.id),
        1 => format!("{} (1 tool{hidden}):\n", server.id),
        count => format!("{} ({count} tools{hidden}):\n", server.id),
    };
    for tool in callable {
        let _ = writeln!(out, "  {}/{}  —  {}", server.id, tool.name, tool.description);
    }
    out
}

/// A stdio server's transport from `--command`, split the way the platform's shell would, so a
/// quoted argument with a space in it stays one argument.
fn stdio_transport(command: &str) -> anyhow::Result<luxe_core::mcp_client::McpTransport> {
    // A backslash is an escape to a POSIX shell and a path separator on Windows
    let split = if cfg!(windows) { split_quoted(command) } else { shlex::split(command) };
    let mut parts = split
        .ok_or_else(|| anyhow::anyhow!("--command has an unclosed quote: {command}"))?
        .into_iter();
    let program = parts.next().ok_or_else(|| anyhow::anyhow!("--command must not be empty"))?;
    Ok(luxe_core::mcp_client::McpTransport::Stdio {
        command: program,
        args: parts.collect(),
        cwd: None,
        env: Default::default(),
    })
}

/// `command` split on whitespace outside double quotes, the way Windows reads a command line, with
/// every other character as written; `None` for an unclosed quote.
fn split_quoted(command: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);
    for c in command.chars() {
        match (quote, c) {
            (None, '"') => (quote, started) = (Some(c), true),
            (Some(open), c) if c == open => quote = None,
            (None, c) if c.is_whitespace() => {
                if std::mem::take(&mut started) {
                    words.push(std::mem::take(&mut word));
                }
            }
            (_, c) => (word, started) = (word + &c.to_string(), true),
        }
    }
    if started {
        words.push(word);
    }
    quote.is_none().then_some(words)
}

#[cfg(test)]
mod tests {
    use luxe_core::mcp_client::{McpServerConfig, McpTool};

    /// A quoted argument is one argument, the way the shell that typed it meant.
    ///
    /// The break this catches: the command was split on every space, so `--command 'node "my
    /// server.js"'` started `node` with `"my` and `server.js"`.
    #[test]
    fn a_quoted_mcp_command_argument_stays_whole() {
        let transport = super::stdio_transport(r#"node "my server.js" --port 3"#).unwrap();
        let luxe_core::mcp_client::McpTransport::Stdio { command, args, .. } = transport else {
            panic!("a stdio transport")
        };
        assert_eq!(command, "node");
        assert_eq!(args, ["my server.js", "--port", "3"]);
        assert!(super::stdio_transport(r#"node "unclosed"#).is_err());
        assert!(super::stdio_transport("   ").is_err());
    }

    /// On Windows a backslash is a path, not an escape, and quotes still group.
    ///
    /// The break this catches: the POSIX splitter read `C:\tools\server.exe` as `C:toolsserver.exe`.
    #[test]
    fn a_windows_command_keeps_its_backslashes() {
        let split = super::split_quoted(r#"C:\tools\server.exe --root "C:\My Files" "" x"#);
        assert_eq!(split.unwrap(), [r"C:\tools\server.exe", "--root", r"C:\My Files", "", "x"]);
        let apostrophe = super::split_quoted(r"C:\Users\O'Brien\srv.exe --stdio");
        assert_eq!(apostrophe.unwrap(), [r"C:\Users\O'Brien\srv.exe", "--stdio"]);
        assert_eq!(super::split_quoted(r#"a "b"#), None);
    }

    /// On Windows, `--command` goes through the Windows splitter, backslashes and all.
    #[cfg(windows)]
    #[test]
    fn a_windows_mcp_command_keeps_its_path() {
        let transport = super::stdio_transport(r"C:\tools\server.exe --stdio").unwrap();
        let luxe_core::mcp_client::McpTransport::Stdio { command, .. } = transport else {
            panic!("a stdio transport")
        };
        assert_eq!(command, r"C:\tools\server.exe");
    }

    fn tool(name: &str) -> McpTool {
        McpTool {
            server_id: "asana".into(),
            name: name.into(),
            description: format!("does {name}"),
            input_schema: serde_json::Value::Null,
        }
    }

    /// The listing names each tool the way a permission rule matches it, leaves out what
    /// `exclude_tools` hides, and says how many that was.
    #[test]
    fn the_listing_uses_the_names_rules_match_and_counts_what_is_hidden() {
        let server = McpServerConfig {
            id: "asana".into(),
            exclude_tools: vec!["log_widget_event".into()],
            ..Default::default()
        };
        let tools = [tool("get_tasks"), tool("create_tasks"), tool("log_widget_event")];
        assert_eq!(
            super::server_tools_listing(&server, &tools),
            "asana (2 tools; 1 more hidden by exclude_tools):\n  asana/get_tasks  —  does \
             get_tasks\n  asana/create_tasks  —  does create_tasks\n"
        );
        let open = McpServerConfig { id: "asana".into(), ..Default::default() };
        assert_eq!(
            super::server_tools_listing(&open, &tools[..1]),
            "asana (1 tool):\n  asana/get_tasks  —  does get_tasks\n"
        );
        assert_eq!(
            super::server_tools_listing(&server, &tools[2..]),
            "asana: (no tools; 1 more hidden by exclude_tools)\n"
        );
    }
}
