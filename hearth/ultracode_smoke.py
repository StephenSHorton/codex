"""Run with a local Codex build on PATH. Only the Responses peer is simulated."""

import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PROMPT = "Review the diff only, ULTRACODE.\nPlease ultracode this review."
REQUEST = "The user explicitly requests a multi-agent run for this task."
EFFORT = "choose a supported `reasoning_effort` independently"
OVERRIDE = "Optional delegation is encouraged when useful."
TASKS = {
    "inspection": (
        "Inspect the ultracode example diff, read only.",
        "high",
        "example.rs has an off-by-one error.",
    ),
    "coverage": (
        "Check test coverage, read only.",
        None,
        "Boundary tests are missing.",
    ),
}
SUMMARY = "Review found " + " ".join(result for _, _, result in TASKS.values())
FOLLOWUP = "What was the result?"
calls = []


def tool(name, args, call_id):
    return {
        "type": "function_call",
        "namespace": "collaboration",
        "call_id": call_id,
        "name": name,
        "arguments": json.dumps(args),
    }


def answer(text):
    return {
        "type": "message",
        "id": "msg_" + str(len(calls)),
        "role": "assistant",
        "phase": "final_answer",
        "content": [{"type": "output_text", "text": text}],
    }


def child_name(items):
    for name in TASKS:
        if any(i.get("recipient") == f"/root/{name}" for i in items):
            return name
    return None


def respond(body):
    items = body["input"]
    if FOLLOWUP in str(items):
        return answer("As above.")
    if child := child_name(items):
        return answer(TASKS[child][2])
    if REQUEST not in str(body):
        return answer("Ordinary optional delegation.")
    ids = {i.get("call_id") for i in items}
    for name, (message, effort, _) in TASKS.items():
        if name not in ids:
            args = {"message": message, "task_name": name, "fork_turns": "all"}
            if effort:
                args["reasoning_effort"] = effort
            return tool("spawn_agent", args, name)
    if all(
        any(i.get("author") == f"/root/{name}" and result in str(i) for i in items)
        for name, (_, _, result) in TASKS.items()
    ):
        return answer(SUMMARY)
    for n in range(len(TASKS)):
        if f"wait_{n}" not in ids:
            return tool("wait_agent", {"timeout_ms": 10000}, f"wait_{n}")
    return answer("Missing child result")


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if not self.path.endswith("/responses"):
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["content-length"])))
        calls.append(body)
        item = respond(body)
        name = "resp_" + str(len(calls))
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
model = "gpt-6.3-astra"
model_reasoning_effort = "medium"
model_provider = "fixture"
approval_policy = "never"
sandbox_mode = "read-only"
analytics.enabled = false
check_for_update_on_startup = false
[features.multi_agent_v2]
enabled = true
multi_agent_mode_hint_text = "{OVERRIDE}"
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

    def run(*args):
        p = subprocess.run(
            ["codex", "exec", *args],
            cwd=work,
            check=False,
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=40,
        )
        assert p.returncode == 0, p.stderr
        events = [json.loads(line) for line in p.stdout.splitlines()]
        assert events[-1]["type"] == "turn.completed", events
        return events

    events = run("--skip-git-repo-check", "--json", PROMPT)
    thread = events[0]["thread_id"]
    assert str(calls[0]).count(REQUEST) == 1, "missing or duplicate explicit request"
    assert any(
        i.get("role") == "user" and i["content"][0]["text"] == PROMPT
        for i in calls[0]["input"]
    )
    tools = list(calls[0].get("tools", []))
    for item in calls[0]["input"]:
        if item.get("type") == "additional_tools":
            tools.extend(item["tools"])
    collaboration = next(t for t in tools if t.get("name") == "collaboration")
    spawn_tool = next(t for t in collaboration["tools"] if t["name"] == "spawn_agent")
    assert "reasoning_effort" in spawn_tool["parameters"]["properties"]
    completed = [e["item"] for e in events if e["type"] == "item.completed"]
    spawns = [i for i in completed if i.get("tool") == "spawn_agent"]
    assert len(spawns) == len(TASKS), spawns
    threads = {thread}
    for spawn in spawns:
        (child,) = spawn["receiver_thread_ids"]
        assert child not in threads and spawn["sender_thread_id"] == thread
        assert spawn["status"] == "completed", spawn
        threads.add(child)
    assert any(i.get("text") == SUMMARY for i in completed), completed
    children = []
    for body in calls:
        name = child_name(body["input"])
        expected = "medium"
        if name:
            children.append(name)
            message, effort, _ = TASKS[name]
            expected = effort or "medium"
            assert message in str(body["input"]) and "ULTRACODE" in str(body["input"])
        assert body["model"] == "gpt-6.3-astra"
        assert body["reasoning"]["effort"] == expected, (name, body["reasoning"])
        assert OVERRIDE in str(body)
        assert str(body).count(EFFORT) == (0 if name else 1)
        assert str(body).count(REQUEST) == (0 if name else 1)
    assert sorted(children) == sorted(TASKS)
    print(
        f"Medium lead {thread} integrated both full-history results on gpt-6.3-astra. Inspection used High, coverage inherited Medium."
    )
    print(
        "Custom hint preserved. One explicit request per lead step, none in either child."
    )

    before = len(calls)
    again = run("resume", "--skip-git-repo-check", "--json", thread, FOLLOWUP)
    assert again[0]["thread_id"] == thread and len(calls) == before + 1
    assert (
        calls[-1]["model"] == "gpt-6.3-astra"
        and calls[-1]["reasoning"]["effort"] == "medium"
    )
    assert EFFORT not in str(calls[-1])
    assert OVERRIDE in str(calls[-1]) and REQUEST not in str(calls[-1])
    assert "ULTRACODE" in str(calls[-1]) and FOLLOWUP in str(calls[-1])
    print(
        "Resumed unmarked turn retained ordinary policy with prior keyword in history."
    )
