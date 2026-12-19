# Orbit terminal plugin

Orbit is a read-only satellite simulator for the fork's terminal extension host. The example is a local marketplace containing one installable plugin in `plugins/orbit`. It needs only Python 3 on PATH. No account or service is required for the simulation.

## Try it

From the repository root, with the fork's native `codex` on PATH, run

```sh
codex plugin marketplace add "$PWD/examples/terminal-plugin"
codex plugin add orbit@terminal-examples
codex
```

Orbit can run alongside another terminal plugin. The isolated smoke test installs a second copy with distinct names and exercises both dashboards. The footer should show **Atlas · 3 satellites**. Enter `/orbit passes` to open the dashboard. The plugin's `fleet` tool supplies the count, `passes` supplies the dashboard rows, and `render` formats the results. Calling `signals` returns a simulated incoming transmission and refreshes the badge.

For the optional thread status line, merge these keys into the corresponding sections in that profile's `config.toml` and restart.

```toml
[features]
tui_extensions_statusline = true

[tui]
status_line_provider = { server = "orbit", tool = "telemetry" }
```

To remove Orbit, restore any previous status line settings, run `codex plugin remove orbit@terminal-examples` and restart.

## Inline notices

A plugin's render tool can return an optional `notice` alongside its usual `badge` on both polling and dashboard refreshes. Orbit shows a notice while its simulated fleet is active.

```json
{
  "badge": { "name": "Atlas", "count": 3 },
  "notice": {
    "summary": "Atlas tracking 3 satellites",
    "details": ["Simulated fleet online.", "View the next pass in the dashboard."],
    "action": "View passes"
  }
}
```

Use a short, plain-text summary and supply detail lines for the expanded view. The host takes the mark and title from the terminal manifest and the accent from the badge. The action text labels a shortcut to the plugin's existing dashboard. It cannot specify a command or invoke a model turn. Omit `notice` on the next refresh to clear it.

Click the summary or press F6 to expand or collapse up to three lines of detail. Click the action or use the plugin’s slash command to open its dashboard. When several plugins have notices, click the counter or press Shift+F6 to cycle through them. The card stays above the working status without taking focus or writing to history. A queue change refreshes connected plugins with an `automaticPrefix`. A matching new turn also refreshes the plugin when it starts immediately.

## Chat

Orbit opts into chat rendering in `.codex-plugin/terminal.json`. The `chatLabels` map gives its tools short names and `chatAccent` supplies their color. The `signals` result includes a thread reference and title so you can see which transmission arrived.

For a fixed notification, set `automaticMessage` to the complete queued text, starting with `automaticPrefix`. Orbit uses `automaticLabel` to show **Automatic update** in the conversation. The model still receives the original message and gets guidance to skip routine opening chatter for this turn. A matching notification grants no permissions.

## Isolated integration check

Run from the repository root on macOS, with a built native CLI.

```sh
PATH="$PWD/codex-rs/target/dev-small:$PATH" python3 -I examples/terminal-plugin/smoke.py
```

The script uses a temporary home, a private pseudo-terminal, and a scripted Responses server on loopback. It installs a copy of Orbit, checks MCP results, the inline notice, badge, status line and dashboard, queues a fixed notice to the same thread, verifies conversation handoff while a writer lock is held, and checks removal. Add `--long-handoff` to hold the lock for 65 seconds.

The smoke test adds a Unix socket and `probe.py` to the temporary copy only. It checks that the socket tickets reach MCP metadata, that only direct input receives a typed-turn ticket, and that the queued notification receives a separate completion event. The simulated peer grants no permissions. The installed example never schedules work on its own.
