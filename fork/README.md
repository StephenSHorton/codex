# Codex fork for Apple silicon and Windows x64

## Terminal extensions

An enabled plugin can add a footer, dashboard, commands, notifications and a status provider. Several terminal extensions can run together. Each needs a distinct command and its own server names. Built-in commands take precedence. The first registered extension keeps a conflicting name. Each visible badge opens its own panel. Relaunch after enabling or disabling one. See the [standalone example and isolated test](../examples/terminal-plugin/) for a complete implementation. No extension, helper or third-party account is required to build or update Codex.

Alongside the plugin manifest, supply `.codex-plugin/terminal.json` with version 1, a lowercase command, description, title, mark, emptyLabel, counterLabel, server, renderer, poll, pollArgs and renderTool. Both server names must belong to the plugin. The host calls poll periodically and sends the returned JSON rows to renderTool as poll. On open, it includes the selected section, recent events and a queries object keyed by each requested tool. Return JSON in a text content block with badge (name and count), subtitle and rows. An action supplies label, tool and args. The host confirms actions and restricts them to the plugin service. The renderer can also handle command arguments. Use a read-only poll and renderer. Only install trusted plugins, since local plugins can run programs as your user.

Renderers may set `badge.hidden` to true while idle. The slash command stays available. With `terminalContext: true`, render calls include `full` on refresh. Native calls carry `_meta["com.codex/terminal"].kind` set to `view`, `read`, `confirmed` (accepted UI action), or `note` (background). On Unix a directly admitted terminal turn also sends the poll tool `kind: "typed"` and `turn`. The finished tool receives the turn ID on close. Match the ID to model metadata, reject missing or mismatched origins, and never take origin fields from tool arguments. This identifies UI events within the local host. It does not authenticate arbitrary local processes. Socket receipts remain available for plugins that require them.

An optional `usage` tool in the terminal manifest receives the default Codex rate windows over the current thread's existing plugin connection. Set it to an MCP tool name or use `native/usage` for a local receipt-backed action. Each reading includes `observedAt` (Unix seconds), the selected `model`, nullable `plan` and `account`, and `windows` with `key` (primary or secondary), `usedPercent`, nullable `windowMinutes` and nullable `resetsAt` (Unix seconds). Windows can arrive separately and describe shared allowance, not consumption by the selected model. No extra quota request runs. For ChatGPT accounts with an email, the account value is a SHA-256 pseudonym scoped to the plugin service and command, normalized email and displayed workspace. Treat it as personal data. It can change with the workspace name or email. A missing account gives no basis for merging across computers.

The manifest supplies the incoming tool and field, refresh triggers, sections, links and optional watch command. A renderer can return optional badge text in `detail` (older renderers use `lead`). The service owns the meaning of notifications and actions. On Unix, the optional `socket` and `receiptField` enable a short-lived receipt for typed input or confirmed panel actions. Services must validate their peer and bind receipts to the thread and turn. An automatic wake is never proof of typed input.

### Chat and automatic notifications

Opt in per tool with `chatLabels`, a map of tool names to short labels. A more specific `tool.action` key wins for calls with an `action` argument. The local server's labeled calls show the extension title and optional `chatAccent` (#RRGGBB). Expand a call to inspect its original arguments and output. Unlisted tools keep the standard presentation. The chat rows are display only and cannot run actions.

For a labeled `incoming` call, Codex reads the array named by `incomingField` from its JSON text result. Each row can include `from`, `from_kind`, `reason`, `thread`, `thread_title` and `text`. The longest matching phrase in `chatEvents` within the first 512 bytes of text supplies an event label. Use `chatCardUrl` to link a team#number reference to a fixed HTTPS origin with `{team}` and `{number}` in the path. Omit it for ambiguous references across servers.

Set `automaticMessage` to the exact fixed queue message beginning with `automaticPrefix` and provide `automaticLabel` for its compact chat row. This display match never proves who sent a prompt. Only a queue admission for that exact message gets request-local guidance to skip introductory commentary and routine acknowledgments. Steering clears the guidance. No assistant output is filtered. Keep notification bodies in the inbox tool result, outside the queue message.

## Build and check

For a development build, follow the [source build instructions](../docs/install.md) and use this checkout’s pinned Rust toolchain. The updater uses Python 3.11+, Git, curl, Rust, ripgrep and the Apple command-line tools. It verifies the pinned V8 downloads and builds the CLI, code mode host and exec server. The extension fixture uses only Python’s standard library and loopback services.

From the repository root, run the following with a native fork binary on PATH.

```sh
(cd fork && python3 -B -m unittest test_update)
python3 -B examples/terminal-plugin/smoke.py
python3 -B fork/turn_smoke.py
python3 -B fork/ultracode_smoke.py
python3 -B fork/restart_smoke.py
```

Add `--long-handoff` to the example smoke test to keep a writer lock for 65 seconds. All runtime checks use disposable homes.

## Local resumes and client version

Use `/restart` in an idle local conversation to reopen it in the same terminal. The installed fork picks up the build already selected by the updater. It does not wait for an update or replay your startup prompt. An empty unsaved session starts fresh. Finish active work and save or clear pending drafts first. Remote, read-only and ephemeral sessions stay open.

Local interactive sessions run the embedded server so exiting the terminal releases the conversation. The stock daemon normally keeps an idle conversation for a minute after its last client disconnects. The fork checks once a second while the locked root conversation is displayed, including after that minute. It follows the normal resume path while the same locked view is still displayed. The original writer keeps control until it releases the lock. You can also press R to retry or F to fork.

The updater follows OpenAI main on every check, including commits after the latest release. It uses the newest eligible Rust tag (including alphas) to label the build when the tag or the base of its release commit is in upstream main. A new tag can trigger a version update even when main has not moved. If tag discovery fails, main keeps updating with the existing version. Codex uses the numeric version when fetching the model catalog. The updater verifies the packaged version before switching builds. Use `codex-fork status` for the exact commits.

## Background updater

Interactive launches check silently. The footer shows **Building fork update** while a new revision is being built and verified, **Fork updated · /restart** once the selected package changes, or **Fork update failed** if the check fails. On smaller terminals the labels shorten. Current builds show no indicator. Use `codex-fork status` for the selected revision and `codex-fork update` for a foreground check.

Neither platform maintains a rollback link. A failed build leaves the installed command in place. Old packages in use can remain until a later launch. Build caches are reused across updates. The independent upstream installation stays available as `codex-original`.

### Windows

Windows follows `StephenSHorton/codex` main. The native terminal starts `update_windows.py` from `%LOCALAPPDATA%\Programs\CodexFork` with the Python interpreter recorded at compile time. One lock covers fetch, compilation, verification and launcher replacement. The worker uses a separate shallow checkout, a shared Cargo cache at `~/cf-target`, and pinned Windows V8 inputs in `~/cf-v8`. It goes through Hearth's build queue when available. Check `update.log` in the installation directory for failures.

To enable on an existing Windows fork installation, use Python 3.12+, Rust MSVC, Git, CMake and Windows Developer Mode for symbolic links. The installation has a `bin/codex.exe` symlink pointing to a package at `<revision>/bin/codex.exe`, with its own `codex-path/rg.exe`. Copy `fork/update_windows.py` to the installation root, then run `python -I -B "$env:LOCALAPPDATA\Programs\CodexFork\update_windows.py" update`. Put `codex-fork.cmd` from this directory in the installation's `bin`. For changes to the Python worker, refresh its installed copy explicitly.

### macOS

The launcher selects the working package immediately. Interactive starts schedule a detached check under a lock. The updater uses a separate checkout, merges upstream without rewriting history, and verifies the package with the example plugin and ordinary turn tests before pushing to the fork and switching `current`. Existing processes keep their binary. Failed checks leave the previous working build active.

For an existing installation, keep the directory containing `current` and `update.py`. Replace only its copy of `update.py` with [this script](update.py) when the new sources are on the remote fork. Existing launcher paths, settings, plugins and sessions stay in place. The directory must be directly under `~/.local/share`. The updater removes the old `previous` link and checks for open files before retiring inactive managed packages. To also retire pre-upgrade packages, create an empty `prune-legacy` file beside `update.py`. Leave it there for later checks to catch sessions still open during the upgrade.

For a new installation the default directory is `~/.local/share/codex-fork`. The updater requires Git push access to StephenSHorton/codex, a configured Git author, and an SSH setup suitable for background fetches. The first update can publish an upstream merge to the fork. Review the remote constants before using this on another fork. Run these commands only on a fresh installation with no conflicting launchers.

```sh
set -eu
root="$HOME/.local/share/codex-fork"
mkdir -p "$root" "$HOME/.local/bin"
install -m 644 fork/update.py "$root/update.py"
/opt/homebrew/bin/python3 -I "$root/update.py" update
install -m 755 fork/codex "$HOME/.local/bin/codex"
install -m 755 fork/codex-fork "$HOME/.local/bin/codex-fork"
```

Add `~/.local/bin` to PATH. Use `codex-fork update` for a foreground check. Background output goes to `update.log` in the installation directory.
