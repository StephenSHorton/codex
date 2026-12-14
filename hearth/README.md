# Hearth for Codex CLI

Tested on macOS with Codex CLI 0.177.4 and Bun. This local marketplace uses the experimental Codex status line provider. No Rust build is required.

## Install the footer

Run from the Codex checkout with Bun on PATH.

```sh
codex plugin marketplace add "$PWD/hearth"
codex plugin add hearth-status@hearth-local
```

Merge these keys into the existing tables in your Codex config, keeping a single copy of each table.

```toml
[features]
tui_extensions_statusline = true

[tui]
status_line_provider = { server = "hearth-status", tool = "hearth_statusline" }
```

Restart Codex. The default order is name, folder, model, effort and state. To change the order or show the short thread ID, try the following from a terminal.

```sh
HEARTH_STATUS_FIELDS=folder,model,state,id codex
```

The footer uses local Codex fields. It does not connect to a Hearth account or show unread counts. Remove the provider setting and restore your previous status line settings to switch back.

## Enable personal notifications separately

Use a Hearth build with personal Codex notifications for both the helper and its MCP server. Check that `hearth lead install codex --wake` is available. Follow `docs/codex.md` there. The command `hearth lead install codex --wake` prints a replacement entry for the personal Hearth server. Avoid registering duplicate copies. Restart the terminal session and ask Codex to call Hearth status. Leave the terminal open.

The helper uses the stock queue to start a turn in a loaded thread. An automatic turn may consume model usage. Incoming text is fetched through the inbox tool. An already queued turn can still run after a pause. There is no Claude typed-turn verification or automatic restart of closed sessions.

## Reproduce the local test

Use Python 3 on macOS, Bun, Codex CLI and a sibling Hearth checkout with dependencies installed and its shared package built. From the Codex checkout run

```sh
bun test hearth/server.test.ts
python3 hearth/smoke.py ../hearth
```

The test installs the plugin in a temporary home and starts the real CLI in a pseudo-terminal. A loopback scripted model calls Hearth status. A local socket fixture uses the Hearth session and wake implementations with simulated server replies. After the first turn finishes, a single synthetic mention should trigger a second turn in the same thread. The test checks the message arrived as tool output, the fixture recorded a read and the footer displays the matching thread ID. It needs no personal account, live tasks or cloud model.
