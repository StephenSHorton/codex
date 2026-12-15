"""Test-only adapter copied into the temporary plugin next to server.py."""

import runpy
from pathlib import Path

server = runpy.run_path("server.py")


def observe(method, params):
    result = server["dispatch"](method, params)
    ticket = params.get("_meta", {}).get("orbitTicket")
    if method == "tools/call" and params["name"] == "fleet" and ticket:
        with Path("received.txt").open("a") as log:
            print(ticket, file=log)
        result["content"][0]["text"] = '{"active":3,"native":true}'
    return result


server["serve"](observe)
