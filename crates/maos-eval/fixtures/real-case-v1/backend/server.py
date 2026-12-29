#!/usr/bin/env python3
"""The deterministic provider of the real case (E38): POST /v1/chat/completions on a loopback address.

The turn is chosen by the conversation, not by arrival order, so a request the Host refuses does not shift the script:
the last user message names the conversation and the assistant messages after it count the turns taken. A turn is a
tool call, a text, or `hold` (the headers and the first chunk, then nothing until the caller goes away). A request with
no turn, or for another route, is logged as unscripted and answered 500: it is a failure of the run, never noise.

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


def text(content):
    """A message content as sent: a string, or the text of its parts."""
    if isinstance(content, str):
        return content
    return "".join(part.get("text", "") for part in content or [])


def pick(conversations, body):
    """The turn for this request, or None when the script has none."""
    messages = json.loads(body)["messages"]
    last = max(i for i, message in enumerate(messages) if message["role"] == "user")
    turns = conversations.get(text(messages[last]["content"]), [])
    taken = sum(message["role"] == "assistant" for message in messages[last + 1 :])
    return turns[taken] if taken < len(turns) else None


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--script", required=True)
    parser.add_argument("--log", required=True)
    parser.add_argument("--port", type=int, default=18181)
    parser.add_argument("--capture", action="store_true", help="also log request bodies (authoring only)")
    args = parser.parse_args()
    with open(args.script, encoding="utf-8") as handle:
        conversations = {entry["prompt"]: entry["turns"] for entry in json.load(handle)["conversations"]}
    lock = threading.Lock()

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
            turn = pick(conversations, body) if self.path == "/v1/chat/completions" else None
            with lock:
                self.record(body, turn is not None)
            if turn is None:
                self.reply(500, "text/plain", b"unscripted\n")
                return
            model = json.loads(body).get("model", "")
            if "hold" in turn:
                self.hold(model)
                return
            events = "".join(f"data: {json.dumps(chunk)}\n\n" for chunk in chunks(model, turn))
            self.reply(200, "text/event-stream", (events + "data: [DONE]\n\n").encode())

        def hold(self, model):
            first = next(chunks(model, {"content": ""}))
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            self.wfile.write(f"data: {json.dumps(first)}\n\n".encode())
            self.wfile.flush()
            self.rfile.read(1)

    ThreadingHTTPServer(("127.0.0.1", args.port), Handler).serve_forever()


if __name__ == "__main__":
    main()
