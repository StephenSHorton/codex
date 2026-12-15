# Hearth for Codex CLI

## Terminal extensions

The native host accepts one enabled, installed terminal extension per local CLI process. Restart after changing plugins. The Hearth distribution lives in the Hearth repository under `apps/helper/plugin/hearth-codex`. Follow its `docs/codex.md` for installation and removal.

Alongside the plugin manifest, supply `.codex-plugin/terminal.json` with version 1, a lowercase command, description, title, mark, emptyLabel, counterLabel, server, renderer, poll, pollArgs and renderTool. Both server names must belong to the plugin. The host calls poll periodically and sends the returned JSON rows to renderTool as poll. On open, it includes the selected section, recent events and a queries object keyed by each requested tool. Return JSON in a text content block with badge (name and count), subtitle and rows. An action supplies label, tool and args. The host confirms actions and restricts them to the plugin service. The renderer can also handle command arguments. Use a read-only poll and renderer. Only install trusted plugins, since local plugins can run programs as your user.

## Build the host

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

Install Hearth with the optional `--wake` flag for notifications. Keep your usual fields in `/statusline`. The right edge shows the gate with your Hearth accent, session name, waiting count and lead roles as space permits. The number next to the gate counts pending messages. A rising waiting count adds an arrow until you open the panel. The count refreshes every minute without starting a model turn.

Click the badge or type `/hearth` to view messages, waiting items and cards. Select a row to inspect it. Changes require confirmation and remain subject to Hearth permissions. Esc returns to the draft. Home and Talk open the hosted app.

## Local resumes and client version

Use `/restart` in an idle local conversation to reopen it in the same terminal. The installed fork picks up the build already selected by the updater. It does not wait for an update or replay your startup prompt. An empty unsaved session starts fresh. Finish active work and save or clear pending drafts first. Remote, read-only and ephemeral sessions stay open.

Local interactive sessions run the embedded server so exiting the terminal releases the conversation. The stock daemon normally keeps an idle conversation for a minute after its last client disconnects. The fork checks once a second while the locked root conversation is displayed, including after that minute. It follows the normal resume path while the same locked view is still displayed. The original writer keeps control until it releases the lock. You can also press R to retry or F to fork.

The updater follows OpenAI main on every check, including commits after the latest release. It uses the newest eligible Rust tag (including alphas) to label the build when the tag or the base of its release commit is in upstream main. A new tag can trigger a version update even when main has not moved. If tag discovery fails, main keeps updating with the existing version. Codex uses the numeric version when fetching the model catalog. The updater verifies the packaged version before switching builds. Use `codex-fork status` for the exact commits.

## Background updates on Stephen’s Mac

The installed launcher runs the current package immediately. Interactive starts also run a detached check in `~/.local/share/hearth-codex/updater-checkout`. Concurrent checks share one lock. The updater merges OpenAI main into StephenSHorton/codex main, builds the CLI and both companions, runs focused TUI tests, packages the CLI and tests the status provider and a synthetic wake. It pushes a normal merge only after verification and switches the current link for the next launch. The previous package remains available. The working checkout is independent.

Run `codex-fork status` to see the active commit and last check, or `codex-fork update` to run a check in the foreground. Background output goes to `~/.local/share/hearth-codex/update.log`. Conflicts, offline checks and failed builds leave the current package in place. This setup needs GitHub push access to the fork, Apple silicon, Rust, Python 3, Bun and the built helper in `~/projects/hearth-wake`. The launcher uses a copy of `hearth/update.py` under the package directory. Refresh that copy when changing updater logic. Run its local Git tests with `cd hearth && python3 -B -m unittest test_update`.


If you previously selected the plugin and want the built-in fields again, remove only `status_line_provider` from `[tui]` and restart the CLI. You can use either layout with the native badge.

## Optional text layout

The installed Hearth plugin also supplies a left-hand status line. Keep your existing fields or add these settings to the corresponding tables.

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

Install the plugin with `--wake` and restart the terminal session. Ask Codex to call Hearth status. Leave the terminal open.

The helper uses the stock queue to start a turn in a loaded thread. An automatic turn may consume model usage. Incoming text is fetched through the inbox tool. An already queued turn can still run after a pause. Closed terminals stay closed.

The matching macOS helper checks the installed fork's process over a separate local socket. A one-use receipt matches a personal session and a newly admitted turn from the composer. The helper limits typed permission to calls from that turn. Startup prompts, automatic wakes, steering and replay cannot establish it. A confirmed panel action is limited to the displayed tool and arguments. The helper recognizes the current and previous installed packages. Use the app if the local proof is unavailable.

Use `/hearth waiting` or `/hearth cards` to filter the panel, `/hearth name NAME` to rename the Hearth session, `/hearth reconnect` to retry status, `/hearth carry-on` to list stops, and `/hearth fire` to open the local watch view. Live plan steps sync to Hearth. Completed wake turns report delivery IDs and available token usage.

### Remaining Hearth parity checks

The personal terminal integration covers the footer, panel, wake delivery,
typed-input receipts and plan activity. Keep the broader Claude comparison
open for role-specific handoffs, whiteboard events, command evidence and live
manual intervention. Compare usage reporting with each provider's actual
data. Claude subscription windows are provider-specific.

## Reproduce the local test

Use Python 3 on macOS, Bun, Codex CLI and a sibling Hearth checkout with dependencies installed and its shared package built. From the Codex checkout run

```sh
(cd ../hearth/apps/helper && bun run build && cd plugin/hearth-codex && bun test tests)
python3 hearth/smoke.py ../hearth
python3 hearth/turn_smoke.py
# Point PATH at the native fork binary for the isolated restart test on macOS.
PATH="$PWD/codex-rs/target/dev-small:$PATH" python3 hearth/restart_smoke.py
# Include a writer that takes longer than a minute to release the thread.
python3 hearth/smoke.py ../hearth --long-handoff
```

The test installs the plugin in a temporary home and starts the real CLI in a pseudo-terminal. A loopback scripted model calls Hearth status. A local socket fixture uses the Hearth session and wake implementations with simulated server replies. After the first turn finishes, a single synthetic mention should trigger a second turn in the same thread. The test checks the message arrived as tool output, the fixture recorded a read and the footer displays the matching thread ID. It needs no personal account, live tasks or cloud model.
