"""Exercise /restart twice on a macOS PTY. Put the native codex binary on PATH."""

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
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

calls = []


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if not self.path.endswith("/responses"):
            self.send_error(404)
            return
        body = self.rfile.read(int(self.headers["content-length"]))
        title = b"Generate a concise, single-line task title" in body
        if not title:
            calls.append(json.loads(body))
        n = len(calls)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def event(kind, **fields):
            data = json.dumps(dict(type=kind, **fields))
            self.wfile.write(f"event: {kind}\ndata: {data}\n\n".encode())

        response = {
            "id": f"resp_{n}",
            "object": "response",
            "status": "in_progress",
            "output": [],
        }
        event("response.created", response=response)
        item = {
            "type": "message",
            "id": f"msg_{n}",
            "role": "assistant",
            "phase": "final_answer",
            "content": [
                {
                    "type": "output_text",
                    "text": '{"title":"Fixture title"}' if title else f"ReplyNumber{n}",
                }
            ],
        }
        event(
            "response.output_item.added", output_index=0, item={**item, "content": []}
        )
        event(
            "response.output_text.delta",
            item_id=item["id"],
            output_index=0,
            content_index=0,
            delta=item["content"][0]["text"],
        )
        event("response.output_item.done", output_index=0, item=item)
        response.update(
            status="completed",
            output=[item],
            usage={"input_tokens": 100, "output_tokens": 20, "total_tokens": 120},
        )
        event("response.completed", response=response)


with (
    tempfile.TemporaryDirectory() as temp,
    ThreadingHTTPServer(("127.0.0.1", 0), Model) as server,
):
    root = Path(temp).resolve()
    work = root / "fixture"
    work.mkdir()
    (work / ".git").mkdir()
    env = {
        "HOME": str(root),
        "CODEX_HOME": str(root),
        "PATH": os.environ["PATH"],
        "TMPDIR": str(root),
        "LANG": "en_US.UTF-8",
        "TERM": "xterm-256color",
        "OPENAI_API_KEY": "local-test-only",
    }
    (root / "config.toml").write_text(f"""
model = "gpt-5.4"
model_provider = "fixture"
disable_paste_burst = true
approval_policy = "never"
sandbox_mode = "read-only"
analytics.enabled = false
check_for_update_on_startup = false
[model_providers.fixture]
name = "Fixture"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
[projects."{work}"]
trust_level = "trusted"
""")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    packages = root / ".local/share/hearth-codex"
    current = packages / "current"
    # Use distinct inodes so a relaunch of the stale executable fails the test.
    native = Path(shutil.which("codex")).resolve()
    with native.open("rb") as binary:
        if binary.read(2) == b"#!":
            raise SystemExit(
                "Place the built native codex binary on PATH before running this test."
            )

    def stage(n):
        target = packages / (str(n) * 40) / "bin/codex"
        target.parent.mkdir(parents=True)
        shutil.copy2(native, target)
        pending = packages / "next"
        pending.symlink_to(target.parent.parent)
        pending.replace(current)
        return target

    initial = stage(1)
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 140, 0, 0))
    empty = "--empty" in sys.argv
    child = subprocess.Popen(
        [initial, "--no-alt-screen", *([] if empty else ["MessageNumber1"])],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        cwd=work,
        env=env,
        start_new_session=True,
    )
    os.close(slave)
    screen = bytearray()

    def output():
        return re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]", b"", screen)

    def wait_for(text):
        until = time.monotonic() + 18
        while time.monotonic() < until and child.poll() is None:
            if select.select([master], [], [], 0.1)[0]:
                chunk = os.read(master, 65536)
                if b"\x1b[6n" in chunk:
                    os.write(master, b"\x1b[1;1R")
                screen.extend(chunk)
            if text.encode() in output():
                return
        raise AssertionError(
            (
                text,
                len(calls),
                output().decode(errors="replace").replace("─", "")[-1200:],
            )
        )

    def submit(text):
        # Only write to this fixture's private pseudo-terminal. Allow paste-burst
        # detection to finish before submitting each line.
        end = time.monotonic() + 1.2
        while time.monotonic() < end:
            if select.select([master], [], [], 0.05)[0] and b"\x1b[6n" in os.read(
                master, 65536
            ):
                os.write(master, b"\x1b[1;1R")
        screen.clear()
        for key in text.encode():
            os.write(master, bytes([key]))
            time.sleep(0.04)
        time.sleep(0.2)
        os.write(master, b"\r")

    try:
        if empty:
            wait_for("Ask Codex to do anything")
            submit("/restart")
            wait_for("OpenAI Codex")
            wait_for("Ask Codex to do anything")
            assert not calls
            print("Restarted fresh session with no model request.", flush=True)
            submit("MessageNumber1")
        wait_for("ReplyNumber1")
        (rollout,) = (root / "sessions").rglob("rollout-*.jsonl")
        thread = json.loads(rollout.read_text().splitlines()[0])["payload"]["id"]
        for n in (1, 2):
            assert len(calls) == n
            expected = stage(n + 1)
            submit("/restart")
            wait_for("OpenAI Codex")
            wait_for(f"ReplyNumber{n}")
            executable = subprocess.check_output(
                ["lsof", "-a", "-p", str(child.pid), "-d", "txt", "-Fn"], text=True
            )
            assert "n" + str(expected) in executable.splitlines(), executable[:400]
            assert len(calls) == n
            submit(f"MessageNumber{n + 1}")
            wait_for(f"ReplyNumber{n + 1}")
            assert len(calls) == n + 1
            history = json.dumps(calls[-1]["input"])
            for i in range(1, n + 2):
                assert history.count(f"MessageNumber{i}") == 1
            assert "/restart" not in history
            assert list((root / "sessions").rglob("rollout-*.jsonl")) == [rollout]
            print(
                f"Restart {n} resumed {thread} and accepted new input without replay.",
                flush=True,
            )
        submit("/quit")
        # Read the shutdown summary so the PTY buffer cannot block terminal restoration.
        end = time.monotonic() + 10
        while child.poll() is None and time.monotonic() < end:
            if select.select([master], [], [], 0.1)[0] and not os.read(master, 65536):
                break
        child.wait(timeout=2)
        assert child.returncode == 0
    finally:
        if child.poll() is None:
            rows = subprocess.check_output(
                ["ps", "-axww", "-o", "pid=,uid=,comm="], text=True
            )
            if child.poll() is None:
                assert child.pid and any(
                    line.split()[:2] == [str(child.pid), str(os.getuid())]
                    and Path(line.split()[-1]).name == "codex"
                    for line in rows.splitlines()
                )
                child.kill()
        os.close(master)
        child.wait(timeout=8)
