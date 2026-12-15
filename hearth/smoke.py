"""Exercise the installed Codex CLI against a disposable loopback Responses server."""

import fcntl
import json
import os
import pty
import re
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
HEARTH = (
    Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else HERE.parent.parent / "hearth"
)


def stop_owned(proc, name, force=False):
    if proc.poll() is not None:
        return
    rows = subprocess.check_output(
        ["ps", "-axww", "-o", "pid=,uid=,comm="], text=True
    ).splitlines()
    if proc.poll() is not None:
        return
    if not proc.pid or not any(
        row.split()[:2] == [str(proc.pid), str(os.getuid())] and name in row
        for row in rows
    ):
        raise RuntimeError("Unexpected test process")
    proc.kill() if force else proc.terminate()


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"]))
        if not self.path.endswith("/responses"):
            self.send_error(404)
            return
        title = b"Generate a concise, single-line task title" in body
        if not title:
            calls.append(body)
        print("Model request", len(calls), b"TestIncomingNote" in body, flush=True)
        name = "resp_" + str(len(calls))
        response = {
            "id": name,
            "status": "completed",
            "object": "response",
            "output": [],
        }
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def event(kind, **fields):
            self.wfile.write(
                (
                    "event: "
                    + kind
                    + "\ndata: "
                    + json.dumps(dict(type=kind, **fields))
                    + "\n\n"
                ).encode()
            )

        event("response.created", response=dict(response, status="in_progress"))
        item = {
            "type": "message",
            "id": "msg_" + name,
            "role": "assistant",
            "content": [
                {"type": "output_text", "text": "FixtureDone" + str(len(calls))}
            ],
        }
        data = json.loads(body)
        last = data["input"][-1]
        n = len(calls)
        if title:
            item["content"][0]["text"] = "Fixture title"
        elif n in (1, 4):
            assert "Completion Guard v1" in str(data["input"])
            if n == 4:
                assert "Internal completion continuation" in str(data["input"])
            item = {
                "type": "function_call",
                "namespace": "mcp__hearth",
                "name": "status" if n == 1 else "waiting",
                "arguments": "{}" if n == 1 else '{"count":true}',
                "call_id": f"call_{n}",
                "id": f"fc_{n}",
            }
        elif n == 2:
            item["phase"] = "final_answer"
            event(
                "response.output_item.added",
                output_index=0,
                item=dict(item, content=[]),
            )
            event(
                "response.output_text.delta",
                item_id=item["id"],
                output_index=0,
                content_index=0,
                delta="FalseSuccess",
            )
            item["content"][0]["text"] = "FalseSuccess"
        elif n in (3, 6):
            time.sleep(0.65)  # Allow a terminal frame while review is pending.
            assert "Independent Completion Guard reviewer" in str(data)
            assert not data.get("tools")
            findings = (
                []
                if n == 6
                else [
                    {
                        "requirement": "Status and waiting count",
                        "evidence": "proposed",
                        "gap": "Missing waiting count",
                        "next_step": "Check waiting count",
                    }
                ]
            )
            item["content"][0]["text"] = json.dumps(
                {
                    "verdict": "incomplete" if findings else "complete",
                    "findings": findings,
                }
            )
        elif last.get("role") == "user":
            prompt = last["content"][0]["text"]
            if prompt.startswith("Automatic Hearth notification"):
                item = {
                    "type": "function_call",
                    "namespace": "mcp__hearth",
                    "name": "codex_inbox",
                    "arguments": "{}",
                    "call_id": "call_2",
                    "id": "fc_2",
                }
        event("response.output_item.done", output_index=0, item=item)
        event("response.completed", response=dict(response, output=[item]))


calls = []
with (
    tempfile.TemporaryDirectory(dir="/tmp") as temp,
    ThreadingHTTPServer(("127.0.0.1", 0), Model) as model,
    ExitStack() as cleanup,
):
    root = Path(temp).resolve()
    work = root / "fixture-work"
    work.mkdir()
    (root / "temp").mkdir()
    native = root / ".local/share/hearth-codex/current/bin/codex"
    native.parent.mkdir(parents=True)
    native.symlink_to(Path(shutil.which("codex")).resolve())
    launcher = os.environ.get("HEARTH_GUARD_LAUNCHER")
    if launcher:
        # Exercise the installed wrapper in a disposable home. Hold only the
        # fixture update lock so the real background child exits before fetch.
        local = root / ".local/share/hearth-codex"
        shutil.copyfile(
            Path(launcher).parent.parent / "share/hearth-codex/update.py",
            local / "update.py",
        )
        lock = cleanup.enter_context((local / "update.lock").open("a"))
        fcntl.flock(lock, fcntl.LOCK_EX)
    (work / ".git").mkdir()
    env = {
        "HOME": str(root),
        "CODEX_HOME": str(root),
        "PATH": os.environ["PATH"],
        "TERM": "xterm-256color",
        "TMPDIR": str(root / "temp"),
        "LANG": "en_US.UTF-8",
        "OPENAI_API_KEY": "local-test-only",
    }
    (root / "completion-guard.toml").write_text('mode="standard"')
    (root / "config.toml").write_text(f"""
model = "gpt-5.4"
model_provider = "local-test"
suppress_unstable_features_warning = true
analytics.enabled = false
check_for_update_on_startup = false
features.tui_extensions_statusline = true
[model_providers.local-test]
name = "Fixture"
base_url = "http://127.0.0.1:{model.server_port}/v1"
wire_api = "responses"
[projects."{work}"]
trust_level = "trusted"
[tui]
status_line = []
status_line_provider = {{ server="hearth-status", tool="hearth_statusline" }}
""")

    def cli(*args):
        return subprocess.run(
            ["codex", *args],
            env=env,
            cwd=work,
            timeout=15,
            check=True,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout

    env["HEARTH_STATUS_FIELDS"] = "folder,model,state,id"
    env["HEARTH_HOME"] = str(root / "helper")
    (root / "helper").mkdir()
    subprocess.run(
        ["bun", "apps/helper/plugin/hearth-codex/install.ts", "--wake"],
        cwd=HEARTH,
        env=env,
        check=True,
        timeout=30,
    )
    assert "[mcp_servers.hearth]" not in (root / "config.toml").read_text()
    assert '[plugins."hearth-codex@hearth-tools"]' in (root / "config.toml").read_text()
    with (root / "config.toml").open("a") as f:
        for name in ("waiting", "status", "codex_inbox"):
            f.write(
                f'\n[plugins."hearth-codex@hearth-tools".mcp_servers.hearth.tools.{name}]\napproval_mode = "approve"\n'
            )
    with (HERE / "fixture.ts").open() as source:
        fixture = subprocess.Popen(["bun", "-"], stdin=source, cwd=HEARTH, env=env)

    def stop_fixture():
        stop_owned(fixture, "bun")
        try:
            fixture.wait(3)
        except subprocess.TimeoutExpired:
            stop_owned(fixture, "bun", True)
            fixture.wait()

    cleanup.callback(stop_fixture)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    cleanup.callback(model.shutdown)
    master, slave = pty.openpty()
    cleanup.callback(lambda: os.close(master) if master is not None else None)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 156, 0, 0))
    child = subprocess.Popen(
        [
            launcher or "codex",
            "--no-alt-screen",
            "--sandbox",
            "read-only",
            "--ask-for-approval",
            "never",
            "Implement FirstLocalTurn and check Hearth status and waiting count",
        ],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        cwd=work,
        env=env,
        start_new_session=True,
    )
    os.close(slave)
    screen = bytearray()

    def wait_for(predicate, seconds=19):
        until = time.monotonic() + seconds
        while time.monotonic() < until and child.poll() is None:
            if select.select([master], [], [], 0.15)[0]:
                chunk = os.read(master, 65536)
                if b"\x1b[6n" in chunk:
                    os.write(master, b"\x1b[1;1R")
                screen.extend(chunk)
            if predicate():
                return
        raise AssertionError(
            re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", "", screen.decode(errors="replace"))[
                -1100:
            ]
        )

    try:
        wait_for(lambda: b"FixtureDone" in screen, 60)
        visible = re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", "", screen.decode(errors="replace"))
        assert len(calls) == 6 and "FalseSuccess" not in visible
        print("Visible activity", "Checking completion" in visible, flush=True)
        assert "Checking completion" in visible, visible[-8000:]
        if launcher:
            assert (local / "update.log").exists()
            print(
                "Installed launcher scheduled background check and used",
                native.resolve(),
            )
        print("Embedded review withheld the premature final and recovered", flush=True)
        wait_for(
            lambda: (
                "Test-Bridge · 5 waiting"
                in re.sub(
                    r"\x1b\[[0-9;?]*[a-zA-Z]", "", screen.decode(errors="replace")
                )
            ),
            5,
        )
        print("Personal footer loaded")
        files = list((root / "sessions").rglob("rollout-*.jsonl"))
        assert len(files) == 1
        tid = json.loads(files[0].open().readline())["payload"]["id"]
        (root / "helper" / "start").touch()
        wait_for(lambda: any(b"TestIncomingNote" in c for c in calls))
        delivered = [json.loads(c)["input"] for c in calls if b"TestIncomingNote" in c]
        assert (
            len(delivered) == 1
            and b"Implement FirstLocalTurn and check Hearth status and waiting count"
            in calls[-1]
        )
        assert [
            entry["type"] for entry in delivered[0] if "TestIncomingNote" in str(entry)
        ] == ["function_call_output"]
        assert (root / "helper" / "read").exists()
        assert list((root / "sessions").rglob("rollout-*.jsonl")) == files
        wait_for(lambda: b"FixtureDone" + str(len(calls)).encode() in screen)
        print("Idle wake reached the same thread and read only the synthetic message")
        wait_for(
            lambda: ("fixture-work · gpt-5.4 · ready · " + tid[:8]).encode() in screen,
            5,
        )
        print("Custom status line loaded")
        turns = [
            json.loads(line)
            for line in (root / "helper/turns").read_text().splitlines()
        ]
        started = [
            r["payload"]["turn_id"]
            for r in map(json.loads, files[0].read_text().splitlines())
            if r.get("payload", {}).get("type") == "task_started"
        ]
        wait_for(lambda: (root / "helper/finished").exists(), 6)
        assert json.loads((root / "helper/finished").read_text()) == [
            "22222222-2222-4222-8222-222222222222"
        ]
        print("Automatic wake ended on its original delivery")
        assert len(turns) == 3 and len(started) == 2, (turns, started)
        assert [turns[0], turns[-1]] == [[t, "untyped"] for t in started]
        assert turns[1][0] not in started and turns[1][1] == "untyped", turns
        assert "FalseSuccess" not in files[0].read_text()
        print("Continuation and Hearth wake had distinct untyped identities")
    finally:
        if child.poll() is None:
            stop_owned(child, "codex")
            # Release the pseudo-terminal before waitpid. Darwin can otherwise
            # wait for pending terminal output as the isolated child exits.
            os.close(master)
            master = None
            try:
                child.wait(3)
            except subprocess.TimeoutExpired:
                stop_owned(child, "codex", True)
                child.wait()

    # The same binary must also work with no plugin and a different plugin.
    config = root / "config.toml"
    config.write_text(re.sub(r"(?m)^status_line_provider .*\n", "", config.read_text()))
    for probe in ("handoff", "restart", "removed", "demo"):
        args = ["codex", "--no-alt-screen", "What is two plus two?"]
        if probe == "handoff":
            lock_path = root / "thread-writer-locks" / (tid + ".lock")
            writer = cleanup.enter_context(lock_path.open("a"))
            fcntl.flock(writer, fcntl.LOCK_EX | fcntl.LOCK_NB)
            initial_calls = len(calls)
            args = ["codex", "resume", "--no-alt-screen", tid]
        if probe == "removed":
            cli("plugin", "remove", "hearth-codex@hearth-tools")
        if probe == "demo":
            market = root / "demo-market"
            dest = market / "plugins/demo"
            meta = dest / ".codex-plugin"
            meta.mkdir(parents=True)
            (market / ".agents/plugins").mkdir(parents=True)
            (market / ".agents/plugins/marketplace.json").write_text(
                json.dumps(
                    {
                        "name": "examples",
                        "plugins": [
                            {
                                "name": "demo",
                                "source": {"source": "local", "path": "./plugins/demo"},
                            }
                        ],
                    }
                )
            )
            (meta / "plugin.json").write_text(
                json.dumps(
                    {
                        "name": "demo",
                        "version": "1.0.0",
                        "description": "Terminal probe",
                        "mcpServers": "./.mcp.json",
                    }
                )
            )
            (meta / "terminal.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "command": "demo",
                        "server": "demo",
                        "renderer": "demo",
                        "renderTool": "render",
                        "mark": "◆",
                        "counterLabel": "tickets",
                        "emptyLabel": "sample",
                        "poll": "counts",
                        "pollArgs": {},
                        "intervalSeconds": 60,
                    }
                )
            )
            (dest / ".mcp.json").write_text(
                json.dumps(
                    {
                        "mcpServers": {
                            "demo": {
                                "command": sys.executable,
                                "required": True,
                                "args": ["-I", str(HERE / "terminal_fixture.py")],
                            }
                        }
                    }
                )
            )
            cli("plugin", "marketplace", "add", str(market))
            cli("plugin", "add", "demo@examples")
        master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 156, 0, 0))
        screen.clear()
        child = subprocess.Popen(
            args,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            cwd=work,
            env=env,
            start_new_session=True,
        )
        os.close(slave)
        try:
            if probe == "handoff":
                wait_for(lambda: b"Retrying automatically" in screen, 60)
                # Hold the writer through at least one unsuccessful check.
                start = time.monotonic()
                # The stock daemon normally waits 60 seconds after disconnect.
                delay = 65 if "--long-handoff" in sys.argv[2:] else 1.5
                wait_for(
                    lambda start=start, delay=delay: time.monotonic() > start + delay,
                    delay + 5,
                )
                assert len(calls) == initial_calls
                fcntl.flock(writer, fcntl.LOCK_UN)

                def owns_thread(lock_path=lock_path):
                    with lock_path.open("a") as check:
                        try:
                            fcntl.flock(check, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        except BlockingIOError:
                            return True
                    return False

                wait_for(owns_thread)
                wait_for(lambda: b"Test-Bridge" in screen)
                assert len(calls) == initial_calls
                assert list((root / "sessions").rglob("rollout-*.jsonl")) == files
                print(
                    "Original writer released, same thread resumed without input or a model turn",
                    flush=True,
                )
                continue
            wait_for(lambda: b"FixtureDone" in screen, 60)
            if probe != "restart":
                assert b"mcp__hearth" not in calls[-1] and "⛩".encode() not in screen
            if probe != "removed":
                expected = (
                    "Example · 3 tickets"
                    if probe == "demo"
                    else "Test-Bridge · 5 waiting"
                )
                wait_for(
                    lambda expected=expected: (
                        expected
                        in re.sub(
                            r"\x1b\[[0-9;?]*[a-zA-Z]",
                            "",
                            screen.decode(errors="replace"),
                        )
                    )
                )
            print(
                {
                    "restart": "Hearth loaded without a status provider on restart",
                    "removed": "Uninstalled Hearth absent",
                    "demo": "Alternate plugin rendered",
                }[probe],
                flush=True,
            )
        finally:
            if child.poll() is None:
                stop_owned(child, "codex")
                os.close(master)
                master = None
                try:
                    child.wait(3)
                except subprocess.TimeoutExpired:
                    stop_owned(child, "codex", True)
                    child.wait()
