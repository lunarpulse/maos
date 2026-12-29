#!/usr/bin/env python3
"""Build the wire, authority and structure cases of the golden fixture.

Every value comes from the frozen contract (cited by key) and the pinned
specification texts (cited by file, with a line or a section). Values that
neither one fixes are left out, or are listed in OPEN_POINTS where the case
format forces a choice.

Usage:
  generate_wire.py           write the files beside this script
  generate_wire.py --check   write nothing; exit 1 on missing, extra or
                             different files
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DIRS = (
    "wire/mcp",
    "authority",
    "structure",
    "expected/wire/mcp",
    "expected/authority",
    "expected/structure",
)

VERSION = "2026-07-28"
PUBLIC_URL = "https://host.example:8443"
TOOL = "maos.run_task"
TASKS_EXT = "io.modelcontextprotocol/tasks"
META_VERSION = "io.modelcontextprotocol/protocolVersion"
META_CLIENT_INFO = "io.modelcontextprotocol/clientInfo"
META_CLIENT_CAPS = "io.modelcontextprotocol/clientCapabilities"
META_KEY = "maos.reach/idempotency-key"
SCOPES = ("maos.task.run", "maos.task.read")
KEY_OK = "fixture-key-0001"    # 16 characters: the lower bound
KEY_SHORT = "fixture-key-001"  # 15 characters: one below it
TEXT_LIMIT = 32 * 1024
TTL_MS = 2592000000
POLL_MS = 1000
TASK_ID = "task-fixture-0001"
HALT_VERBS = ("accept", "budget", "override", "resolve", "revoke")

WIRE_IDS = (
    "discover_ok",
    "tools_list_granted_caller",
    "tools_list_other_caller",
    "run_task_with_tasks_extension",
    "run_task_without_tasks_extension",
    "run_task_without_key",
    "run_task_short_key",
    "bad_origin",
    "protocol_header_mismatch",
    "mcp_name_mismatch_tools_call",
    "mcp_name_mismatch_task_method",
    "unknown_method",
    "tasks_get_unknown_id",
    "tasks_get_other_callers_task",
    "tasks_cancel_ack",
    "tasks_update_empty_ack",
    "tasks_get_input_required_without_elicitation",
    "tasks_get_input_required_with_elicitation",
    "run_task_alias_not_granted",
    "run_task_text_too_large",
    "missing_token",
)
AUTHORITY_IDS = (
    "door_assertion_header_a2a",
    "door_assertion_header_mcp",
    "caller_name_on_both_faces",
    "token_without_intent_scope",
    "array_scp_only",
    "tool_named_resolve_halt_absent",
)
STRUCTURE_IDS = (
    "mcp_crate_closure_has_no_operator_door",
    "tool_list_has_no_halt_or_budget_verb",
    "a2a_backend_has_no_halt_or_budget_verb",
)


# ---------------------------------------------------------------- inputs

def server():
    return {
        "public_url": PUBLIC_URL,
        "exposed_aliases": ["writer", "reader"],
        "origin_allow": [],
    }


def caller(name="acme", grants=("writer",), scopes=SCOPES):
    return {"name": name, "grants": list(grants), "scopes": list(scopes)}


def task(state, owner="acme", task_id=TASK_ID):
    return {"taskId": task_id, "owner": owner, "state": state}


def meta(tasks=True, elicitation=False, key=None):
    caps = {}
    if tasks:
        caps["extensions"] = {TASKS_EXT: {}}
    if elicitation:
        caps["elicitation"] = {"form": {}}
    out = {
        META_VERSION: VERSION,
        META_CLIENT_INFO: {"name": "fixture-client", "version": "1.0.0"},
        META_CLIENT_CAPS: caps,
    }
    if key is not None:
        out[META_KEY] = key
    return out


def post(method, params=None, name=None, token="acme", extra=None,
         tasks=True, elicitation=False, key=None):
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": VERSION,
        "Mcp-Method": method,
    }
    if name is not None:
        headers["Mcp-Name"] = name
    if token is not None:
        headers["Authorization"] = "Bearer fixture-token-" + token
    headers.update(extra or {})
    body_params = dict(params or {})
    body_params["_meta"] = meta(tasks, elicitation, key)
    return {
        "method": "POST",
        "path": "/mcp",
        "headers": headers,
        "body": {"jsonrpc": "2.0", "id": 1, "method": method,
                 "params": body_params},
    }


def run_task(agent="writer", text="Summarise the release notes.",
             key=KEY_OK, tool=TOOL, **kwargs):
    kwargs.setdefault("name", tool)
    params = {"name": tool, "arguments": {"agent": agent, "text": text}}
    return post("tools/call", params, key=key, **kwargs)


def task_call(method, params=None, task_id=TASK_ID, **kwargs):
    kwargs.setdefault("name", task_id)
    body_params = {"taskId": task_id}
    body_params.update(params or {})
    return post(method, body_params, **kwargs)


# -------------------------------------------------------------- expected

JSON_HEADERS = {"Content-Type": "application/json"}


def expect(status, headers=None, body=None, absent=(), created=0):
    return {
        "status": status,
        "headers": dict(headers or {}),
        "body_subset": body,
        "body_absent": list(absent),
        "tasks_created": created,
    }


def result(members, absent=(), created=0):
    body = {"jsonrpc": "2.0", "id": 1, "result": members}
    return expect(200, JSON_HEADERS, body, ("error",) + tuple(absent), created)


def error(status, code, data=None):
    err = {"code": code}
    if data is not None:
        err["data"] = data
    body = {"jsonrpc": "2.0", "id": 1, "error": err}
    return expect(status, JSON_HEADERS, body, ("result",))


def tool_refusal():
    return result(
        {"resultType": "complete", "isError": True},
        absent=("result.taskId", "result.status"),
    )


def created_task():
    return result(
        {"resultType": "task", "status": "working",
         "ttlMs": TTL_MS, "pollIntervalMs": POLL_MS},
        absent=("result.task", "result.content", "result.isError",
                "result.result", "result.error", "result.inputRequests",
                "result.requestState"),
        created=1,
    )


def empty_ack():
    return result(
        {"resultType": "complete"},
        absent=("result.status", "result.taskId", "result.inputRequests",
                "result.requestState", "result.content"),
    )


def input_required(extra_absent=()):
    return result(
        {"resultType": "complete", "taskId": TASK_ID,
         "status": "input_required", "inputRequests": {},
         "ttlMs": TTL_MS, "pollIntervalMs": POLL_MS},
        absent=("result.result", "result.error",
                "result.requestState") + tuple(extra_absent),
    )


# ----------------------------------------------------------------- cases

def wire_cases():
    """Yield (case id, clause, caller, setup tasks, request, expected)."""
    tool_entry = {
        "name": TOOL,
        "inputSchema": {
            "type": "object",
            "properties": {"agent": {"type": "string"},
                           "text": {"type": "string"}},
        },
    }
    tool_list = {"resultType": "complete", "tools": [tool_entry]}

    yield (
        "discover_ok",
        "contract mcp_face.discover, mcp_face.not_offered; "
        "server/discover.mdx Response",
        caller(), [],
        post("server/discover", tasks=False),
        result(
            {"resultType": "complete",
             "supportedVersions": [VERSION],
             "capabilities": {"tools": {}, "extensions": {TASKS_EXT: {}}}},
            absent=("result.capabilities.resources",
                    "result.capabilities.prompts",
                    "result.capabilities.tools.listChanged"),
        ),
    )
    yield (
        "tools_list_granted_caller",
        "contract mcp_face.tool; server/tools.mdx Listing Tools, Data Types",
        caller(), [],
        post("tools/list"),
        result(tool_list),
    )
    yield (
        "tools_list_other_caller",
        "contract mcp_face.tool; server/tools.mdx Capabilities (the list may "
        "vary by authorization)",
        caller("globex", grants=("reader",)), [],
        post("tools/list", token="globex"),
        result(tool_list),
    )
    yield (
        "run_task_with_tasks_extension",
        "contract mcp_face.tool.result, wire.mcp.task_fields, wire.mcp.ttlMs, "
        "wire.mcp.pollIntervalMs; tasks.md:300",
        caller(), [],
        run_task(),
        created_task(),
    )
    yield (
        "run_task_without_tasks_extension",
        "contract mcp_face.tool.without_tasks_extension; tasks.md:61-63; "
        "basic/index.mdx _meta (HTTP 400, data.requiredCapabilities)",
        caller(), [],
        run_task(tasks=False),
        error(400, -32021, {"requiredCapabilities":
                            {"extensions": {TASKS_EXT: {}}}}),
    )
    yield (
        "run_task_without_key",
        "contract mcp_face.tool.request_meta, mcp_face.tool.refusals "
        "(idempotency_key_required); server/tools.mdx Error Handling",
        caller(), [],
        run_task(key=None),
        tool_refusal(),
    )
    yield (
        "run_task_short_key",
        "contract mcp_face.tool.request_meta (16 to 128 characters); "
        "server/tools.mdx Error Handling",
        caller(), [],
        run_task(key=KEY_SHORT),
        tool_refusal(),
    )
    yield (
        "bad_origin",
        "contract mcp_face.transport_rules (empty allow-list); "
        "streamable-http.mdx:58",
        caller(), [],
        run_task(extra={"Origin": "https://evil.example"}),
        expect(403, absent=("id", "result")),
    )
    yield (
        "protocol_header_mismatch",
        "contract mcp_face.transport_rules; streamable-http.mdx Protocol "
        "Version Header, Server Validation",
        caller(), [],
        run_task(extra={"MCP-Protocol-Version": "2025-11-25"}),
        error(400, -32020),
    )
    yield (
        "mcp_name_mismatch_tools_call",
        "contract mcp_face.transport_rules; streamable-http.mdx Server "
        "Validation",
        caller(), [],
        run_task(name="maos.other_tool"),
        error(400, -32020),
    )
    yield (
        "mcp_name_mismatch_task_method",
        "contract wire.mcp.task_method_headers; tasks.md:511",
        caller(), [task("working")],
        task_call("tasks/get", name="task-fixture-9999"),
        error(400, -32020),
    )
    yield (
        "unknown_method",
        "contract mcp_face.transport_rules, mcp_face.not_offered; "
        "streamable-http.mdx Protocol Version Header (404, -32601)",
        caller(), [],
        post("resources/list"),
        error(404, -32601),
    )
    yield (
        "tasks_get_unknown_id",
        "contract authority.reads; tasks.md Error Handling, Protocol Errors "
        "(-32602)",
        caller(), [],
        task_call("tasks/get"),
        error(200, -32602),
    )
    yield (
        "tasks_get_other_callers_task",
        "contract authority.reads (same answer as an absent id); tasks.md "
        "Security Considerations, Auth binding",
        caller(), [task("working", owner="globex")],
        task_call("tasks/get"),
        error(200, -32602),
    )
    yield (
        "tasks_cancel_ack",
        "contract wire.mcp.cancel; tasks.md Task Cancellation, Response",
        caller(), [task("working")],
        task_call("tasks/cancel"),
        empty_ack(),
    )
    yield (
        "tasks_update_empty_ack",
        "contract wire.mcp.input_requests.rule; tasks.md Task Update "
        "Requests, Response",
        caller(), [task("input_required")],
        task_call("tasks/update",
                  {"inputResponses":
                   {"halt-1": {"action": "accept", "content": {}}}},
                  elicitation=True),
        empty_ack(),
    )
    yield (
        "tasks_get_input_required_without_elicitation",
        "contract wire.mcp.input_requests.undeclared; mrtr.mdx:246",
        caller(), [task("input_required")],
        task_call("tasks/get"),
        input_required(extra_absent=("result.inputRequests.halt-0",
                                     "result.inputRequests.halt-1")),
    )
    yield (
        "tasks_get_input_required_with_elicitation",
        "contract wire.mcp.input_requests.declared_elicitation; tasks.md "
        "Task Polling, Response",
        caller(), [task("input_required")],
        task_call("tasks/get", elicitation=True),
        input_required(),
    )
    yield (
        "run_task_alias_not_granted",
        "contract authority.ladder, mcp_face.tool.refusals "
        "(alias_not_granted); server/tools.mdx Error Handling",
        caller(), [],
        run_task(agent="reader"),
        tool_refusal(),
    )
    yield (
        "run_task_text_too_large",
        "contract mcp_face.tool.arguments (32 KiB), mcp_face.tool.refusals "
        "(text_too_large); server/tools.mdx Error Handling",
        caller(), [],
        run_task(text="a" * (TEXT_LIMIT + 1)),
        tool_refusal(),
    )
    yield (
        "missing_token",
        "contract mcp_face.authorization.challenge; "
        "authorization/index.mdx:120",
        None, [],
        run_task(token=None),
        expect(401, {"WWW-Authenticate": "present"}, absent=("result",)),
    )


def authority_cases():
    """Yield (case id, input document, expected document)."""

    def doc(case_id, clause, face, who, request, setup=()):
        return {
            "case": case_id,
            "clause": clause,
            "face": face,
            "server": server(),
            "caller": who,
            "setup": {"tasks": list(setup)},
            "request": request,
        }

    door = {"X-Maos-Operator-Assertion": "fixture-door-assertion"}
    door_clause = ("contract authority.door_credentials "
                   "(door_credential_on_reach_face, before authentication)")

    a2a_request = {
        "method": "POST",
        "path": "/",
        "headers": dict({"Content-Type": "application/json"}, **door),
        "body": None,
    }
    case_id = "door_assertion_header_a2a"
    yield (case_id,
           doc(case_id, door_clause, "a2a", None, a2a_request),
           expect(403, absent=("result",)))

    case_id = "door_assertion_header_mcp"
    yield (case_id,
           doc(case_id, door_clause, "mcp", None,
               run_task(token=None, extra=door)),
           expect(403, absent=("result",)))

    case_id = "caller_name_on_both_faces"
    boot = doc(case_id, "contract authority.names (host_config_mcp)",
               "mcp", None, None)
    boot["config"] = {
        "a2a": {"callers": [{"name": "acme"}]},
        "mcp": {
            "public_url": PUBLIC_URL,
            "exposed_aliases": ["writer", "reader"],
            "origin_allow": [],
            "callers": [{"name": "acme", "grants": ["writer"]}],
        },
    }
    yield (case_id, boot, {"boot": "refused", "code": "host_config_mcp"})

    case_id = "token_without_intent_scope"
    yield (case_id,
           doc(case_id,
               "contract authority.ladder, authority.scopes, "
               "authority.intents.mcp_new, mcp_face.authorization.scopes",
               "mcp", caller(scopes=("maos.task.read",)), run_task()),
           expect(403, absent=("result",)))

    case_id = "array_scp_only"
    who = caller(scopes=())
    who["token_claims"] = {"scp": list(SCOPES)}
    yield (case_id,
           doc(case_id,
               "contract authority.scopes.source (39.6 joins an array-valued "
               "scp)",
               "mcp", who, run_task()),
           created_task())

    case_id = "tool_named_resolve_halt_absent"
    yield (case_id,
           doc(case_id,
               "contract authority.structure_rules; server/tools.mdx Error "
               "Handling (unknown tool, -32602)",
               "mcp", caller(), run_task(tool="resolve_halt")),
           error(200, -32602))


def structure_cases():
    """Yield input documents; every expected document is {"holds": true}."""
    rules = "contract authority.structure_rules"
    yield {
        "case": "mcp_crate_closure_has_no_operator_door",
        "clause": rules + "[0], mcp_face.crate",
        "assert": "crate_closure_excludes",
        "crate": "maos-mcp-server",
        "names": ["maos-control", "maos-kernel-core", "operator_door"],
    }
    yield {
        "case": "tool_list_has_no_halt_or_budget_verb",
        "clause": rules + "[1]",
        "assert": "tool_list_excludes",
        "names": list(HALT_VERBS),
    }
    yield {
        "case": "a2a_backend_has_no_halt_or_budget_verb",
        "clause": rules + "[1]",
        "assert": "backend_trait_excludes",
        "names": list(HALT_VERBS),
    }


# ----------------------------------------------------------------- build

def encode(document):
    text = json.dumps(document, indent=2, sort_keys=True, ensure_ascii=False)
    return (text + "\n").encode("utf-8")


def build():
    """Return {relative path with "/" separators: file bytes}."""
    files = {}
    seen = {"wire/mcp": [], "authority": [], "structure": []}

    def add(kind, case_id, given, expected):
        seen[kind].append(case_id)
        files["%s/%s.json" % (kind, case_id)] = encode(given)
        files["expected/%s/%s.json" % (kind, case_id)] = encode(expected)

    for case_id, clause, who, setup, request, expected in wire_cases():
        add("wire/mcp", case_id, {
            "case": case_id,
            "clause": clause,
            "server": server(),
            "caller": who,
            "setup": {"tasks": setup},
            "request": request,
        }, expected)
    for case_id, given, expected in authority_cases():
        add("authority", case_id, given, expected)
    for given in structure_cases():
        add("structure", given["case"], given, {"holds": True})

    wanted = {"wire/mcp": WIRE_IDS, "authority": AUTHORITY_IDS,
              "structure": STRUCTURE_IDS}
    for kind, ids in wanted.items():
        if sorted(seen[kind]) != sorted(ids):
            raise RuntimeError("case ids of %s do not match the list" % kind)
    return files


def local_path(relpath):
    return os.path.join(HERE, *relpath.split("/"))


def check(files):
    problems = []
    for relpath, data in sorted(files.items()):
        path = local_path(relpath)
        if not os.path.isfile(path):
            problems.append("missing: " + relpath)
            continue
        with open(path, "rb") as handle:
            if handle.read() != data:
                problems.append("different: " + relpath)
    for directory in DIRS:
        for base, _, names in os.walk(local_path(directory)):
            for name in sorted(names):
                full = os.path.join(base, name)
                relpath = os.path.relpath(full, HERE).replace(os.sep, "/")
                if relpath not in files:
                    problems.append("extra: " + relpath)
    return problems


def write(files):
    for directory in DIRS:
        os.makedirs(local_path(directory), exist_ok=True)
    for relpath, data in sorted(files.items()):
        with open(local_path(relpath), "wb") as handle:
            handle.write(data)


def main(argv):
    if argv not in ([], ["--check"]):
        sys.stderr.write("usage: generate_wire.py [--check]\n")
        return 2
    files = build()
    if argv:
        problems = check(files)
        for line in problems:
            print(line)
        return 1 if problems else 0
    write(files)
    return 0


OPEN_POINTS = [
    # Gaps that weaken a case
    "tasks_get_input_required_with_elicitation does NOT prove that an "
    "elicitation is sent. The contract fixes the key as halt-<n> but not how n "
    "is numbered, and the setup format carries no halt number, so the "
    "elicitation/create request (mode form, requestedSchema type object with "
    "empty properties) is not asserted. Pin n or add it to the setup, then "
    "assert the request.",
    "tasks_get_input_required_without_elicitation can only exclude the guessed "
    "keys halt-0 and halt-1; the format cannot say that inputRequests is "
    "exactly {}. The harness should compare it for equality.",
    "taskId (on creation), createdAt, lastUpdatedAt and statusMessage have no "
    "fixed value, and body_subset cannot express presence only. The harness "
    "should check that every wire.mcp.task_fields member is present.",
    "authority.reads requires the same answer for another caller's id and an "
    "absent id. The message text is not fixed; the harness should compare the "
    "two response bodies (both cases send the identical request) for equality.",
    "The audit rows task.<id>:cancel_ignored and caller_input_ignored, the "
    "unchanged status after cancel or update, and the door-credential counter "
    "(never a row) cannot be expressed in this case format.",
    # Choices the format forced
    "The shape of idempotency_key_required, alias_not_granted and "
    "text_too_large is not fixed. The fixture follows server/tools.mdx Error "
    "Handling (HTTP 200, result.isError true); a JSON-RPC error such as -32602 "
    "is the other reading. Where the refusal code appears is not fixed, so it "
    "is not asserted.",
    "No refusal code is named for a short or badly formed idempotency key; "
    "idempotency_key_required may or may not be meant.",
    "The HTTP status of a -32602 answer for an unknown task or unknown tool is "
    "not fixed; 200 was chosen.",
    "The HTTP status, body and code position of door_credential_on_reach_face "
    "are not fixed; 403 was chosen.",
    "The A2A path and request body are not in the supplied texts; "
    "door_assertion_header_a2a uses path / and a null body because the refusal "
    "precedes authentication.",
    "authority.scopes.source can be read as 'either join scp or answer 403'. "
    "The fixture reads it as: 39.6 must join an array-valued scp, so "
    "array_scp_only succeeds and creates a task. The other reading expects "
    "403 and no task. It is also unconfirmed that attributes carry scope.",
    "array_scp_only adds caller.token_claims to the format, with scopes [] "
    "meaning no string scope claim. The harness must mint the token from "
    "token_claims and run the real 39.6 check.",
    "The contract lists scopes maos.task.run/read and intents "
    "mcp-task:run/read but not the mapping. token_without_intent_scope assumes "
    "run_task needs maos.task.run. Whether its 403 carries a WWW-Authenticate "
    "insufficient_scope challenge is not fixed by the supplied texts.",
    "The boot configuration shape for caller_name_on_both_faces is not fixed, "
    "and face 'mcp' is an arbitrary choice for a case that spans both faces.",
    # Values left out of the assertions
    "WWW-Authenticate is asserted only as present: the optional scope "
    "parameter and the exact metadata URL are open. RFC 9728 path insertion "
    "for <public_url>/mcp gives /.well-known/oauth-protected-resource/mcp, "
    "while the authorization/index.mdx example shows the root well-known "
    "path. Neither the RFC 9728 text nor the canonical URI clause was "
    "supplied.",
    "ttlMs and cacheScope on server/discover and tools/list (the caching page "
    "was not supplied) and _meta serverInfo (SHOULD) are not asserted.",
    "How tools/list differs between callers is not fixed (for example an enum "
    "of granted aliases), nor whether a caller with no grant sees the tool. "
    "Both list cases therefore expect the same entry.",
    "inputSchema required, maxLength and additionalProperties are not fixed "
    "and are not asserted.",
    "'32 KiB' is read as 32768; the oversized text is ASCII so that bytes and "
    "characters agree.",
    "The needs-operator and replay-until result _meta values are not fixed for "
    "these setups and are not asserted.",
    # Harness and input assumptions
    "The elicitation client capability shape ({'form': {}}) is not in the "
    "supplied texts.",
    "Authorization: Bearer fixture-token-<name> is a placeholder; the injected "
    "authenticator maps it to the case's caller.",
    "Content-Type is expected to be exactly application/json; the contract "
    "does not say whether parameters such as charset are allowed.",
    "The order of origin, authentication, header and capability checks is not "
    "fixed (except door credentials before authentication); each case "
    "introduces one fault.",
    "operator_door and 'halt resolver type' are not evidently crate names. The "
    "closure case lists operator_door by name; the resolver type needs a "
    "separate check. How verb names are matched against tool or trait method "
    "names (substring, whole word, case) is not fixed.",
    "tasks.md requires -32021 for task methods sent without the extension; the "
    "contract names it only for tools/call, and no listed case covers it.",
]


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
