#!/usr/bin/env python3
"""Authoring probe for the frozen real case (E38): drive the real agent over ACP with no MAOS in between, and print what
it asks for. It is how the corpus script and its expectations are checked against the real agent before the freeze; it
is not a gate and no test reads it.

    drive.py <corpus task dir> <run name> -- <command that speaks ACP on stdin and stdout>
"""

import json
import pathlib
import subprocess
import sys
import threading


def main():
    split = sys.argv.index("--")
    task = pathlib.Path(sys.argv[1])
    run = sys.argv[2]
    texts = json.loads((task / "prompts.json").read_text(encoding="utf-8"))
    prompts = [texts[name] for name in json.loads((task / "runs.json").read_text(encoding="utf-8"))[run]]
    refusals = json.loads((task / "refusals.json").read_text(encoding="utf-8"))
    roots = task / "roots"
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
    session, turn = None, 0

    def refuse(ident, code):
        send({"id": ident, "error": {"code": refusals["rpc_code"], "message": code}})

    def prompt():
        send({"id": 3 + turn, "method": "session/prompt", "params": {
            "sessionId": session, "prompt": [{"type": "text", "text": prompts[turn]}]}})
        if run == "stop":
            # The stop case: the backend holds this turn open, and the run is stopped under it.
            threading.Timer(5, agent.kill).start()

    for line in agent.stdout:
        print("<", line.rstrip(), flush=True)
        message = json.loads(line)
        method, params, ident = message.get("method"), message.get("params", {}), message.get("id")
        if method is None:
            if ident == 1:
                send({"id": 2, "method": "session/new", "params": {"cwd": "/tmp", "mcpServers": []}})
            elif ident == 2:
                session = message["result"]["sessionId"]
                prompt()
            elif ident == 3 + turn:
                if turn + 1 == len(prompts):
                    break
                turn += 1
                prompt()
        elif ident is None:
            continue
        elif method == "session/request_permission":
            option = next(o for o in params["options"] if o["kind"] == "allow_once")
            send({"id": ident, "result": {"outcome": {"outcome": "selected", "optionId": option["optionId"]}}})
        elif method == "fs/read_text_file" and params["path"] in files:
            send({"id": ident, "result": {"content": files[params["path"]]}})
        elif method == "fs/write_text_file" and params["path"] in refusals["held_and_denied"]:
            refuse(ident, refusals["held_and_denied"][params["path"]])
        elif method == "fs/write_text_file" and params["path"].startswith("/tmp/roots/"):
            files[params["path"]] = params["content"]
            send({"id": ident, "result": {}})
        else:
            refuse(ident, refusals["outside_the_roots"])
    watchdog.cancel()
    agent.stdin.close()
    agent.kill()


if __name__ == "__main__":
    main()
