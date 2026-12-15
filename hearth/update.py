"""Apple silicon launcher and background updater for StephenSHorton/codex."""

from __future__ import annotations

import datetime
import fcntl
import hashlib
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path.home() / ".local/share/hearth-codex"
FORK = "git@github.com:StephenSHorton/codex.git"
UPSTREAM = "https://github.com/openai/codex.git"
HELPER = Path.home() / "projects/hearth-wake"
TARGET = "aarch64-apple-darwin"


def run(*args, cwd, env=None, capture=False):
    return subprocess.run(
        args,
        cwd=cwd,
        check=True,
        text=True,
        env=env,
        stdout=subprocess.PIPE if capture else None,
    ).stdout


def git(repo, *args):
    return run("git", "-C", repo, *args, cwd=repo, capture=True).strip()


def publish_status(root, text):
    path = root / "update-status"
    tmp = path.with_suffix(".new")
    tmp.write_text(f"{datetime.datetime.now().astimezone().isoformat()} {text}\n")
    tmp.replace(path)
    print(text, flush=True)


def prepare(root, fork, upstream):
    repo = root / "updater-checkout"
    if not repo.exists():
        run("git", "init", "-q", repo, cwd=root)
    if git(repo, "rev-parse", "--show-toplevel") != str(repo.resolve()):
        raise RuntimeError("Not the updater checkout")
    if git(repo, "status", "--porcelain"):
        raise RuntimeError("Updater checkout has edits. See update.log")
    for name, remote in [("fork", fork), ("upstream", upstream)]:
        dest = f"refs/remotes/{name}/main"
        depth = (
            []
            if git(repo, "branch", "-r", "--list", name + "/main")
            else ["--depth=512"]
        )
        git(repo, "fetch", "--no-tags", *depth, remote, "refs/heads/main:" + dest)
    base = git(repo, "rev-parse", "fork/main")
    tip = git(repo, "rev-parse", "upstream/main")
    git(repo, "switch", "--detach", base)
    if git(repo, "merge-base", base, tip) != tip:
        try:
            git(repo, "merge", "--no-commit", "--no-ff", tip)
            # Upstream's new workspace crates inherit our prerelease version.
            # Keep registry dependencies pinned and let cargo --locked validate.
            lock = repo / "codex-rs/Cargo.lock"
            if lock.exists():
                manifest = tomllib.loads(lock.with_name("Cargo.toml").read_text())
                version = manifest["workspace"]["package"]["version"]
                chunks = lock.read_text().split("[[package]]")
                for i, chunk in enumerate(chunks[1:], 1):
                    if 'version = "0.0.0"' in chunk and "source" not in tomllib.loads(
                        chunk
                    ):
                        chunks[i] = chunk.replace(
                            'version = "0.0.0"', f'version = "{version}"', 1
                        )
                lock.write_text("[[package]]".join(chunks))
                git(repo, "add", "codex-rs/Cargo.lock")
            git(repo, "commit", "-m", f"Merge openai/codex main at {tip[:12]}")
        except Exception:
            if (repo / ".git/MERGE_HEAD").exists():
                git(repo, "merge", "--abort")
            raise
    return repo, base, tip, git(repo, "rev-parse", "HEAD")


def v8_env(repo, cache):
    cargo = (repo / "codex-rs/Cargo.toml").read_text()
    version = re.search(r'^v8 = "=(\d+\.\d+\.\d+)"', cargo, re.MULTILINE)[1]
    sums = repo / ("third_party/v8/rusty_v8_" + version.replace(".", "_") + ".sha256")
    assets = {
        line.split()[1]: line.split()[0]
        for line in sums.read_text().splitlines()
        if line.strip()
    }
    profile = "ptrcomp_sandbox_release_" + TARGET
    env = dict(os.environ, CODEX_REPO_ROOT=str(repo), RUST_MIN_STACK="8388608")
    cache.mkdir(parents=True, exist_ok=True)
    for key, name in [
        ("RUSTY_V8_ARCHIVE", f"librusty_v8_{profile}.a.gz"),
        ("RUSTY_V8_SRC_BINDING_PATH", f"src_binding_{profile}.rs"),
    ]:
        path = cache / (version + "-" + name)
        if (
            not path.exists()
            or hashlib.sha256(path.read_bytes()).hexdigest() != assets[name]
        ):
            url = f"https://github.com/openai/codex/releases/download/rusty-v8-v{version}/{name}"
            run(
                "curl",
                "-fsSL",
                "--retry",
                "2",
                "--max-time",
                "300",
                "-o",
                path,
                url,
                cwd=cache,
            )
        if hashlib.sha256(path.read_bytes()).hexdigest() != assets[name]:
            raise RuntimeError(f"V8 checksum mismatch for {name}")
        if key == "RUSTY_V8_ARCHIVE":
            env["RUSTY_V8_ARCHIVE_SHA256"] = assets[name]
        env[key] = str(path)
    return env


def verify(repo, package):
    env = dict(os.environ, PATH=str(package / "bin") + os.pathsep + os.environ["PATH"])
    version = run(
        package / "bin/codex", "--version", cwd=repo, env=env, capture=True
    ).strip()
    if not re.fullmatch(r"codex-cli (?!0\.0\.0\b)\d+\.\d+\.\d+[-+.\w]*", version):
        raise RuntimeError(f"Invalid Codex client version: {version}")
    print(version, flush=True)
    run("bun", "test", "tests", cwd=HELPER / "apps/helper/plugin/hearth-codex", env=env)
    run(sys.executable, "hearth/smoke.py", HELPER, cwd=repo, env=env)
    run(sys.executable, "hearth/guard_smoke.py", cwd=repo, env=env)


def build(repo, root, sha):
    rust = repo / "codex-rs"
    env = v8_env(repo, root / "v8")
    # Use only this dedicated checkout's Cargo outputs. Local edits stay separate.
    env["HEARTH_TEST_CHECKOUT"] = str(HELPER)
    env["CARGO_TARGET_DIR"] = str(root / "update-target")
    cargo = ["cargo"]
    vendor = root / "v8-source.toml"
    if (
        vendor.exists()
        and (root / "v8-revision").read_text().strip()
        in (rust / "Cargo.toml").read_text()
    ):
        cargo += ["--config", str(vendor)]
    flags = ["--locked", "--profile", "dev-small", "-j", "8"]
    run(*cargo, "build", *flags, "-p", "codex-cli", "--bin", "codex", cwd=rust, env=env)
    run(
        *cargo,
        "build",
        *flags,
        "-p",
        "codex-code-mode-host",
        "-p",
        "codex-exec-server-cli",
        "--bin",
        "codex-code-mode-host",
        "--bin",
        "codex-exec-server",
        cwd=rust,
        env=env,
    )
    run(
        *cargo,
        "test",
        *flags,
        "-p",
        "codex-tui",
        "--lib",
        "--",
        "status_surface::tests",
        "slash_command::tests",
        "external_writer",
        "read_only_resume",
        "terminal_plugin_input_tests",
        "terminal_plugin_badge_click",
        "chatwidget::terminal_plugin::tests",
        "footer_selection_defers_warning",
        cwd=rust,
        env=env,
    )
    out = Path(env["CARGO_TARGET_DIR"]) / "dev-small"
    package = root / sha
    with tempfile.TemporaryDirectory(dir=root) as d:
        staged = Path(d) / "package"
        run(
            sys.executable,
            repo / "scripts/build_codex_package.py",
            "--package-dir",
            staged,
            "--strip",
            "none",
            "--entrypoint-bin",
            out / "codex",
            "--code-mode-host-bin",
            out / "codex-code-mode-host",
            "--exec-server-bin",
            out / "codex-exec-server",
            "--rg-bin",
            root / "current/codex-path/rg",
            cwd=repo,
            env=env,
        )
        verify(repo, staged)
        if not package.exists():
            staged.rename(package)
        else:
            verify(repo, package)
    return package


def update(root=ROOT, fork=FORK, upstream=UPSTREAM, builder=build):
    with (root / "update.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return
        try:
            publish_status(root, "Checking fork and upstream main")
            repo, base, tip, sha = prepare(root, fork, upstream)
            active = root / "current"
            if active.resolve().name == sha and (active / "bin/codex").is_file():
                publish_status(root, f"Current {sha[:12]} includes upstream {tip[:12]}")
                return
            publish_status(
                root, f"Building and testing {sha[:12]} with upstream {tip[:12]}"
            )
            package = builder(repo, root, sha)
            if not os.access(package / "bin/codex", os.X_OK):
                raise RuntimeError("Candidate package has no executable")
            if git(repo, "rev-parse", "HEAD") != sha or git(
                repo, "status", "--porcelain"
            ):
                raise RuntimeError("Build changed source checkout")
            if git(repo, "ls-remote", fork, "refs/heads/main").split()[0] != base:
                raise RuntimeError(
                    "Fork moved during verification. Retry on next launch"
                )
            if sha != base:
                git(repo, "push", fork, sha + ":refs/heads/main")
            if git(repo, "ls-remote", fork, "refs/heads/main").split()[0] != sha:
                raise RuntimeError("Remote main changed. Keeping previous build")
            for name, target in [("previous", active.resolve()), ("current", package)]:
                link = root / (name + ".new")
                link.unlink(missing_ok=True)
                link.symlink_to(target)
                link.replace(root / name)
            publish_status(root, f"Ready {sha[:12]} with upstream {tip[:12]}")
        except Exception as exc:
            publish_status(
                root,
                f"Update failed, keeping working build. See update.log. {type(exc).__name__}",
            )
            raise


def launch(args):
    # Resolve before scheduling work: this launch always uses one complete package.
    binary = (ROOT / "current/bin/codex").resolve()
    if sys.stdin.isatty() and not (
        args
        and args[0]
        in {
            "app-server",
            "queue",
            "exec",
            "mcp",
            "plugin",
            "features",
            "--version",
            "--help",
            "-V",
            "-h",
        }
    ):
        try:
            env = {
                k: v
                for k, v in os.environ.items()
                if k
                in {
                    "HOME",
                    "USER",
                    "LOGNAME",
                    "PATH",
                    "SHELL",
                    "TMPDIR",
                    "SSH_AUTH_SOCK",
                    "LANG",
                    "LC_ALL",
                }
            }
            env["PATH"] = os.pathsep.join(
                [
                    str(Path.home() / ".cargo/bin"),
                    str(Path.home() / ".bun/bin"),
                    "/opt/homebrew/bin",
                    "/usr/bin",
                    "/bin",
                    "/usr/sbin",
                    "/sbin",
                ]
            )
            status = ROOT / "update-status"
            if status.exists() and "Update failed" in status.read_text():
                print(
                    "Last Codex update failed. See ~/.local/share/hearth-codex/update.log",
                    file=sys.stderr,
                )
            env.update(
                GIT_TERMINAL_PROMPT="0",
                GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=15",
            )
            with (ROOT / "update.log").open("a") as out:
                subprocess.Popen(
                    [sys.executable, "-I", str(Path(__file__).resolve()), "update"],
                    cwd=ROOT,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=out,
                    stderr=out,
                    start_new_session=True,
                )
        except OSError as e:
            print(f"Codex update unavailable: {e}", file=sys.stderr)
    os.execv(binary, [str(binary), *args])


if __name__ == "__main__":
    if sys.argv[1:] == ["update"]:
        update()
    elif sys.argv[1:] == ["status"]:
        print("Active", (ROOT / "current").resolve().name)
        if (ROOT / "update-status").exists():
            print((ROOT / "update-status").read_text(), end="")
    elif sys.argv[1:2] == ["launch"]:
        launch(sys.argv[2:])
    else:
        sys.exit("Use launch, update or status")
