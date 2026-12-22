---
title: "Command line"
summary: "Every luxe command and flag."
order: 2
group: "Reference"
---

`luxe` with no command opens the interface. `luxe --help`, and `--help` after any command, prints
the same reference. `luxe --version` prints the version.

## Starting a session

| Flag | Does |
| --- | --- |
| `-c`, `--continue` | Resume the most recent session in this project |
| `--resume <id>` | Resume a session by ID; see `luxe sessions list` |
| `--from-pr <number>` | Resume the session that worked on a pull request |
| `--issue <number>` | Start on a GitHub issue, in a worktree of its own |
| `--pr <number>` | Check out a pull request in a worktree and start a session there |
| `--worktree [<branch>]` | Work in a worktree of its own, on a new or named branch |
| `--plan` | Start in [plan mode](agent.md#plan-then-build): read, ask, and write only the plan |

See [Git and GitHub](github.md) and [Sessions and context](sessions.md).

## Model

| Flag | Does |
| --- | --- |
| `--model <id>` | The model, as an ID or `provider/id`, which also picks the provider |
| `--provider <id>` | The provider |
| `--thinking <level>` | `off`, `minimal`, `low`, `medium`, `high`, `xhigh` or `ultra`. An unknown level is ignored with a warning. |
| `--api-key <key>` | The key, or `$VAR`, or `!command`. A key typed here is visible to other users of the machine, so prefer the other two. |
| `--base-url <url>` | The endpoint, including its version, such as `/v1` |

These win over the environment and your config for this run only. See
[Models and providers](providers.md).

## Permissions and tools

| Flag | Does |
| --- | --- |
| `--permission-mode <mode>` | `default`, `strict`, `read-only` or `yolo` |
| `--read-only` | The same as `--permission-mode read-only` |
| `--yolo` | Allow everything, with the guardrails off |
| `--auto-approve` | Start with every prompt approved. Interface, `--rpc` and `--acp` only. |
| `--on-ask <allow\|deny>` | What a prompt becomes with nobody to answer: `allow` by default. Headless and loop only. |
| `--trust-project` | Let a project's hooks, permission rules and servers apply |
| `--no-tool <name>` | Turn a tool off for this run |
| `--with-tool <name>` | Turn on a tool your config turned off |

An unknown `--permission-mode` stops the run with an error. It never falls back to a
more permissive mode.

See [Security and permissions](security.md) and [Tools](tools.md).

## Without the interface

| Flag | Does |
| --- | --- |
| `--headless` | Run one prompt and exit |
| `-p`, `--prompt <text>` | The prompt, for `--headless` |
| `--format <text\|json>` | `text` streams the reply to stdout and tool activity to stderr. `json` writes one event per line, with token usage. |
| `--rpc` | Speak the [RPC protocol](rpc.md) on stdin and stdout |
| `--acp` | Speak the Agent Client Protocol on stdin and stdout, so an editor such as Zed can host luxe in its agent panel; see [luxe in Zed](zed.md) |
| `--github-writes` | Let an `--rpc` client publish to GitHub: comments, reviews, thread answers, and opening, merging or restacking pull requests. Refused under `--read-only`. |

```bash
luxe --headless -p "list the TODO comments in src/" --format text
```

A headless run needs `-p` and a model: `--model`, `LUXE_MODEL`, your last choice or `default_model`
in `models.json`. It refuses to start without either. It exits with status 1 when the turn fails or luxe stops before the turn ends, so a
script can tell a failure from an answer without reading the output.

### In an editor with `--acp`

To set luxe up in Zed, see [luxe in Zed](zed.md). This section is what the editor shows.

When the editor says it can read and write files (Zed does), luxe works through it. `read` returns
the text in the editor's buffer, unsaved changes included. `edit` and `write` go to the buffer, so
the editor can review the change like any other edit, and each card carries the diff. The
editor formats on save by its own settings, so luxe doesn't format those files again. It still
checks them for problems.

A file the editor can't open, such as one outside its project, is read and written on disk as
usual. An editor that doesn't offer file access gets the disk for everything.

The MCP servers the editor sends with a session join the ones in luxe's config, behind the same
`mcp` tool. See [MCP servers](mcp.md#from-your-editor).

#### What the editor shows

- **Cards** are titled the way the terminal's are: the tool, then what it was about, as in
  `read  src/main.rs`. A `bash` command that the card already shows in full isn't repeated in the
  title.
- **Output** is fenced so the editor highlights it: `sh` for `bash` and `test`, `diff` for a patch
  such as `git diff`, and the file's language for a `read`.
  A `bash` command written over several lines, or given a description, shows as its own block
  above its output.
- **A running `bash` or `test`** shows the end of its output in the card, up to twice a second. When it ends,
  the card shows its result. Other front-ends don't get these updates.
- **The context meter and the session's cost** come from luxe's own figures. The cost is left out
  when the model has no published price, rather than shown as zero.
- **The checklist** from the `todo` tool shows as the editor's plan, kept current as items start
  and finish. It appears once the checklist has items, and clears when it's emptied.
- **Errors and notices** read as they do in the terminal: `[error] …` and the plain message.

#### Permissions and cancel

When luxe would ask before a tool runs, the editor asks instead, with three choices: **Allow
once**, **Allow for this session** and **Reject**. The terminal's "always, and remember it" isn't
offered, because it writes luxe's permissions file; use the terminal for that. A dismissed or
unreadable answer counts as a reject. The rules about what asks are luxe's own; see
[Security](security.md).

Stopping a turn in the editor cancels it in luxe, as Esc does in the terminal.

#### History

The editor's history lists this project's luxe sessions, newest first, 50 to a page. A session
is titled by its first message, and one nobody said anything in is left out. Opening one from
the history replays the conversation: your messages, the replies and reasoning, and each tool
call as a finished card (one the session ended in the middle of shows as failed). The editor can
also reopen a session without the replay, and close one, which stops what it is doing and ends
its engine.

A session another luxe has open can't be opened here. The editor shows why, in the words
`--resume` uses, and the session opens once the other luxe closes it. A session already open in
the same editor is refused too, including the one `/new` moved a thread on to.

The history is the project's: an editor opened on a folder inside the project sees the same list
as one opened on its root. `/new` starts a luxe session the editor's thread doesn't know by name,
so it shows in the history under its own entry.

#### Commands

Typing `/` in the editor lists four commands, and they answer in the thread as they do in the
terminal:

- `/compact` summarizes the conversation now. Words after it say what the summary should keep.
- `/context` shows what is filling the context window.
- `/cost` shows what the session has spent. A plan's reset times are as last reported.
- `/new` starts a fresh luxe session, as in the terminal. The editor keeps the old messages on
  screen, so the thread says that what is above is kept but no longer in context. The session you
  left can be resumed.

A command is a prompt that is only the command. With a file or selection attached, or in the
middle of a sentence, it goes to the model. Any other `/` text, such as `/review` or a path like
`/etc/hosts`, goes to the model as typed.

#### Mode, model and thinking

The editor's pickers show three choices: the mode (`build` or `plan`), the model, and the thinking
level. The model list is the one `/model` shows, and the thinking list holds only the levels the
current model honors, so it changes when the model does. Picking one in the editor does what the
same pick does in the terminal. Something that changes from luxe's side, such as plan mode
finishing or a terminal joined to the session, updates the pickers too.

An option or value luxe doesn't have is refused with a message listing what it does have.

To start every session somewhere else, set the choices on luxe's entry in Zed's settings. Name them
with `default_config_options`, using the ids `mode`, `model` (as `provider/model`) and
`thought_level`:

```jsonc title="~/.config/zed/settings.json"
{
  "agent_servers": {
    "luxe": {
      "type": "custom",
      "command": "luxe",
      "args": ["--acp"],
      "default_config_options": { "mode": "plan", "thought_level": "high" },
    },
  },
}
```

Zed's `default_mode` setting has no effect on luxe. Zed only applies it when an agent offers modes
and no other options, and luxe offers both so that the mode shows next to the model. Use
`default_config_options` for the mode instead.

## Commands

| Command | Does |
| --- | --- |
| `luxe auth login [provider]` | Sign in. `--method api-key` or `subscription` when a provider has both, `--stdin` to read a key from a pipe, `--api-key <key>` to store one given here, `--no-verify` to skip checking it. |
| `luxe auth list` | Every provider and how it is configured |
| `luxe auth status [provider]` | A credential's type, where it came from, and when it expires |
| `luxe auth logout <provider>` | Remove a stored credential |
| `luxe models list` | Models you can use. `--provider <id>` filters, `--configured` lists only the models `models.json` or `auth.json` names. |
| `luxe models show <provider/id>` | What luxe knows about a model, and where each value came from. A bare ID uses the active provider. |
| `luxe models refresh` | Refresh the model catalog. `--force` even if it is fresh. |
| `luxe sessions list` | Sessions in this project, newest first |
| `luxe join [id]` | Join a session another luxe is running, speaking the [RPC protocol](rpc.md#join-a-running-session) on stdin and stdout. The id can be its start, or the luxe's process id; without one, it joins the session running in this folder. |
| `luxe join --list` | Sessions running on this machine that can be joined |
| `luxe review [source]` | Open straight on [Guided Review](guided-review.md), and quit when you close it. Sending comments to the agent leaves the review without closing it, so luxe stays open. `source` is what `/diff` takes: `base <ref>`, `commit <oid>` or `pr <number or URL>`. Without one, it reviews the uncommitted work. |
| `luxe github` | Open straight on the [GitHub view](github.md#browse-github), and quit when you close it. Choosing a row's action, such as reviewing a pull request, hands you on, so luxe stays open. |
| `luxe remote` | Serve this machine's sessions to your own phone or tablet. Listens on this machine only, for Tailscale Serve to carry to your devices, and lets in this machine's tailnet owner from a paired device. |
| `luxe remote --port <n>` | The port it listens on (default 4519) |
| `luxe remote --allow <login>` | Also let this tailnet login in, as Tailscale names it (`alex@github`). Repeatable. |
| `luxe remote setup` | Check Tailscale, offer to publish the bridge on your tailnet with Tailscale Serve, offer to run it at login as a user service, then show a QR code to pair a device. Each step that changes something outside luxe asks first. |
| `luxe remote pair` | Show a QR code and link that pair one phone or tablet. They work once, within ten minutes. |
| `luxe remote devices` | The paired devices |
| `luxe remote devices revoke <id>` | Unpair a device. Its open sessions close within a few seconds. |
| `luxe remote service remove` | Stop the bridge's user service and stop it starting at login |
| `luxe mcp list` | Configured MCP servers |
| `luxe mcp add --id <id> --name <name>` | Add a server to the project's `.luxe/mcp.json`, with `--command "<program> <args>"` or `--url <url>`. It counts as a [project's server](mcp.md#servers-a-project-brings). |
| `luxe mcp remove --id <id>` | Remove a server from the project's `.luxe/mcp.json` |
| `luxe mcp tools` | Every server's tools |
| `luxe mcp login --id <id>` | Sign in to a server, in a browser |
| `luxe loop start` | Start or continue an [autonomous run](loop.md). `--max-turns`, `--compact-percent`, `--pause-percent`, `--quiet`. |
| `luxe loop status` | The run's iteration, phase and cost |
| `luxe loop pause`, `luxe loop resume`, `luxe loop stop` | Pause, clear a pause, or stop the run |
| `luxe loop phase` | The current phase. `--set <n>` changes it. |
| `luxe loop fresh` | Reset the run's turn count; see [Autonomous runs](loop.md#start-a-run) |
| `luxe docs [page]` | Read this guide, offline and for the installed version. `--search <words>` finds lines across every page. |
| `luxe doctor` | Check which tools, language servers and debug adapters work |
| `luxe update` | Update luxe with the command for however it was installed; see [Updates](configuration.md#updates). `--check` only reports. |
| `luxe init` | Set up a theme, the icons (installing a Nerd Font if you ask), a provider, the tools and the start screen, and write them to `~/.config/luxe/config.json`. `--defaults` skips the questions, `--force` starts from an empty file; see [Editing](configuration.md#editing). |
| `luxe wire <log>` | Summarize a `LUXE_WIRE_LOG` capture; see [Troubleshooting](troubleshooting.md#see-what-is-sent-to-the-model). `--tools` breaks the tool schemas' size down per tool. |

Every command also takes the model and permission flags above.
