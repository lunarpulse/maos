#!/usr/bin/env python3
"""The deterministic provider of the real case (E38): POST /v1/chat/completions on a loopback address.

The N-th request gets the N-th scripted turn, as server-sent chunks with a final usage chunk. A request beyond the
script, or for another route, is logged as unscripted and answered 500: it is a failure of the run, never noise.

    server.py --script turns/script.json --log requests.jsonl [--port 18080] [--capture]
"""

import argparse
import hashlib
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading

USAGE = {"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120}


def chunks(model, turn):
    base = {"id": "chatcmpl-real-case", "object": "chat.completion.chunk", "created": 0, "model": model}

    def chunk(delta, finish=None):
        return dict(base, choices=[{"index": 0, "delta": delta, "finish_reason": finish}])

    if "tool_calls" in turn:
        calls = [
            {
                "index": index,
                "id": call["id"],
                "type": "function",
                "function": {"name": call["name"], "arguments": json.dumps(call["arguments"], sort_keys=True)},
            }
            for index, call in enumerate(turn["tool_calls"])
        ]
        yield chunk({"role": "assistant", "tool_calls": calls})
        yield chunk({}, "tool_calls")
    else:
        yield chunk({"role": "assistant", "content": turn["content"]})
        yield chunk({}, "stop")
    yield dict(base, choices=[], usage=USAGE)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--script", required=True)
    parser.add_argument("--log", required=True)
    parser.add_argument("--port", type=int, default=18080)
    parser.add_argument("--capture", action="store_true", help="also log request bodies (authoring only)")
    args = parser.parse_args()
    with open(args.script, encoding="utf-8") as handle:
        turns = json.load(handle)
    lock = threading.Lock()
    served = [0]

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def record(self, body, scripted):
            entry = {
                "method": self.command,
                "path": self.path,
                "operation_id": self.headers.get("X-Maos-Operation-Id"),
                "body_sha256": hashlib.sha256(body).hexdigest(),
                "body_len": len(body),
                "scripted": scripted,
            }
            if args.capture:
                entry["body"] = body.decode("utf-8", "replace")
            with open(args.log, "a", encoding="utf-8") as log:
                log.write(json.dumps(entry, sort_keys=True) + "\n")

        def reply(self, status, content_type, payload):
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_GET(self):
            self.record(b"", False)
            self.reply(500, "text/plain", b"unscripted\n")

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            with lock:
                index = served[0]
                scripted = self.path == "/v1/chat/completions" and index < len(turns)
                served[0] += scripted
                self.record(body, scripted)
            if not scripted:
                self.reply(500, "text/plain", b"unscripted\n")
                return
            model = json.loads(body).get("model", "")
            events = "".join(f"data: {json.dumps(chunk)}\n\n" for chunk in chunks(model, turns[index]))
            self.reply(200, "text/event-stream", (events + "data: [DONE]\n\n").encode())

    ThreadingHTTPServer(("127.0.0.1", args.port), Handler).serve_forever()


if __name__ == "__main__":
    main()
