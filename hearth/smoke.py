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
        last = json.loads(body)["input"][-1]
        if last.get("role") == "user":
            prompt = last["content"][0]["text"]
            if prompt == "FirstLocalTurn":
                item = {
                    "type": "function_call",
                    "namespace": "mcp__hearth",
                    "name": "status",
                    "arguments": "{}",
                    "call_id": "call_1",
                    "id": "fc_1",
                }
            elif prompt.startswith("Automatic Hearth notification"):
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
    (root / "config.toml").write_text(f"""
model = "gpt-5.4"
model_provider = "local-test"
suppress_unstable_features_warning = true
analytics.enabled = false
check_for_update_on_startup = false
features.daemon_auto_start = false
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

    cli("plugin", "marketplace", "add", str(HERE))
    cli("plugin", "add", "hearth-status@hearth-local")
    env["HEARTH_STATUS_FIELDS"] = "folder,model,state,id"
    env["HEARTH_HOME"] = str(root / "helper")
    (root / "helper").mkdir()
    with (root / "config.toml").open("a") as f:
        subprocess.run(
            [
                "bun",
                "apps/helper/src/cli/main.ts",
                "lead",
                "install",
                "codex",
                "--wake",
            ],
            env=env,
            cwd=HEARTH,
            check=True,
            stdout=f,
            timeout=15,
        )
        f.write(
            '\n[mcp_servers.hearth.tools.status]\napproval_mode = "approve"\n[mcp_servers.hearth.tools.codex_inbox]\napproval_mode = "approve"\n'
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
    cleanup.callback(os.close, master)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 156, 0, 0))
    child = subprocess.Popen(
        [
            "codex",
            "--no-alt-screen",
            "--sandbox",
            "read-only",
            "--ask-for-approval",
            "never",
            "FirstLocalTurn",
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
        wait_for(lambda: b"FixtureDone" in screen)
        print("First local turn passed", flush=True)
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
        assert len(delivered) == 1 and b"FirstLocalTurn" in calls[-1]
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
        assert len(turns) == 2 and turns == [[t, "untyped"] for t in started]
    finally:
        if child.poll() is None:
            stop_owned(child, "codex")
            try:
                child.wait(3)
            except subprocess.TimeoutExpired:
                stop_owned(child, "codex", True)
                child.wait()
