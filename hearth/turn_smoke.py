"""Exercise ordinary CLI delivery and thread lifecycle with a loopback Responses peer."""

import json
import os
import queue
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REQUEST = "Implement the correction and return the link to the finished brief."
FOLLOWUP = "Check the corrected brief again."
ANSWER = "Saved [the corrected brief](./brief.md)."
LEGACY = "<completion-guard-v1>"


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if not self.path.endswith("/responses"):
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        n = len(calls) + 1
        calls.append(body)
        if n == 3:
            pending.set()
            release.wait(timeout=20)
            return
        msg = ANSWER if n == 1 else "Checked again."
        name = "resp_" + str(n)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def event(kind, **fields):
            data = json.dumps(dict(type=kind, **fields))
            self.wfile.write(f"event: {kind}\ndata: {data}\n\n".encode())

        response = {
            "id": name,
            "object": "response",
            "status": "in_progress",
            "output": [],
        }

        event("response.created", response=response)
        item = {
            "type": "message",
            "id": "msg_" + name,
            "role": "assistant",
            "phase": "final_answer",
            "content": [],
        }
        event("response.output_item.added", output_index=0, item=item)
        event(
            "response.output_text.delta",
            item_id=item["id"],
            output_index=0,
            content_index=0,
            delta=msg,
        )
        item["content"] = [{"type": "output_text", "text": msg}]
        event("response.output_item.done", output_index=0, item=item)
        response.update(
            status="completed",
            output=[item],
            usage={"input_tokens": 100, "output_tokens": 20, "total_tokens": 120},
        )
        event("response.completed", response=response)


pending = threading.Event()
release = threading.Event()
calls = []
with (
    tempfile.TemporaryDirectory() as temp,
    ThreadingHTTPServer(("127.0.0.1", 0), Model) as server,
):
    root = Path(temp).resolve()
    work = root / "fixture-work"
    work.mkdir()
    (work / ".git").mkdir()
    (root / "tmp").mkdir()
    (work / "brief.md").write_text("Corrected brief")
    env = {
        "HOME": str(root),
        "CODEX_HOME": str(root),
        "PATH": os.environ["PATH"],
        "TMPDIR": str(root / "tmp"),
        "LANG": "en_US.UTF-8",
        "TERM": "xterm-256color",
        "OPENAI_API_KEY": "local-test-only",
    }
    (root / "completion-guard.toml").write_text('mode="standard"\n')
    (root / "config.toml").write_text(f"""
model = "gpt-5.4"
model_provider = "local-test"
approval_policy = "never"
analytics.enabled = false
check_for_update_on_startup = false
[model_providers.local-test]
name = "Fixture"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
[projects."{work}"]
trust_level = "trusted"
""")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    result = subprocess.run(
        [
            "codex",
            "exec",
            "--skip-git-repo-check",
            "--json",
            "--sandbox",
            "workspace-write",
            REQUEST,
        ],
        cwd=work,
        env=env,
        timeout=45,
        capture_output=True,
        check=False,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    for diagnostic in (
        "Completion unverified",
        "Checking completion",
        "Completion Guard",
    ):
        assert diagnostic not in result.stdout + result.stderr
    events = [json.loads(line) for line in result.stdout.splitlines()]
    assert [
        e["item"]["text"]
        for e in events
        if e.get("type") == "item.completed" and e["item"]["type"] == "agent_message"
    ] == [ANSWER], events
    assert len(calls) == 1, len(calls)
    print("CLI delivered the exact file link with one request", flush=True)
    rollout = next((root / "sessions").rglob("rollout-*.jsonl"))
    history = rollout.read_text()
    assert LEGACY not in history
    parent_id = json.loads(history.splitlines()[0])["payload"]["id"]
    # Reproduce old sessions with hidden developer records between normal turns.
    with rollout.open("a") as stream:
        last = json.loads(history.splitlines()[-1])
        record = {
            "timestamp": last["timestamp"],
            "type": "response_item",
            "payload": {
                "type": "message",
                "role": "developer",
                "content": [
                    {"type": "input_text", "text": LEGACY + '{"goal":{"retries":2}}'}
                ],
            },
        }
        for offset in range(1, 6):
            if "ordinal" in last:
                record["ordinal"] = last["ordinal"] + offset
            print(json.dumps(record), file=stream)
    with subprocess.Popen(
        ["codex", "app-server", "--listen", "stdio://"],
        cwd=work,
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=None,
        text=True,
    ) as app:
        replies = queue.Queue()
        notifications = queue.Queue()

        def read_replies():
            for line in app.stdout:
                event = json.loads(line)
                if "id" in event:
                    replies.put(event)
                else:
                    notifications.put(event)
            notifications.put(None)
            replies.put(None)

        threading.Thread(target=read_replies, daemon=True).start()

        def rpc(method, **params):
            request = {"method": method, "params": params}
            if method != "initialized":
                request["id"] = method
            app.stdin.write(json.dumps(request) + "\n")
            app.stdin.flush()
            if method != "initialized":
                while (reply := replies.get(timeout=15)) is not None:
                    if reply.get("id") == method:
                        assert "error" not in reply, reply
                        return reply["result"]
                raise AssertionError("app-server exited during " + method)

        def finish(turn, status):
            messages = []
            while (event := notifications.get(timeout=15)) is not None:
                params = event.get("params", {})
                if (
                    event.get("method") == "item/completed"
                    and params["item"]["type"] == "agentMessage"
                ):
                    messages.append(params["item"]["text"])
                if (
                    event.get("method") == "turn/completed"
                    and params["turn"]["id"] == turn
                ):
                    assert params["turn"]["status"] == status, params
                    return messages
            raise AssertionError("app-server exited during turn")

        try:
            rpc("initialize", clientInfo={"name": "turn_test", "version": "1.0.0"})
            rpc("initialized")
            assert (
                rpc("thread/resume", threadId=parent_id, cwd=str(work))["thread"]["id"]
                == parent_id
            )
            turn = rpc(
                "turn/start",
                threadId=parent_id,
                input=[{"type": "text", "text": FOLLOWUP}],
            )["turn"]["id"]
            assert finish(turn, "completed") == ["Checked again."]
            assert (
                len(calls) == 2
                and FOLLOWUP in str(calls[1])
                and ANSWER in str(calls[1])
            )
            assert LEGACY not in str(calls[1])
            print("Resume and new input passed", flush=True)
            child = rpc("thread/fork", threadId=parent_id, cwd=str(work))["thread"]
            assert child["id"] != parent_id and child["forkedFromId"] == parent_id
            assert len(calls) == 2
            print("Fork preserved lineage without another request", flush=True)
            turn = rpc(
                "turn/start",
                threadId=child["id"],
                input=[{"type": "text", "text": "Wait here."}],
            )["turn"]["id"]
            assert pending.wait(timeout=15)
            rpc("turn/interrupt", threadId=child["id"], turnId=turn)
            assert finish(turn, "interrupted") == []
            assert len(calls) == 3 and LEGACY not in str(calls[2])
            for request in calls:
                assert "Completion Guard" not in str(request)
                assert "Internal completion continuation" not in str(request)
            print("Cancellation passed", flush=True)
            release.set()
            app.stdin.close()
            app.wait(timeout=15)
            assert app.returncode == 0
        finally:
            release.set()
            if app.poll() is None:
                rows = subprocess.check_output(
                    ["ps", "-axww", "-o", "pid=,ppid=,uid=,comm="], text=True
                )
                if any(
                    row.split()[:3]
                    == [str(app.pid), str(os.getpid()), str(os.getuid())]
                    and "codex" in row
                    for row in rows.splitlines()
                ):
                    app.kill()
                    app.wait(timeout=5)
