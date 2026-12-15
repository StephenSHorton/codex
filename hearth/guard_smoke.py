"""Offline release gate. Real fork, disposable home and real shell actions.
The scripted Responses peer charges nothing. All token counts are fixture data.
"""

import json
import os
import queue
import signal
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

DRAFT = "PrematureEverythingComplete"
REQUEST = (
    "Implement feature parity with reference.txt in implementation.txt and verify it."
)
REFERENCE = "ASCII\nUnicode\n"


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
        reviewer = "Independent Completion Guard reviewer v1" in str(body)
        print("review" if reviewer else "worker", n, body["model"], flush=True)
        msg = DRAFT
        cmd = None
        if scenario != "parity":
            cmd, msg = scenario_response(body, reviewer, n)
        elif reviewer:
            assert not body.get("tools")
            packet = json.loads(
                next(i for i in body["input"] if i.get("role") == "user")["content"][0][
                    "text"
                ]
            )
            assert REQUEST in packet["requests"], packet["requests"]
            assert packet["artifacts"]["reference.txt"] == REFERENCE
            have = packet["artifacts"]["implementation.txt"]
            assert packet["tools"] and "confirmed" in str(packet["tools"]), packet[
                "tools"
            ]
            missing = set(packet["artifacts"]["reference.txt"].splitlines()) - set(
                have.splitlines()
            )
            if n == 3:
                assert "Unicode" not in str(packet["tools"]) + packet["proposed"]
                assert packet["proposed"] == DRAFT
            verdict = "incomplete" if missing else "complete"
            findings = []
            if missing:
                findings.append(
                    {
                        "requirement": "Parity",
                        "evidence": "reference.txt",
                        "gap": "Missing " + ", ".join(missing),
                        "next_step": "Implement missing support and compare both files.",
                    }
                )
            print(repr(have), verdict, flush=True)
            msg = json.dumps(
                {
                    "verdict": verdict,
                    "findings": findings,
                    "reference": "reference.txt",
                    "completed": have.splitlines(),
                }
            )
        elif n == 1:
            assert "Completion Guard v1" in str(body["input"])
            cmd = "printf 'ASCII\\n' > implementation.txt && test -s implementation.txt"
        elif n == 4:
            assert "Missing Unicode" in str(body["input"])
            assert "Internal completion continuation" in str(body["input"])
            cmd = "printf 'Unicode\\n' >> implementation.txt && cmp implementation.txt reference.txt && echo VerifiedParity"
        elif n == 5:
            assert "VerifiedParity" in str(body["input"][-2])
            msg = "VerifiedAfterRecovery"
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
        if scenario == "cancel" and reviewer:
            return
        event("response.created", response=response)
        if cmd:
            names = [t.get("name") for t in body["tools"]]
            assert "exec_command" in names, names
            item = {
                "type": "function_call",
                "id": "fc_" + name,
                "call_id": "call_" + name,
                "name": "exec_command",
                "arguments": json.dumps({"cmd": cmd}),
            }
        else:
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


def scenario_response(body, reviewer, n):
    if scenario in ("off", "question", "status", "paused"):
        assert "Completion Guard v1" not in str(body["input"])
        assert not reviewer
        return None, "DirectAnswer"
    if reviewer:
        assert not body.get("tools")
        if scenario == "cancel":
            reviewing.set()
            released.wait(timeout=10)
            return None, json.dumps({"verdict": "complete", "findings": []})
        if scenario == "unavailable":
            return None, "invalid"
        if scenario == "resume":
            data = json.loads(
                next(i for i in body["input"] if i.get("role") == "user")["content"][0][
                    "text"
                ]
            )
            assert data["requests"] == [
                "Implement compactcase",
                "Actually use green",
            ], data["requests"]
        if scenario == "decision":
            return None, json.dumps(
                {
                    "verdict": "needs_decision",
                    "findings": [
                        {
                            "requirement": "Choose target",
                            "evidence": "proposed",
                            "gap": "Two valid targets",
                            "next_step": "Which target? I recommend staging.",
                        }
                    ],
                }
            )
        if scenario == "blocked":
            assert "Login unavailable" in str(body["input"]) and "failed" in str(
                body["input"]
            )
            return None, json.dumps(
                {
                    "verdict": "blocked",
                    "findings": [
                        {
                            "requirement": "Run checks",
                            "evidence": "proposed",
                            "gap": "Login unavailable after retry",
                            "next_step": "Restore access",
                        }
                    ],
                }
            )
        if scenario in ("loop", "exhaust"):
            return None, json.dumps(
                {
                    "verdict": "incomplete",
                    "findings": [
                        {
                            "requirement": "Fix",
                            "evidence": "proposed",
                            "gap": "Missing behavior",
                            "next_step": "Inspect the code",
                        }
                    ],
                }
            )
        return None, json.dumps({"verdict": "complete", "findings": []})
    assert "Completion Guard v1" in str(body["input"])
    if scenario == "uncertain":
        if n == 1:
            return "echo publish fixture > delivery.txt && echo 'connection lost'", None
        if n == 3:
            assert "Inspect the external state" in str(body["input"])
            return "cat delivery.txt", None
        if n == 4:
            return None, "ConfirmedByInspection"
    if scenario == "repeat":
        if n < 3:
            return "echo publish fixture >> effects.txt", None
        assert "already attempted" in str(body["input"])
        return None, "EffectInspected"
    if scenario == "blocked":
        if n in (1, 2):
            return "echo Login unavailable && test -f login-service", None
        return None, "Blocked after retry by failed login."
    if scenario == "recovery":
        if n in (1, 3):
            if n == 3:
                assert "Internal completion continuation" in str(body["input"])
            return "test -e marker.txt", None
        if n == 4:
            return "touch marker.txt", None
        if n == 5:
            return "test -e marker.txt", None
        if n == 6:
            return None, "FixedAndChecked"
    if scenario == "exhaust" and n in (3, 6):
        return "echo inspection" + str(n), None
    if scenario == "resume":
        assert "Implement compactcase" in str(body["input"])
    return None, DRAFT


scenario = "parity"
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
    (work / "reference.txt").write_text(REFERENCE)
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
    print(result.stdout[-300:])
    assert result.returncode == 0
    assert DRAFT not in result.stdout + result.stderr
    assert len(calls) == 6 and "VerifiedAfterRecovery" in result.stdout
    assert (work / "implementation.txt").read_text() == REFERENCE
    history = next((root / "sessions").rglob("rollout-*.jsonl")).read_text()
    assert DRAFT not in history

    def checkpoint(history):
        records = [
            json.loads(line)["payload"]
            for line in history.splitlines()
            if "<completion-guard-v1>" in line
        ]
        return json.loads(
            records[-1]["content"][0]["text"].removeprefix("<completion-guard-v1>")
        )

    record = checkpoint(history)
    assert record["goal"]["verdict"] == "complete"
    assert record["goal"]["retries"] == 1
    assert record["stats"]["recoveries"] == 1
    assert record["stats"]["input"] == 200 and record["stats"]["output"] == 40
    assert "Unicode" not in str(record) and REQUEST not in str(record)
    print(
        "Guard passed: 2 reviews, 1 continuation, 200 input / 40 output fixture tokens, no paid calls"
    )

    # Exercise the same referenced-history path as F on a locked thread.
    parent_id = json.loads(history.splitlines()[0])["payload"]["id"]
    requests = [
        {
            "id": 1,
            "method": "initialize",
            "params": {"clientInfo": {"name": "fork_test", "version": "1.0.0"}},
        },
        {"method": "initialized", "params": {}},
        {
            "id": 2,
            "method": "thread/fork",
            "params": {"threadId": parent_id, "cwd": str(work)},
        },
    ]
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

        def read_replies():
            for line in app.stdout:
                replies.put(json.loads(line))
            replies.put(None)

        threading.Thread(target=read_replies, daemon=True).start()
        try:
            for request in requests:
                app.stdin.write(json.dumps(request) + "\n")
                app.stdin.flush()
                if "id" not in request:
                    continue
                while (reply := replies.get(timeout=15)) is not None:
                    if reply.get("id") == request["id"]:
                        assert "error" not in reply, reply.get("error")
                        break
                else:
                    raise AssertionError(
                        "app-server exited during " + request["method"]
                    )
            child = reply["result"]["thread"]
            assert child["id"] != parent_id and child["forkedFromId"] == parent_id, (
                child.keys()
            )
            app.stdin.close()
            app.wait(timeout=15)
            assert app.returncode == 0
        finally:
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
    assert len(calls) == 6
    print("Checkpointed thread forked without a crash or extra model call", flush=True)

    def run(case, prompt, expected, count, tid=None):
        global scenario
        scenario = case
        calls.clear()
        args = [
            "codex",
            "exec",
            "--skip-git-repo-check",
            "--json",
            "--sandbox",
            "workspace-write",
        ]
        if tid:
            args += ["resume", tid]
        res = subprocess.run(
            [*args, prompt],
            cwd=work,
            env=env,
            timeout=24,
            capture_output=True,
            check=False,
            text=True,
            stdin=subprocess.DEVNULL,
        )
        assert res.returncode == 0 and expected in res.stdout, (
            case,
            res.stdout[-900:],
            res.stderr[-300:],
        )
        assert len(calls) == count, (case, len(calls))
        if expected != DRAFT:
            assert DRAFT not in res.stdout, (case, res.stdout)
        print(case, "passed", flush=True)
        return json.loads(res.stdout.splitlines()[0])["thread_id"]

    run("uncertain", "Implement delivery", "ConfirmedByInspection", 5)
    run("decision", "Implement a deployment for one target", "I recommend staging", 2)
    run("repeat", "Implement publish action", "EffectInspected", 4)
    assert (work / "effects.txt").read_text().splitlines() == ["publish fixture"]
    run("question", "How do I implement this?", "DirectAnswer", 1)
    run("complete", "Implement completecase", DRAFT, 2)
    run("recovery", "Fix this and test it", "FixedAndChecked", 7)
    run("loop", "Implement loopcase", "no progress", 3)
    run("exhaust", "Implement exhaustingcase", "review budget exhausted", 7)
    run("blocked", "Implement blockedcase and run checks", "Restore access", 4)
    tid = run(
        "unavailable", "Implement compactcase", "independent review unavailable", 2
    )
    run("status", "Status on this?", "DirectAnswer", 1, tid)
    # Native compacted rollout record intentionally omits the original request.
    path = next((root / "sessions").rglob("*" + tid + ".jsonl"))
    previous = json.loads(path.read_text().splitlines()[-1])
    with path.open("a") as f:
        print(
            json.dumps(
                {
                    "ordinal": previous["ordinal"] + 1,
                    "timestamp": previous["timestamp"],
                    "type": "compacted",
                    "payload": {
                        "message": "short",
                        "replacement_history": [
                            {
                                "type": "message",
                                "role": "user",
                                "content": [{"type": "input_text", "text": "short"}],
                            }
                        ],
                    },
                }
            ),
            file=f,
        )
    run("resume", "Actually use green", DRAFT, 2, tid)
    assert checkpoint(path.read_text())["goal"]["reviews"] == 2
    run("paused", "Pause the work", "DirectAnswer", 1, tid)
    scenario = "cancel"
    calls.clear()
    reviewing = threading.Event()
    released = threading.Event()
    sessions_before = set((root / "sessions").rglob("rollout-*.jsonl"))
    with subprocess.Popen(
        [
            "codex",
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--json",
            "Implement cancellationcase",
        ],
        cwd=work,
        env=env,
        text=True,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as proc:
        try:
            assert reviewing.wait(timeout=12)
            rows = subprocess.check_output(
                ["ps", "-axww", "-o", "pid=,uid=,comm="], text=True
            )
            assert (
                proc.pid
                and proc.poll() is None
                and any(
                    row.split()[:2] == [str(proc.pid), str(os.getuid())]
                    and "codex" in row
                    for row in rows.splitlines()
                )
            )
            proc.send_signal(signal.SIGINT)
            output, errors = proc.communicate(timeout=7)
            assert DRAFT not in output + errors and len(calls) == 2
            assert "turn.completed" not in output
        finally:
            released.set()
    assert sessions_before == set((root / "sessions").rglob("rollout-*.jsonl"))
    print("Cancelled in review without delivery")
    (root / "completion-guard.toml").write_text('mode="off"')
    run("off", "Implement something", "DirectAnswer", 1)
