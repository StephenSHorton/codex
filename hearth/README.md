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

With Completion Guard configured, the interactive fork runs its own embedded server. The stock daemon normally keeps an idle conversation for a minute after its last client disconnects. The fork checks once a second while the locked root conversation is displayed, including after that minute. It follows the normal resume path while the same locked view is still displayed. The original writer keeps control until it releases the lock. You can also press R to retry or F to fork.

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
data. Claude subscription windows are provider-specific. A successful
Completion Guard trial does not establish those behaviors.

## Reproduce the local test

Use Python 3 on macOS, Bun, Codex CLI and a sibling Hearth checkout with dependencies installed and its shared package built. From the Codex checkout run

```sh
(cd ../hearth/apps/helper && bun run build && cd plugin/hearth-codex && bun test tests)
python3 hearth/smoke.py ../hearth
# Include a writer that takes longer than a minute to release the thread.
python3 hearth/smoke.py ../hearth --long-handoff
```

The test installs the plugin in a temporary home and starts the real CLI in a pseudo-terminal. A loopback scripted model calls Hearth status. A local socket fixture uses the Hearth session and wake implementations with simulated server replies. After the first turn finishes, a single synthetic mention should trigger a second turn in the same thread. The test checks the message arrived as tool output, the fixture recorded a read and the footer displays the matching thread ID. It needs no personal account, live tasks or cloud model.

## Completion Guard v1

The personal launcher uses the fork's embedded app-server for local interactive
sessions when `$CODEX_HOME/completion-guard.toml` exists. This keeps checks in
the process that handles the turn and supports the live terminal controls.
An explicit remote connection, the cloud UI and existing stock daemon sessions
keep their own server. Local `codex exec` uses the same worker guard. Plan
mode, schema-constrained output and internal or delegated agents are excluded.

```toml
mode = "standard"
thorough_reviews = 4
thorough_continuations = 4
# An optional nonempty guidance string replaces the built-in worker guidance.
```

Open `/objective` for the thread report. Choose `/objective off`,
`/objective standard` or `/objective thorough` to change modes. Standard allows
two review calls and two continuations per objective. Thorough clamps each
configured limit to 3–12. Changes do not replenish prior spending. Remove the
file to restore stock server selection on the next launch.

Corrections such as “Actually, skip the install” amend the current request.
“Pause”, “Cancel” and “New task” explicitly change scope. An ordinary status
question, plan request or Hearth notification cannot revive earlier work.
Use “Resume” with the name of the intended task when several are unfinished.
Intent and command classification use English heuristics. For difficult cases,
inspect the report and correct the scope before relying on automatic recovery.

### Review, usage and limits

The worker holds the proposed final before publishing assistant events. Progress
messages still stream. A clear relevant failure can go straight back to the
worker. The independent reviewer gets a fresh request to the same model and
service tier, with no tools, action permissions or nested reviews. It sees
original requests in order, the proposed answer, up to 24 recent call summaries,
and bounded current source files mentioned in the requests and tool commands.
Use workspace-relative paths to identify the reference and implementation.
The reader excludes hidden paths, links, common sensitive names and files
outside the workspace. Standard allows 32 KB of snapshots and thorough 96 KB,
up to 16 KB per file. A parity, migration or coverage verdict needs a
reference citation. Large repositories, remote references and arbitrary shell
scripts can need explicit inspection by the worker. Effect checks recognize
common operations and normalized command repeats. They cannot guarantee
exactly-once execution for arbitrary wrappers or equivalent commands.

The activity line announces calls. `/objective` reports thread totals for
reviews, findings, recoveries, no-progress stops, added milliseconds and
provider-reported reviewer input and output tokens. Unknown counts are
separate. These are additional to worker usage. Actual charges depend on the
account, service tier, caching and provider. No dollar estimate is assumed.
Review timeout is 75 seconds in standard and 180 in thorough. Missing, invalid
or exhausted reviews leave completion unverified.

Rollout checkpoints store IDs, classifications, command fingerprints and
counters. Requests and excerpts are reconstructed from existing session records.
Ephemeral runs use memory. Deleting the rollout removes the checkpoint.
No separate evidence or analytics database is required.

### Regression gates

Run `python3 hearth/guard_smoke.py` with the candidate package first on PATH.
It uses temporary data, real local commands and a scripted loopback Responses
peer. The worker starts with ASCII only. The reviewer compares the reference
and discovers Unicode. The worker fixes the file and runs `cmp`. The first
answer must appear in neither JSON events nor session history. Two synthetic
review calls report 200 input and 40 output tokens combined and have no paid
model usage. Further cases cover recovery, budgets, decisions about resuming,
a compacted rollout, cancellation, failures, off mode and duplicate effects.
The updater runs this and the interactive Hearth smoke before publication or
activation. The latter tests distinct untyped identities for a recovery and
a subsequent Hearth wake in the same terminal.
