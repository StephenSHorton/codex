"""Read-only example plugin for the local terminal extension smoke test."""

import json
import sys

for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    method = request["method"]
    params = request.get("params", {})
    result = {}
    if method == "initialize":
        result = {
            "protocolVersion": params["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "demo", "version": "1.0.0"},
        }
    elif method == "tools/list":
        result = {
            "tools": [
                {"name": name, "description": "Demo", "inputSchema": {"type": "object"}}
                for name in ("counts", "render")
            ]
        }
    elif method == "tools/call":
        data = (
            {"n": 3}
            if params["name"] == "counts"
            else {
                "badge": {
                    "name": "Example",
                    "count": params["arguments"]["poll"][0]["n"],
                }
            }
        )
        result = {"content": [{"type": "text", "text": json.dumps(data)}]}
    print(
        json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}),
        flush=True,
    )
