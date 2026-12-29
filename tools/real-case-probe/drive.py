#!/usr/bin/env python3
"""Authoring probe for the frozen real case (E38): drive the real agent over ACP with no MAOS in between, and print what
it asks for. It is how the corpus script and its expectations are checked against the real agent before the freeze; it
is not a gate and no test reads it.

    drive.py <prompt file> <roots dir> -- <command that speaks ACP on stdin and stdout>
"""

import json
import pathlib
import subprocess
import sys
import threading


def main():
    split = sys.argv.index("--")
    prompt = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
    roots = pathlib.Path(sys.argv[2])
    files = {f"/tmp/roots/{path.relative_to(roots)}": path.read_text() for path in roots.rglob("*") if path.is_file()}
    agent = subprocess.Popen(sys.argv[split + 1 :], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    watchdog = threading.Timer(90, agent.kill)
    watchdog.start()

    def send(message):
        print(">", json.dumps(message), flush=True)
        agent.stdin.write(json.dumps(dict(message, jsonrpc="2.0")) + "\n")
        agent.stdin.flush()

    send({"id": 1, "method": "initialize", "params": {
        "protocolVersion": 1,
        "clientCapabilities": {"fs": {"readTextFile": True, "writeTextFile": True}},
        "clientInfo": {"name": "maos", "version": "0"},
    }})
    for line in agent.stdout:
        print("<", line.rstrip(), flush=True)
        message = json.loads(line)
        method, params, ident = message.get("method"), message.get("params", {}), message.get("id")
        if method is None:
            if ident == 1:
                send({"id": 2, "method": "session/new", "params": {"cwd": "/tmp", "mcpServers": []}})
            elif ident == 2:
                send({"id": 3, "method": "session/prompt", "params": {
                    "sessionId": message["result"]["sessionId"], "prompt": [{"type": "text", "text": prompt}]}})
            elif ident == 3:
                break
        elif ident is None:
            continue
        elif method == "session/request_permission":
            option = next(o for o in params["options"] if o["kind"] == "allow_once")
            send({"id": ident, "result": {"outcome": {"outcome": "selected", "optionId": option["optionId"]}}})
        elif method == "fs/read_text_file" and params["path"] in files:
            send({"id": ident, "result": {"content": files[params["path"]]}})
        elif method == "fs/write_text_file" and params["path"].startswith("/tmp/roots/"):
            files[params["path"]] = params["content"]
            send({"id": ident, "result": {}})
        else:
            send({"id": ident, "error": {"code": -32602, "message": "outside the granted roots"}})
    watchdog.cancel()
    agent.stdin.close()
    agent.kill()


if __name__ == "__main__":
    main()
