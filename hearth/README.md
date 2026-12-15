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

Configure the personal Hearth server with wake support as described below. Keep your usual fields in `/statusline`. The right edge shows the gate with your Hearth accent, session name, waiting count and lead roles as space permits. The number next to the gate counts pending messages. A rising waiting count adds an arrow until you open the panel. The count refreshes every minute without starting a model turn.

Click the badge or type `/hearth` to view messages, waiting items and cards. Select a row to inspect it. Changes require confirmation and remain subject to Hearth permissions. Esc returns to the draft. Home and Talk open the hosted app.

## Background updates on Stephen’s Mac

The installed launcher runs the current package immediately. Interactive starts also run a detached check in `~/.local/share/hearth-codex/updater-checkout`. Concurrent checks share one lock. The updater merges OpenAI main into StephenSHorton/codex main, builds the CLI and both companions, runs focused TUI tests, packages the CLI and tests the status provider and a synthetic wake. It pushes a normal merge only after verification and switches the current link for the next launch. The previous package remains available. The working checkout is independent.

Run `codex-fork status` to see the active commit and last check, or `codex-fork update` to run a check in the foreground. Background output goes to `~/.local/share/hearth-codex/update.log`. Conflicts, offline checks and failed builds leave the current package in place. This setup needs GitHub push access to the fork, Apple silicon, Rust, Python 3, Bun and the built helper in `~/projects/hearth-wake`. The launcher uses a copy of `hearth/update.py` under the package directory. Refresh that copy when changing updater logic. Run its local Git tests with `cd hearth && python3 -B -m unittest test_update`.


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

This optional status line provider uses local Codex fields. It does not connect to a Hearth account or show unread counts. Remove the provider setting and restore your previous status line settings to switch back.

## Enable personal notifications separately

Use a Hearth build with personal Codex notifications for both the helper and its MCP server. Check that `hearth lead install codex --wake` is available. Follow `docs/codex.md` there. The command `hearth lead install codex --wake` prints a replacement entry for the personal Hearth server. Avoid registering duplicate copies. Restart the terminal session and ask Codex to call Hearth status. Leave the terminal open.

The helper uses the stock queue to start a turn in a loaded thread. An automatic turn may consume model usage. Incoming text is fetched through the inbox tool. An already queued turn can still run after a pause. Closed terminals stay closed.

The matching macOS helper checks the installed fork's process over a separate local socket. A one-use receipt matches a personal session and a newly admitted turn from the composer. The helper limits typed permission to calls from that turn. Startup prompts, automatic wakes, steering and replay cannot establish it. A confirmed panel action is limited to the displayed tool and arguments. The helper recognizes the current and previous installed packages. Use the app if the local proof is unavailable.

Use `/hearth waiting` or `/hearth cards` to filter the panel, `/hearth name NAME` to rename the Hearth session, `/hearth reconnect` to retry status, `/hearth carry-on` to list stops, and `/hearth fire` to open the local watch view. Live plan steps sync to Hearth. Completed wake turns report delivery IDs and available token usage.

## Reproduce the local test

Use Python 3 on macOS, Bun, Codex CLI and a sibling Hearth checkout with dependencies installed and its shared package built. From the Codex checkout run

```sh
bun test hearth/server.test.ts
python3 hearth/smoke.py ../hearth
```

The test installs the plugin in a temporary home and starts the real CLI in a pseudo-terminal. A loopback scripted model calls Hearth status. A local socket fixture uses the Hearth session and wake implementations with simulated server replies. After the first turn finishes, a single synthetic mention should trigger a second turn in the same thread. The test checks the message arrived as tool output, the fixture recorded a read and the footer displays the matching thread ID. It needs no personal account, live tasks or cloud model.
