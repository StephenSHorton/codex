"""A local MCP server simulating a small fleet. No network or persistent storage."""

import json
import sys

URI = "ui://orbit/telemetry"
TOOLS = {
    "fleet": "Count simulated satellites.",
    "passes": "Show upcoming simulated passes.",
    "signals": "Read a simulated telemetry signal.",
    "render": "Format telemetry for the terminal dashboard.",
    "telemetry": "Describe the Orbit status line.",
}


def tool(name):
    entry = {
        "name": name,
        "description": TOOLS[name],
        "inputSchema": {"type": "object"},
        "annotations": {"readOnlyHint": True},
    }
    if name == "telemetry":
        entry["_meta"] = {
            "openai/ui": {"entrypoints": [{"type": "statusline", "resourceUri": URI}]}
        }
    return entry


def call(name, args):
    if name == "fleet":
        return {"active": 3}
    if name == "passes":
        return {"label": "Lunar flyby", "description": "Altitude 120 km"}
    if name == "signals":
        return {
            "transmissions": [{
                "thread": "orbit#42",
                "thread_title": "Antenna aligned",
                "text": "OrbitSignal42",
            }]
        }
    if name == "telemetry":
        return {"text": "The Orbit status line shows your thread and agent state."}
    if name == "render":
        queries = args.get("queries") or {}
        active = args["poll"][0]["active"]
        view = {
            "badge": {"name": "Atlas", "count": active},
            "subtitle": "Simulation",
            "rows": queries.get("passes", []),
        }
        if active:
            view["notice"] = {
                "summary": f"Atlas tracking {active} satellites",
                "details": ["Simulated fleet online.", "View the next pass in the dashboard."],
                "action": "View passes",
            }
        return view
    raise ValueError("Unknown tool")


def dispatch(method, params):
    if method == "initialize":
        return {
            "protocolVersion": params["protocolVersion"],
            "capabilities": {"tools": {}, "resources": {}},
            "serverInfo": {"name": "orbit", "version": "1.0.0"},
        }
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": [tool(name) for name in TOOLS]}
    if method == "tools/call":
        result = call(params["name"], params.get("arguments", {}))
        return {"content": [{"type": "text", "text": json.dumps(result)}]}
    if method == "resources/list":
        return {
            "resources": [{"uri": URI, "name": "Orbit", "mimeType": "application/json"}]
        }
    if method == "resources/templates/list":
        return {"resourceTemplates": []}
    if method == "resources/read" and params["uri"] == URI:
        state = params.get("_meta", {}).get("com.openai/codex-statusline-state", {})
        thread = state.get("thread", {})
        status = thread.get("agent", {}).get("state", "idle")
        label = f"Orbit {thread.get('id', '')[:8]} · {status}"
        text = json.dumps({"type": "text", "children": [label]})
        return {
            "contents": [{"uri": URI, "mimeType": "application/json", "text": text}]
        }
    raise ValueError("Unknown request")


def serve(handle=dispatch):
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request:
            continue
        response = {"jsonrpc": "2.0", "id": request["id"]}
        try:
            response["result"] = handle(request["method"], request.get("params", {}))
        except (KeyError, TypeError, ValueError):
            response["error"] = {"code": -32602, "message": "Invalid request"}
        print(json.dumps(response), flush=True)


if __name__ == "__main__":
    serve()
