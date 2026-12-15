"""Windows x64 fork updater. Installed beside bin/, never invoked from PATH by the TUI."""

import contextlib
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import traceback
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REMOTE = "https://github.com/StephenSHorton/codex.git"
TARGET = "x86_64-pc-windows-msvc"
CACHE = Path.home() / "cf-target"
V8 = Path.home() / "cf-v8"
LINK = Path("bin/codex.exe")
SHA = re.compile("[0-9a-f]{40}")
PROGRAMS = {
    "codex-cli": ["codex"],
    "codex-code-mode-host": ["codex-code-mode-host"],
    "codex-exec-server-cli": ["codex-exec-server"],
    "codex-windows-sandbox": ["codex-command-runner", "codex-windows-sandbox-setup"],
}


def run(*args, cwd, env=None, timeout=120, data=None):
    return subprocess.run(
        args,
        cwd=cwd,
        env=env,
        timeout=timeout,
        check=True,
        text=True,
        encoding="utf8",
        errors="replace",
        input=data,
        stdout=subprocess.PIPE,
        stderr=sys.stderr,
        creationflags=subprocess.CREATE_NO_WINDOW,
    ).stdout.strip()


def write(root, name, text):
    tmp = root / (name + ".new")
    tmp.write_text(text + "\n", encoding="utf8")
    tmp.replace(root / name)


def active(root):
    link = root / LINK
    if not link.is_symlink():
        raise RuntimeError("Missing fork launcher link")
    package = link.resolve(strict=True).parent.parent
    if package.parent != root or not re.fullmatch(
        r"[0-9a-f]{7}|[0-9a-f]{40}", package.name
    ):
        raise RuntimeError("Unexpected installation path")
    if package / LINK != link.resolve(strict=True):
        raise RuntimeError("Unexpected entry point")
    return package


def retire(root):
    current = active(root)
    for package in root.iterdir():
        if not SHA.fullmatch(package.name) and package.name != "22654d2":
            continue
        if package == current or package.is_symlink() or package.is_junction():
            continue
        if package.resolve() != package or package.resolve().parent != root:
            continue
        if not (package / ".fork-managed").is_file():
            continue
        try:
            # Windows refuses to delete a mapped executable. Leave all helpers
            # alongside a live session and retry at the next launch.
            (package / LINK).unlink(missing_ok=True)
            shutil.rmtree(package)
        except OSError as exc:
            print("Cleanup deferred", package.name, exc)


def promote(staged, destination):
    # Windows can briefly retain a handle to a just-tested executable.
    for attempt in range(8):
        try:
            staged.rename(destination)
            return
        except PermissionError:
            if attempt == 7 or destination.exists():
                raise
            time.sleep(min(0.1 * 2**attempt, 2))


def select(root, package):
    current = active(root)
    if (
        not SHA.fullmatch(package.name)
        or package.parent != root
        or package.resolve() != package
        or not (package / LINK).is_file()
    ):
        raise ValueError("Invalid candidate")
    link = root / LINK
    tmp = link.with_suffix(".new")
    if tmp.is_symlink():
        tmp.unlink()
    tmp.symlink_to(package / LINK)
    if current.name == "22654d2":
        (current / ".fork-managed").touch()
    tmp.replace(link)


def latest(root):
    sha = run(
        "git",
        "ls-remote",
        "--exit-code",
        REMOTE,
        "refs/heads/main",
        cwd=root,
        timeout=45,
    ).split()[0]
    if not SHA.fullmatch(sha):
        raise ValueError("Invalid remote revision")
    return sha


def checkout(sha):
    # Reuse a single shallow checkout, without touching the development repo.
    repo = CACHE / "fork-source"
    repo.mkdir(parents=True, exist_ok=True)
    if not (repo / ".git").exists():
        if any(repo.iterdir()):
            raise RuntimeError("Build source directory is occupied")
        run("git", "init", "-q", cwd=repo)
    if run("git", "status", "--porcelain", cwd=repo):
        raise RuntimeError("Build checkout has local edits")
    run(
        "git",
        "fetch",
        "--depth=1",
        "--no-tags",
        REMOTE,
        "refs/heads/main",
        cwd=repo,
        timeout=600,
    )
    if run("git", "rev-parse", "FETCH_HEAD", cwd=repo) != sha:
        raise RuntimeError("Fork changed during fetch")
    run("git", "switch", "--detach", sha, cwd=repo)
    return repo


def v8_inputs(repo, env):
    manifest = (repo / "codex-rs/Cargo.toml").read_text(encoding="utf8")
    version = re.search(r'^v8 = "=(\d+\.\d+\.\d+)"', manifest, re.MULTILINE)[1]
    rev = re.search(
        r'^v8 = \{ git = "https://github.com/openai-oss-forks/rusty_v8.git", rev = "([0-9a-f]{40})"',
        manifest,
        re.MULTILINE,
    )[1]
    sums = (
        repo / "third_party/v8" / ("rusty_v8_" + version.replace(".", "_") + ".sha256")
    )
    hashes = {
        line.split()[1]: line.split()[0]
        for line in sums.read_text().splitlines()
        if line.strip()
    }
    V8.mkdir(exist_ok=True)
    for key, name in (
        ("RUSTY_V8_ARCHIVE", f"rusty_v8_ptrcomp_sandbox_release_{TARGET}.lib.gz"),
        (
            "RUSTY_V8_SRC_BINDING_PATH",
            f"src_binding_ptrcomp_sandbox_release_{TARGET}.rs",
        ),
    ):
        path = V8 / name

        def valid(file, expected=hashes[name]):
            with file.open("rb") as stream:
                return hashlib.file_digest(stream, "sha256").hexdigest() == expected

        if not path.exists() or not valid(path):
            part = path.with_suffix(".part")
            run(
                "curl.exe",
                "-fsSL",
                "--retry",
                "2",
                "-o",
                part,
                f"https://github.com/openai/codex/releases/download/rusty-v8-v{version}/{name}",
                cwd=V8,
                timeout=600,
            )
            if not valid(part):
                raise ValueError("V8 checksum mismatch")
            part.replace(path)
        env[key] = str(path)
    # Vendor the pinned Git tree only. The verified native pair replaces the
    # Chromium submodules, which otherwise require a full source download.
    config = V8 / "vendor.toml"
    vendor = V8 / "vendor"
    if (
        config.exists()
        and f'rev = "{rev}"' in config.read_text()
        and (vendor / "v8/Cargo.toml").is_file()
    ):
        return config
    with tempfile.TemporaryDirectory(dir=V8) as tmp:
        work = Path(tmp)
        run("git", "init", "-q", cwd=work)
        run(
            "git",
            "fetch",
            "--depth=1",
            "--no-tags",
            "https://github.com/openai-oss-forks/rusty_v8.git",
            rev,
            cwd=work,
            timeout=600,
        )
        run("git", "archive", "-o", "source.tar", rev, cwd=work)
        tree = work / "vendor/v8"
        tree.mkdir(parents=True)
        run("tar.exe", "-xf", "source.tar", "-C", tree, cwd=work)
        (tree / ".cargo-checksum.json").write_text('{"files":{},"package":null}')
        if vendor.exists():
            if (
                vendor.resolve() != vendor
                or not config.exists()
                or not (vendor / "v8/.cargo-checksum.json").is_file()
            ):
                raise RuntimeError("Unrecognized vendor directory")
            vendor.rename(work / "old")
        tree.parent.rename(vendor)
        write(
            V8,
            "vendor.toml",
            '[source.forkv8]\ngit = "https://github.com/openai-oss-forks/rusty_v8.git"\n'
            f'rev = "{rev}"\nreplace-with = "localv8"\n[source.localv8]\ndirectory = "{vendor.as_posix()}"',
        )
    return config


def compile_fork(repo):
    env = dict(
        os.environ,
        CODEX_REPO_ROOT=str(repo),
        CODEX_FORK_PYTHON=sys.executable,
        CARGO_TARGET_DIR=str(CACHE),
        CARGO_NET_GIT_FETCH_WITH_CLI="true",
        RUST_MIN_STACK="8388608",
    )
    if not shutil.which("cmake"):
        cmake = next(
            (Path(os.environ["ProgramFiles"]) / "Microsoft Visual Studio").glob(
                "*/*/Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe"
            )
        )
        env["PATH"] = str(cmake.parent) + os.pathsep + env["PATH"]
    command = [
        "cargo",
        "--config",
        str(v8_inputs(repo, env)),
        "build",
        "--locked",
        "--profile",
        "dev-small",
        "-j",
        "8",
    ]
    for crate, bins in PROGRAMS.items():
        command.extend(["-p", crate])
        for binary in bins:
            command.extend(["--bin", binary])
    if hearth := shutil.which("hearth"):
        command = [hearth, "run", "--", *command]
    run(*command, cwd=repo / "codex-rs", env=env, timeout=14400)


def verify(package, version):
    with tempfile.TemporaryDirectory() as scratch:
        env = dict(os.environ, CODEX_HOME=scratch, HOME=scratch, USERPROFILE=scratch)
        exe = package / LINK
        if run(exe, "--version", cwd=scratch, env=env) != "codex-cli " + version:
            raise RuntimeError("Unexpected CLI version")
        if "Usage:" not in run(exe, "exec", "--help", cwd=scratch, env=env):
            raise RuntimeError("CLI help failed")
        request = {
            "id": 1,
            "method": "initialize",
            "params": {"clientInfo": {"name": "fork_check", "version": "1"}},
        }
        output = run(
            exe,
            "app-server",
            "--listen",
            "stdio://",
            cwd=scratch,
            env=env,
            data=json.dumps(request) + "\n",
            timeout=45,
        )
        if not any(
            version in json.loads(line).get("result", {}).get("userAgent", "")
            for line in output.splitlines()
        ):
            raise RuntimeError("App server initialization failed")


def package_build(root, repo, sha):
    os.environ["CODEX_REPO_ROOT"] = str(repo)
    sys.path.insert(0, str(repo / "scripts"))
    from codex_package.layout import build_package_dir, validate_package_dir
    from codex_package.targets import PACKAGE_VARIANTS, TARGET_SPECS, PackageInputs

    version = tomllib.loads((repo / "codex-rs/Cargo.toml").read_text(encoding="utf8"))[
        "workspace"
    ]["package"]["version"]
    if version.startswith("0.0.0"):
        raise ValueError("Placeholder CLI version")
    spec = TARGET_SPECS[TARGET]
    variant = PACKAGE_VARIANTS["codex"]
    out = CACHE / "dev-small"
    inputs = PackageInputs(
        out / "codex.exe",
        out / "codex-code-mode-host.exe",
        out / "codex-exec-server.exe",
        active(root) / "codex-path/rg.exe",
        None,
        out / "codex-command-runner.exe",
        out / "codex-windows-sandbox-setup.exe",
    )
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        staged = Path(tmp) / "package"
        staged.mkdir()
        build_package_dir(staged, version, variant, spec, inputs)
        validate_package_dir(staged, variant, spec)
        verify(staged, version)
        if latest(root) != sha:
            raise RuntimeError("Fork moved during verification")
        (staged / ".fork-managed").touch()
        promote(staged, root / sha)
    return root / sha


def update(root, *, background=False):
    import msvcrt

    with (root / "update.lock").open("a+b") as lock:
        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            return False
        try:
            retire(root)
            try:
                sha = latest(root)
            except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
                if not background:
                    raise
                write(root, "update-state", "ready " + active(root).name)
                print("Could not fetch updates. Retrying on next launch")
                return False
            print("Checked main", sha, flush=True)
            if active(root).name != sha:
                write(root, "update-state", "building " + sha)
                repo = checkout(sha)
                compile_fork(repo)
                if run("git", "rev-parse", "HEAD", cwd=repo) != sha or run(
                    "git", "status", "--porcelain", cwd=repo
                ):
                    raise RuntimeError("Build checkout changed")
                select(root, package_build(root, repo, sha))
            write(root, "update-state", "ready " + sha)
            retire(root)
            return True
        except Exception:
            write(root, "update-state", "failed")
            raise


def main():
    if sys.argv[1:] == ["status"]:
        print("Active", active(ROOT).name)
        for name in ["update-state", "last-check"]:
            if (ROOT / name).exists():
                print(name, (ROOT / name).read_text().strip())
        print("Log", ROOT / "update.log")
        return
    if sys.argv[1:] not in (["auto"], ["update"]):
        sys.exit("Use codex-fork status or codex-fork update")
    os.environ.update(GIT_TERMINAL_PROMPT="0", GCM_INTERACTIVE="Never")
    log = ROOT / "update.log"
    with (
        log.open("a", encoding="utf8") as stream,
        contextlib.redirect_stdout(stream),
        contextlib.redirect_stderr(stream),
    ):
        try:
            print(datetime.datetime.now().astimezone().isoformat(), flush=True)
            checked = update(ROOT, background=sys.argv[1] == "auto")
            if checked:
                write(
                    ROOT, "last-check", datetime.datetime.now().astimezone().isoformat()
                )
        except Exception:  # noqa: BLE001 - detached workers must log unexpected failures too
            traceback.print_exc()
            if sys.argv[1] == "update":
                print("Update failed. See", log, file=sys.__stderr__)
            sys.exit(1)
    if sys.argv[1] == "update":
        print("Current " + active(ROOT).name if checked else "Update already running")


if __name__ == "__main__":
    main()
