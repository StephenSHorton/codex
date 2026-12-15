# Hearth for Codex CLI

## Native footer in this fork

Build the CLI and its companions from the checkout on Apple silicon. Use the sandboxed V8 artifacts pinned in this checkout for the code mode host.

```sh
set -eu
cd codex-rs
mkdir -p target/hearth-v8
(
  cd target/hearth-v8
  grep 'aarch64-apple-darwin' ../../../third_party/v8/rusty_v8_152_2_0.sha256 > checksums
  while read -r digest file; do
    curl -fsSL -o "$file" "https://github.com/openai/codex/releases/download/rusty-v8-v152.2.0/$file"
  done < checksums
  shasum -a 256 -c checksums
)
export RUSTY_V8_ARCHIVE="$PWD/target/hearth-v8/librusty_v8_ptrcomp_sandbox_release_aarch64-apple-darwin.a.gz"
export RUSTY_V8_SRC_BINDING_PATH="$PWD/target/hearth-v8/src_binding_ptrcomp_sandbox_release_aarch64-apple-darwin.rs"
cargo build --locked --profile dev-small -p codex-cli --bin codex
cargo build --locked --profile dev-small -p codex-code-mode-host -p codex-exec-server-cli --bin codex-code-mode-host --bin codex-exec-server
CODEX_REPO_ROOT="$(dirname "$PWD")" python3 ../scripts/build_codex_package.py \
  --package-dir "$PWD/target/hearth-package" --strip none \
  --entrypoint-bin "$PWD/target/dev-small/codex" \
  --code-mode-host-bin "$PWD/target/dev-small/codex-code-mode-host" \
  --exec-server-bin "$PWD/target/dev-small/codex-exec-server" \
  --rg-bin "$(command -v rg)"
export PATH="$PWD/target/hearth-package/bin:$PATH"
codex --version
```

Configure the personal Hearth server as described below. Keep your usual fields selected in `/statusline`. When the local `hearth` MCP server reports ready, the fork shows ⛩ Hearth at the right edge of the status line. Narrow terminals show just the gate. In terminals with mouse support, click the gate or label to open a menu for Home and Talk on app.hearth.cards. Press Esc to return to the draft. The badge indicates MCP startup succeeded. It does not verify sign-in, unread counts or notification delivery.

If you previously selected the plugin and want the built-in fields again, remove only `status_line_provider` from `[tui]` and restart the CLI. You can use either layout with the native badge.

## Optional text layout plugin

The plugin works on stock Codex CLI 0.177.4 with Bun. It supplies custom text on the left. The right-hand badge requires the fork.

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
