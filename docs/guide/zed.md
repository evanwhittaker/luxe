---
title: "luxe in Zed"
summary: "Add luxe to Zed's agent panel, open a thread with it from a key, and make the panel look like luxe."
order: 9
group: "Extend"
---

Zed can host luxe in its agent panel. Zed starts `luxe --acp`, and the two talk over the Agent
Client Protocol. You get Zed's panel and luxe's agent behind it: the same tools, models, sessions
and permissions as in the terminal.

## Add luxe to Zed

Open Zed's settings (`zed: open settings file`) and add luxe under `agent_servers`:

```jsonc title="~/.config/zed/settings.json"
{
  "agent_servers": {
    "luxe": {
      "type": "custom",
      "command": "luxe",
      "args": ["--acp"],
    },
  },
}
```

The name `luxe` is yours to choose. It's what the panel lists, and what a key binding refers to.
`command` is a path. A full one, such as `/home/you/.local/bin/luxe`, always works. If a bare
`luxe` doesn't start, run `which luxe` in a terminal and use what it prints.

luxe needs a model before it can answer. Sign in once in a terminal with `luxe auth login`, or see
[Models and providers](providers.md). Zed can run that for you too: luxe offers it as a sign-in
method, which Zed opens in a terminal.

luxe works in the folder Zed opens the thread in. One luxe serves one project, so a thread in a
folder from another project, such as a second folder in the same Zed window, gets its own luxe,
started in that project with the same settings. Its sessions, history and permissions are that
project's, and it stops when Zed does.

To start every thread in `plan` mode, or with a model or thinking level of your choice, set
`default_config_options` on this entry. [Mode, model and thinking](cli.md#mode-model-and-thinking)
has the ids.

## Start a thread

Open the agent panel and click **+** in its toolbar. The menu lists the agents Zed knows, and luxe
is one of them. Pick it, and the new thread is luxe's.

To skip the menu, bind a key to `agent::NewExternalAgentThread` with the name you gave luxe. Open
the keymap (`zed: open keymap file`) and add:

```jsonc title="~/.config/zed/keymap.json"
[
  {
    "bindings": {
      "ctrl-alt-l": ["agent::NewExternalAgentThread", { "agent": "luxe" }],
    },
  },
]
```

Pick a key you aren't already using. The `agent` value must match the name under
`agent_servers`. Zed rejects `{}`, so the argument can't be left out.

## What works

These work in the panel today.

- **Edits Zed can review.** When Zed offers file access, `read`, `edit` and `write` go through
  Zed's buffers, so a change shows as a diff you accept or reject, and unsaved text is what luxe
  reads.
- **Cards.** Each tool call is a card titled the way the terminal's are, with its output fenced so
  Zed highlights it, and a link to the file it touched.
- **Permissions.** When luxe would ask before a tool runs, the question appears in the panel, with
  allow once, allow for this session, and reject. The rules are luxe's own; see
  [Security](security.md).
- **The plan.** The agent's checklist shows as Zed's plan and stays current.
- **Context and cost.** The context meter and what the session has spent are luxe's own numbers.
- **Mode, model and thinking.** Zed's pickers set them, as `/model` does in the terminal.
- **Commands.** `/compact`, `/context`, `/cost` and `/new`.
- **History.** Zed's history lists the project's luxe sessions, replays one when you open it, and
  can pick one up again. See [History](cli.md#history).
- **Cancel.** Stopping a turn in Zed stops luxe's work.
- **MCP servers.** The servers in Zed's `context_servers` reach luxe's `mcp` tool beside the ones in
  luxe's own config. See [MCP servers](mcp.md#from-your-editor).

Each is described in [In an editor with `--acp`](cli.md#in-an-editor-with---acp).

## What doesn't yet

- **luxe's own screens.** Guided Review, the dashboard, the dock and the rest of the terminal
  interface aren't in the panel. Guided Review and the GitHub view open as tasks in a Zed terminal;
  see below. The rest, run luxe in a Zed terminal.
- **An icon.** Zed draws an icon only for agents from its registry, not for ones you add by hand.
  luxe shows as text.
- **Card layout and the message box.** Zed draws these, and the protocol gives an agent no say
  over them. Colors and fonts you can change; see below.

## luxe's own screens, as tasks

Guided Review and the GitHub view read your repository, not a conversation, so a second luxe in a
Zed terminal can show them while the panel's thread runs. Two commands open each one straight
away, and leave when you close it:

- `luxe review` opens [Guided Review](guided-review.md) on your uncommitted changes, or says there
  are none to review. Give it `base <ref>`, `commit <oid>` or `pr <number or URL>` to review
  something else.
- `luxe github` opens [the GitHub view](github.md#browse-github).

Zed runs commands like these as tasks. Open `zed: open tasks`, and add one for each:

```jsonc title="~/.config/zed/tasks.json"
[
  {
    "label": "luxe: review",
    "command": "luxe",
    "args": ["review"],
    "reveal_target": "center",
    "use_new_terminal": true,
  },
  {
    "label": "luxe: github",
    "command": "luxe",
    "args": ["github"],
    "reveal_target": "center",
    "use_new_terminal": true,
  },
]
```

`reveal_target` says where the terminal goes: `center` is the editor area, which gives a full-screen
view room, and `dock` is the terminal panel. Zed runs a task in a login shell, so `luxe` is found
the way it is in your terminal; if it isn't, use the full path from `which luxe` as `command`.

Run one from the task picker (`task: spawn`), or bind a key to each by its label:

```jsonc title="~/.config/zed/keymap.json"
[
  {
    "context": "Workspace",
    "bindings": {
      "ctrl-alt-r": ["task::Spawn", { "task_name": "luxe: review" }],
      "ctrl-alt-g": ["task::Spawn", { "task_name": "luxe: github" }],
    },
  },
]
```

`task_name` must match a label exactly. In Zed's source the argument has three forms and the last
takes no required key, so a misspelled key opens the task picker instead of failing. A binding
that opens the picker when you wanted a task is the sign of a typo.

Closing the view with `esc` ends the task and luxe with it. Choosing something in it, such as
reviewing a pull request from the GitHub view, or sending comments to the agent from a review,
hands you to that instead, and luxe stays open for it. If a review can't be built, because
the branch or commit you named doesn't exist, luxe stays open and prints why, so you see the
reason instead of a terminal that vanished. To review a different source, write another task with
those words in `args`.

The GitHub task has been run from a key in Zed 1.33: the view opens in the editor area, and `esc`
ends the task. The review task hasn't been run in a live Zed yet. Both commands and views were run
in a terminal, and the entries above are checked against Zed's task schema and luxe's own arguments
each time luxe's tests run.

## The theme

The `editors/zed` folder in luxe's repository is a Zed extension with luxe's themes: one called
`luxe`, and one for each of luxe's other themes, named `luxe <name>`, such as `luxe catppuccin`.
All are dark. They are generated from the same theme files the terminal uses, so the colors match.

To try it, get luxe's repository, then in Zed run `zed: install dev extension` and choose the
`editors/zed` folder. Zed's docs ask for Rust installed with `rustup` when you develop an
extension, so have it ready if the install fails. Then pick a theme with `theme selector: toggle`,
or set it:

```jsonc title="~/.config/zed/settings.json"
{
  "theme": "luxe",
}
```

This hasn't been tried in a running Zed yet, so treat it as untested.

## Fonts

luxe's terminal screens use your terminal's font, so there's no luxe font to copy. Set Zed's two
agent fonts to the one your terminal uses and the panel reads the same:

```jsonc title="~/.config/zed/settings.json"
{
  // luxe's replies
  "agent_ui_font_family": "JetBrains Mono",
  "agent_ui_font_size": 14,
  // your message, and code
  "agent_buffer_font_family": "JetBrains Mono",
  "agent_buffer_font_size": 14,
}
```

If you keep another theme but want a few panel colors from luxe, use `theme_overrides`. It's keyed
by the theme's name, and takes the same style keys as a theme file:

```jsonc title="~/.config/zed/settings.json"
{
  "theme_overrides": {
    "One Dark": {
      "editor.background": "#12100e",
      "text": "#e4dfd6",
    },
  },
}
```

Those are the `luxe` theme's editor background and text colors. `One Dark` is Zed's default dark
theme; use the name of the one you keep. The extension above covers the rest.
