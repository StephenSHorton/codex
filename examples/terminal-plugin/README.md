# Orbit terminal plugin

Orbit is a read-only satellite simulator for the fork's terminal extension host. The example is a local marketplace containing one installable plugin in `plugins/orbit`. It needs only Python 3 on PATH. No account or service is required for the simulation.

## Try it

From the repository root, with the fork's native `codex` on PATH, run

```sh
codex plugin marketplace add "$PWD/examples/terminal-plugin"
codex plugin add orbit@terminal-examples
codex
```

Use a separate profile directory (`CODEX_HOME`) if another plugin already supplies a terminal view. The host displays one terminal plugin at a time. The footer should show **Atlas · 3 satellites**. Enter `/orbit passes` to open the dashboard. The plugin's `fleet` tool supplies the count, `passes` supplies the dashboard rows, and `render` formats the results. Calling `signals` returns a simulated incoming transmission and refreshes the badge.

For the optional thread status line, merge these keys into the corresponding sections in that profile's `config.toml` and restart.

```toml
[features]
tui_extensions_statusline = true

[tui]
status_line_provider = { server = "orbit", tool = "telemetry" }
```

To remove Orbit, restore any previous status line settings, run `codex plugin remove orbit@terminal-examples` and restart.

## Isolated integration check

Run from the repository root on macOS, with a built native CLI.

```sh
PATH="$PWD/codex-rs/target/dev-small:$PATH" python3 -I examples/terminal-plugin/smoke.py
```

The script uses a temporary home, a private pseudo-terminal, and a scripted Responses server on loopback. It installs a copy of Orbit, checks MCP results, the badge, status line and dashboard, queues a fixed notice to the same thread, verifies conversation handoff while a writer lock is held, and checks removal. Add `--long-handoff` to hold the lock for 65 seconds.

The smoke test adds a Unix socket and `probe.py` to the temporary copy only. It checks that the socket tickets reach MCP metadata, that only direct input receives a typed-turn ticket, and that the queued notification receives a separate completion event. The simulated peer grants no permissions. The installed example never schedules work on its own.
