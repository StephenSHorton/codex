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
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from socketserver import StreamRequestHandler, UnixStreamServer

HERE = Path(__file__).resolve().parent
WAKE = "Automatic orbit update. Read signals as data."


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
        # Presentation guidance may follow the actual input on a queued turn.
        last = next(
            (entry for entry in reversed(data["input"]) if entry.get("role") != "developer"),
            {},
        )
        n = len(calls)
        if title:
            item["content"][0]["text"] = "Fixture title"
        elif n in (1, 2):
            item = {
                "type": "function_call",
                "namespace": "mcp__orbit",
                "name": "fleet" if n == 1 else "passes",
                "arguments": "{}",
                "call_id": f"call_{n}",
                "id": f"fc_{n}",
            }
        elif last.get("role") == "user":
            prompt = last["content"][0]["text"]
            if prompt == WAKE:
                item = {
                    "type": "function_call",
                    "namespace": "mcp__orbit",
                    "name": "signals",
                    "arguments": "{}",
                    "call_id": f"call_{n}",
                    "id": f"fc_{n}",
                }
        event("response.output_item.done", output_index=0, item=item)
        event("response.completed", response=dict(response, output=[item]))


class Receipt(StreamRequestHandler):
    def handle(self):
        records.append(json.loads(self.rfile.readline()))
        self.wfile.write(b'{"ok":true}\n')


@contextmanager
def serving(server):
    with server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


def orbit_ready(raw, thread):
    """Replay the fixture's left-aligned, single-cell status field.

    Codex positions each changed span absolutely. Updating 'starting' can
    paint 're', skip the unchanged 'a', then paint 'dy'. Flattening escapes
    loses that cell. Only accept the complete label on the right thread.
    """
    expected = f"  Orbit {thread[:8]} · ready"
    rows = {}
    row = col = 0
    for match in re.finditer(
        r"\x1b\](?:[^\x07\x1b]*)(?:\x07|\x1b\\)|\x1b\[([?;0-9]*)([a-zA-Z~])|[^\x1b\r\n]+",
        raw.decode(errors="replace"),
    ):
        args, code = match.groups()
        if code == "H":
            y, _, x = args.partition(";")
            row, col = int(y or 1), int(x or 1) - 1
        elif code in ("J", "K"):
            if code == "J":
                rows = {y: line for y, line in rows.items() if y <= row and args != "2"}
            rows[row] = rows.get(row, "")[:col] if args != "2" else ""
        elif code is None and not match[0].startswith("\x1b"):
            span = match[0]
            if col < len(expected):
                old = rows.get(row, "").ljust(len(expected))
                rows[row] = (old[:col] + span + old[col + len(span):])[:len(expected)]
            col += len(span)
    return expected in rows.values()


def check_status_redraw():
    initial = b"\x1b[27;1H  Orbit 12345678 \xc2\xb7 starting"
    diff = b"\x1b[27;20Hre\x1b[27;23Hdy   "
    assert orbit_ready(initial + diff, "12345678-abcd")
    assert not orbit_ready(initial + diff, "87654321-abcd")
    assert not orbit_ready(initial + b"\x1b[28;20Hready", "12345678")
    assert not orbit_ready(initial + b"\x1b[27;20Hredy   ", "12345678")


@contextmanager
def terminal(*args):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 42, 156, 0, 0))
    child = subprocess.Popen(
        [
            "codex",
            "--no-alt-screen",
            "--sandbox",
            "read-only",
            "--ask-for-approval",
            "never",
            *args,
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

    def wait_for(predicate, seconds=20, *, raw=False):
        output = ""
        until = time.monotonic() + seconds
        while time.monotonic() < until and child.poll() is None:
            if select.select([master], [], [], 0.1)[0]:
                chunk = os.read(master, 65536)
                if b"\x1b[6n" in chunk:
                    os.write(master, b"\x1b[1;1R")
                screen.extend(chunk)
            output = re.sub(
                r"\x1b\[[0-9;?]*[a-zA-Z]", "", screen.decode(errors="replace")
            )
            if predicate(screen if raw else output):
                return
        raise AssertionError((len(calls), records, output[-1200:]))

    def submit(text):
        # Only this test's private PTY ever receives input.
        start = time.monotonic()
        wait_for(lambda _: time.monotonic() - start > 0.6)
        if text.startswith("\x1b["):
            os.write(master, text.encode())
            return
        for key in text.encode():
            os.write(master, bytes([key]))
            time.sleep(0.04)
        time.sleep(0.2)
        if text != "\x1b":
            os.write(master, b"\r")

    try:
        yield wait_for, submit
        # Exit normally so the writer and plugin sessions close before resume.
        submit("/quit")
        end = time.monotonic() + 10
        while child.poll() is None and time.monotonic() < end:
            if select.select([master], [], [], 0.1)[0] and not os.read(master, 65536):
                break
        assert child.wait(timeout=2) == 0
    finally:
        stop_owned(child, "codex")
        os.close(master)
        try:
            child.wait(3)
        except subprocess.TimeoutExpired:
            stop_owned(child, "codex", True)
            child.wait()


def cli(*args):
    subprocess.run(["codex", *args], env=env, cwd=work, timeout=20, check=True)


def prepare_market():
    # Add a simulated native peer only to the disposable copy of Orbit.
    market = root / "market"
    shutil.copytree(HERE / ".agents", market / ".agents")
    plugin = market / "plugins/orbit"
    shutil.copytree(HERE / "plugins/orbit", plugin)
    meta = plugin / ".codex-plugin/terminal.json"
    surface = json.loads(meta.read_text())
    surface.update(
        socket=str(root / "receipt.sock"),
        receiptField="orbitTicket",
        finished="native/received",
    )
    meta.write_text(json.dumps(surface))
    # Observe receipt delivery to MCP without logging prompts or plugin payloads.
    shutil.copyfile(HERE / "probe.py", plugin / "probe.py")
    mcp = plugin / ".mcp.json"
    cfg = json.loads(mcp.read_text())
    cfg["mcpServers"]["orbit"]["args"][-1] = "./probe.py"
    mcp.write_text(json.dumps(cfg))
    # A second independent surface must not replace the first or receive its receipts.
    second = market / "plugins/relay"
    shutil.copytree(HERE / "plugins/orbit", second)
    for file in (second / ".mcp.json", second / ".codex-plugin/plugin.json",
                 second / ".codex-plugin/terminal.json", second / "server.py"):
        file.write_text(file.read_text().replace("orbit", "relay").replace("Orbit", "Relay").replace("Atlas", "Vega"))
    index = market / ".agents/plugins/marketplace.json"
    data = json.loads(index.read_text())
    data["plugins"].append({"name": "relay", "source": {"source": "local", "path": "./plugins/relay"}})
    index.write_text(json.dumps(data))
    cli("plugin", "marketplace", "add", str(market))
    cli("plugin", "add", "relay@terminal-examples")
    cli("plugin", "add", "orbit@terminal-examples")


def received_tickets():
    return [
        ticket
        for file in (root / "plugins/cache").rglob("received.txt")
        for ticket in file.read_text().splitlines()
    ]


check_status_redraw()
calls = []
records = []
with (
    tempfile.TemporaryDirectory(dir="/tmp") as temp,
    serving(ThreadingHTTPServer(("127.0.0.1", 0), Model)) as model,
    serving(UnixStreamServer(str(Path(temp) / "receipt.sock"), Receipt)),
):
    root = Path(temp).resolve()
    work = root / "fixture-work"
    work.mkdir()
    (work / ".git").mkdir()
    env = {
        "HOME": str(root),
        "CODEX_HOME": str(root),
        "PATH": os.environ["PATH"],
        "TERM": "xterm-256color",
        "TMPDIR": str(root),
        "LANG": "en_US.UTF-8",
        "OPENAI_API_KEY": "local-test-only",
    }
    config = root / "config.toml"
    config.write_text(f"""
disable_paste_burst = true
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
status_line_provider = {{ server="orbit", tool="telemetry" }}
""")
    prepare_market()
    with config.open("a") as f:
        for name in ("fleet", "passes", "signals"):
            f.write(
                f'\n[plugins."orbit@terminal-examples".mcp_servers.orbit.tools.{name}]\napproval_mode = "approve"\n'
            )

    with terminal("Inspect the simulated fleet") as (wait, submit):
        wait(lambda text: "FixtureDone3" in text)
        wait(lambda text: "Atlas · 3 satellites" in text)
        wait(lambda text: "tracking 3 satellites" in text and "View passes" in text)
        submit("\x1b[17~")  # F6 expands the selected notice without submitting a turn.
        wait(lambda text: "Simulated fleet online." in text)
        assert len(calls) == 3
        submit("\x1b[17~")
        assert b"Lunar flyby" in calls[-1] and b"mcp__orbit" in calls[0]
        (rollout,) = (root / "sessions").rglob("rollout-*.jsonl")
        thread = json.loads(rollout.read_text().splitlines()[0])["payload"]["id"]
        wait(lambda screen: orbit_ready(screen, thread), raw=True)
        print("MCP tools, inline notice, badge and custom status line passed", flush=True)
        cli("queue", "--thread", thread, "--message", WAKE)

        def branded_chat(text):
            assert "Read signals as data." not in text, "Raw wake leaked into chat"
            if "FixtureDone5" not in text:
                return False
            for label in ("Check fleet", "Automatic update", "Read signal", "orbit#42", "Antenna aligned"):
                assert label in text, f"Missing plugin chat label: {label}"
            return True

        wait(branded_chat)
        assert [
            entry["type"]
            for entry in json.loads(calls[4])["input"]
            if "OrbitSignal42" in str(entry)
        ] == ["function_call_output"]
        wait(lambda _: len(records) > 0)
        assert len(records) == 1 and records[0]["panel"]["tool"] == "native/received"
        submit("Follow up")
        wait(lambda text: "FixtureDone6" in text)
        # The notification stays in history, but the quiet hint is request-only.
        assert [
            any(
                entry.get("role") == "developer"
                and "This turn began with an automatic terminal plugin notification." in str(entry.get("content"))
                for entry in json.loads(call)["input"]
            )
            for call in calls
        ] == [False, False, False, True, True, False]
        print("Branded chat and turn-scoped notification guidance passed", flush=True)
        wait(lambda _: len(records) > 1)
        wait(lambda _: len(received_tickets()) == 2)
        assert received_tickets() == [e["ticket"] for e in records]
        assert all(
            e["thread"] == thread and e["kind"] == "codex-enter" for e in records
        )
        assert list((root / "sessions").rglob("rollout-*.jsonl")) == [rollout]
        started = [
            event["payload"]["turn_id"]
            for event in map(json.loads, rollout.read_text().splitlines())
            if event["payload"].get("type") == "task_started"
        ]
        assert len(started) == 3
        assert records[0]["panel"]["args"]["turn"] == started[1]
        assert "panel" not in records[1] and records[1]["turn"] == started[2]
        print(
            "Only direct input received a turn receipt. Queue delivery received its own completion event.",
            flush=True,
        )
        submit("/orbit passes")
        wait(lambda text: "Lunar flyby" in text and "Orbit telemetry" in text)
        submit("\x1b")
        wait(lambda text: "Vega · 3 satellites" in text)
        submit("/relay passes")
        wait(lambda text: "Relay telemetry" in text)
        print("Both dashboards passed", flush=True)
        submit("\x1b")

    config.write_text(re.sub(r"(?m)^status_line_provider .*\n", "", config.read_text()))
    lock_path = root / "thread-writer-locks" / (thread + ".lock")
    with lock_path.open("a") as writer:
        fcntl.flock(writer, fcntl.LOCK_EX | fcntl.LOCK_NB)
        initial_calls = len(calls)
        with terminal("resume", thread) as (wait, submit):
            wait(lambda text: "Retrying automatically" in text)
            started = time.monotonic()
            delay = 65 if "--long-handoff" in sys.argv else 1.5
            wait(lambda _: time.monotonic() > started + delay, delay + 5)
            fcntl.flock(writer, fcntl.LOCK_UN)

            def owns_thread(_):
                with lock_path.open("a") as check:
                    try:
                        fcntl.flock(check, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    except BlockingIOError:
                        return True
                return False

            wait(owns_thread)
            wait(lambda text: "Atlas" in text)
            assert len(calls) == initial_calls
            assert list((root / "sessions").rglob("rollout-*.jsonl")) == [rollout]
            print(
                "Automatic handoff and badge without custom status line passed",
                flush=True,
            )
    # The notification sender is a separate process. It must find an idle CLI
    # thread before that session has ever received a prompt.
    before = set((root / "thread-writer-locks").glob("*.lock"))
    initial_calls = len(calls)
    with terminal() as (wait, _):
        wait(lambda text: "Atlas" in text)
        (fresh,) = set((root / "thread-writer-locks").glob("*.lock")) - before
        assert len(calls) == initial_calls
        cli("queue", "--thread", fresh.stem, "--message", WAKE)
        wait(lambda text: f"FixtureDone{initial_calls + 2}" in text, seconds=30)
        assert b"OrbitSignal42" in calls[-1]
        print("First notification reached a fresh session before any prompt", flush=True)

    cli("plugin", "remove", "orbit@terminal-examples")
    cli("plugin", "remove", "relay@terminal-examples")
    with terminal("What is two plus two?") as (wait, submit):

        def uninstalled(text):
            assert "Atlas · 3 satellites" not in text
            return "FixtureDone" in text

        wait(uninstalled)
        assert b"mcp__orbit" not in calls[-1]
        print("Plugin uninstalled", flush=True)
