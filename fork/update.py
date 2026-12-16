"""Apple silicon launcher and background updater for StephenSHorton/codex."""

from __future__ import annotations

import datetime
import fcntl
import hashlib
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path


def installation_root(script, home):
    # An installed copy stays beside its existing packages and updater state,
    # including installations created before the directory was renamed.
    share = home / ".local/share"
    return script.parent if script.parent.parent == share else share / "codex-fork"


ROOT = installation_root(Path(__file__).resolve(), Path.home())
FORK = "git@github.com:StephenSHorton/codex.git"
UPSTREAM = "https://github.com/openai/codex.git"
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


def footer(root, state):
    tmp = root / "update-state.new"
    tmp.write_text(state + "\n")
    tmp.replace(root / "update-state")


def prune(root, *, include_legacy=False):
    """Retire only complete fork packages. Defer if open files are unknown."""
    active = (root / "current").resolve(strict=True)
    if active.parent != root.resolve() or not (active / "bin/codex").is_file():
        return
    previous = root / "previous"
    if previous.is_symlink() and previous.resolve().parent == root.resolve():
        previous.unlink()
    candidates = []
    for path in root.iterdir():
        if not re.fullmatch("[0-9a-f]{40}", path.name) or path.is_symlink():
            continue
        if path.resolve() == active or not (path / "bin/codex").is_file():
            continue
        if not include_legacy and not (path / ".fork-managed").is_file():
            continue
        try:
            manifest = json.loads((path / "codex-package.json").read_text())
        except (OSError, ValueError):
            continue
        if isinstance(manifest, dict) and manifest.get("entrypoint") == "bin/codex":
            candidates.append(path)
    if not candidates:
        return
    # One snapshot for all candidates. Include mapped executables and helpers.
    opened = subprocess.run(
        ["/usr/sbin/lsof", "-nP", "-u", str(os.getuid()), "-Fn"],
        capture_output=True,
        text=True,
        errors="replace",
        timeout=30,
        check=True,
    ).stdout
    if not any(line.startswith("n/") for line in opened.splitlines()):
        return
    for path in candidates:
        if str(path.resolve()) + "/" in opened:
            continue
        if path.resolve() != (root / "current").resolve(strict=True):
            shutil.rmtree(path)


def release_key(version):
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.([\d.]+))?", version)
    if not match or match[5] and not all(match[5].split(".")):
        return None
    return (
        *map(int, match.groups()[:3]),
        ("alpha", "beta", "rc", None).index(match[4]),
        *map(int, match[5].split(".") if match[5] else []),
    )


def next_version(repo, upstream, tip, current):
    # A release commit lives off main. Read just its commit object separately
    # so a shallow tag fetch can never truncate the updater's main history.
    base = re.split(r"[.+]fork\.", current)[0]
    floor = release_key(base)
    if not floor:
        return current
    try:
        refs = git(repo, "ls-remote", "--tags", upstream, "refs/tags/rust-v*")
        tags = dict(line.split()[::-1] for line in refs.splitlines())
        candidates = []
        for ref, oid in tags.items():
            version = ref.removeprefix("refs/tags/rust-v")
            key = release_key(version)
            if key and key > floor:
                candidates.append((key, version, tags.get(ref + "^{}", oid)))
        for _, version, oid in sorted(candidates, reverse=True):
            if ancestor(repo, oid, tip):
                eligible = True
            else:
                with tempfile.TemporaryDirectory() as temp:
                    git(temp, "init", "--bare", "-q")
                    git(
                        temp,
                        "fetch",
                        "--quiet",
                        "--no-tags",
                        "--depth=1",
                        "--filter=tree:0",
                        upstream,
                        oid,
                    )
                    raw = git(temp, "cat-file", "commit", oid)
                headers, _, message = raw.partition("\n\n")
                parents = re.findall(r"^parent ([a-f0-9]+)$", headers, re.MULTILINE)
                eligible = (
                    len(parents) == 1
                    and message.split("\n")[0] == f"Release {version}"
                    and ancestor(repo, parents[0], tip)
                )
            if eligible:
                return version + (".fork.1" if "-" in version else "+fork.1")
    except (OSError, subprocess.CalledProcessError) as error:
        print(
            f"Version lookup failed ({type(error).__name__}), continuing main with {current}",
            flush=True,
        )
    return current


def ancestor(repo, oid, tip):
    return (
        subprocess.run(
            ["git", "merge-base", "--is-ancestor", oid, tip],
            check=False,
            cwd=repo,
            stderr=subprocess.DEVNULL,
        ).returncode
        == 0
    )


def update_workspace(repo, upstream, tip):
    rust = repo / "codex-rs"
    cargo = rust / "Cargo.toml"
    if not cargo.exists():
        return False
    manifest = cargo.read_text()
    current = tomllib.loads(manifest)["workspace"]["package"]["version"]
    version = next_version(repo, upstream, tip, current)
    lock = rust / "Cargo.lock"
    original = lock.read_text()
    chunks = original.split("[[package]]")
    for i, chunk in enumerate(chunks[1:], 1):
        package = tomllib.loads(chunk)
        if "source" not in package and package["version"] in (current, "0.0.0"):
            chunks[i] = chunk.replace(
                f'version = "{package["version"]}"', f'version = "{version}"', 1
            )
    if version != current:
        before, section = manifest.split("[workspace.package]", 1)
        updated = (
            before
            + "[workspace.package]"
            + section.replace(f'version = "{current}"', f'version = "{version}"', 1)
        )
        if tomllib.loads(updated)["workspace"]["package"]["version"] != version:
            raise RuntimeError("Workspace version could not be updated")
        cargo.write_text(updated)
    if original != "[[package]]".join(chunks):
        lock.write_text("[[package]]".join(chunks))
    if version != current or original != "[[package]]".join(chunks):
        git(repo, "add", "codex-rs/Cargo.lock", "codex-rs/Cargo.toml")
        return True
    return False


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
    merging = git(repo, "merge-base", base, tip) != tip
    try:
        if merging:
            git(repo, "merge", "--no-commit", "--no-ff", tip)
        changed = update_workspace(repo, upstream, tip)
        if merging or changed:
            message = (
                f"Merge openai/codex main at {tip[:12]}"
                if merging
                else "Advance fork version for current upstream main"
            )
            git(repo, "commit", "-m", message)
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
    manifest = repo / "codex-rs/Cargo.toml"
    if manifest.exists():
        expected = tomllib.loads(manifest.read_text())["workspace"]["package"][
            "version"
        ]
        if version != f"codex-cli {expected}":
            raise RuntimeError(f"Packaged version {version} differs from {expected}")
    print(version, flush=True)
    for script in ("examples/terminal-plugin/smoke.py", "fork/turn_smoke.py"):
        run(sys.executable, "-B", script, cwd=repo, env=env)


def packaged_rg(root):
    installed = root / "current/codex-path/rg"
    if installed.is_file() and os.access(installed, os.X_OK):
        return installed
    system = shutil.which("rg")
    if not system:
        raise RuntimeError("Install ripgrep before building the first package")
    return Path(system).resolve()


def prepare_file_limit():
    # Interactive launches can inherit macOS's 256 descriptor soft limit.
    # Only the build worker and its children need more descriptors.
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    target = 4096 if hard == resource.RLIM_INFINITY else min(4096, hard)
    if soft != resource.RLIM_INFINITY and soft < target:
        resource.setrlimit(resource.RLIMIT_NOFILE, (target, hard))


def build(repo, root, sha):
    prepare_file_limit()
    rust = repo / "codex-rs"
    env = v8_env(repo, root / "v8")
    # Use only this dedicated checkout's Cargo outputs. Local edits stay separate.
    env["CARGO_TARGET_DIR"] = str(root / "update-target")
    cargo = ["cargo"]
    vendor = root / "v8-source.toml"
    if (
        vendor.exists()
        and (root / "v8-revision").read_text().strip()
        in (rust / "Cargo.toml").read_text()
    ):
        cargo += ["--config", str(vendor)]
    flags = ["--locked", "--profile", "dev-small", "-j", "4"]
    publish_status(root, f"Compiling CLI {sha[:12]}")
    run(*cargo, "build", *flags, "-p", "codex-cli", "--bin", "codex", cwd=rust, env=env)
    publish_status(root, f"Compiling supporting binaries {sha[:12]}")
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
    publish_status(root, f"Building and running focused tests {sha[:12]}")
    run(
        *cargo,
        "test",
        *flags,
        "-p",
        "codex-tui",
        "--lib",
        "--",
        "status_surface::tests",
        "fork_update::",
        "slash_command::tests",
        "external_writer",
        "read_only_resume",
        "terminal_plugin_input_tests",
        "terminal_plugin_badge_click",
        "terminal_plugin_notice",
        "plugin_notice",
        "chatwidget::terminal_plugin::tests",
        "footer_selection_defers_warning",
        cwd=rust,
        env=env,
    )
    out = Path(env["CARGO_TARGET_DIR"]) / "dev-small"
    publish_status(root, f"Packaging and testing terminal behavior {sha[:12]}")
    return package_build(repo, root, sha, out)


def package_build(repo, root, sha, out):
    env = dict(os.environ, CODEX_REPO_ROOT=str(repo))
    package = root / sha
    with tempfile.TemporaryDirectory(dir=root) as d:
        staged = Path(d) / "package"
        run(
            sys.executable,
            repo / "scripts/build_codex_package.py",
            "--target",
            TARGET,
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
            packaged_rg(root),
            cwd=repo,
            env=env,
        )
        verify(repo, staged)
        (staged / ".fork-managed").touch()
        if not package.exists():
            staged.rename(package)
        else:
            verify(repo, package)
    return package


def update(root=ROOT, fork=FORK, upstream=UPSTREAM, builder=build, *, background=False):
    root.mkdir(parents=True, exist_ok=True)
    with (root / "update.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return
        try:
            if (root / "current/bin/codex").is_file():
                try:
                    prune(root, include_legacy=(root / "prune-legacy").is_file())
                except (OSError, subprocess.SubprocessError) as exc:
                    print(f"Cleanup deferred: {exc}", flush=True)
            publish_status(root, "Checking fork and upstream main")
            active = root / "current"
            try:
                repo, base, tip, sha = prepare(root, fork, upstream)
            except subprocess.CalledProcessError as exc:
                if (
                    not background
                    or "fetch" not in exc.cmd
                    or not (active / "bin/codex").is_file()
                ):
                    raise
                footer(root, f"ready {active.resolve().name}")
                publish_status(root, "Could not fetch updates. Retrying on next launch")
                return
            if active.resolve().name == sha and (active / "bin/codex").is_file():
                footer(root, f"ready {sha}")
                publish_status(root, f"Current {sha[:12]} includes upstream {tip[:12]}")
                return
            publish_status(
                root, f"Building and testing {sha[:12]} with upstream {tip[:12]}"
            )
            footer(root, f"building {sha}")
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
            link = root / "current.new"
            link.unlink(missing_ok=True)
            link.symlink_to(package)
            link.replace(active)
            footer(root, f"ready {sha}")
            publish_status(root, f"Ready {sha[:12]} with upstream {tip[:12]}")
        except Exception as exc:
            footer(root, "failed")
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
                    "/opt/homebrew/bin",
                    "/usr/bin",
                    "/bin",
                    "/usr/sbin",
                    "/sbin",
                ]
            )
            env.update(
                GIT_TERMINAL_PROMPT="0",
                GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=15",
            )
            with (ROOT / "update.log").open("a") as out:
                subprocess.Popen(
                    [sys.executable, "-I", str(Path(__file__).resolve()), "auto"],
                    cwd=ROOT,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=out,
                    stderr=out,
                    start_new_session=True,
                )
        except OSError:
            try:
                footer(ROOT, "failed")
            except OSError:
                pass
    os.execv(binary, [str(binary), *args])


if __name__ == "__main__":
    if sys.argv[1:] in (["update"], ["auto"]):
        update(background=sys.argv[1] == "auto")
    elif sys.argv[1:] == ["status"]:
        print("Active", (ROOT / "current").resolve().name)
        if (ROOT / "update-status").exists():
            print((ROOT / "update-status").read_text(), end="")
    elif sys.argv[1:2] == ["launch"]:
        launch(sys.argv[2:])
    else:
        sys.exit("Use launch, update or status")
