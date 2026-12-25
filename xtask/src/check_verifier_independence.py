"""Static analysis for `cargo xtask check-verifier-independence`.

Run by the gate as `python3 -I -B -c <this file> < request.json`; prints one JSON object
`{"findings": [{"rule", "at", "detail"}, ...]}` on stdout. Nothing here executes the analysed
files: they are parsed with `ast` (as the 3.9 grammar) and never imported.

Request keys:
  verifier    path of tools/verify-evidence/verify.py, or null when it is missing
  others      paths of every other .py file in the verifier directory
  generators  paths of the fixture generators (generate.py)
  allowed     the import allow-list (module roots)
  producer    regular expressions (case-insensitive) a string constant must not match
  protocol    exact frozen protocol identifiers; removed from a string before `producer` is applied
"""
import ast
import copy
import hashlib
import json
import re
import sys

FINDINGS = []


def add(rule, path, line, detail):
    at = path if line is None else "%s:%d" % (path, line)
    entry = {"rule": rule, "at": at, "detail": detail}
    if entry not in FINDINGS:
        FINDINGS.append(entry)


# Names that run, load or reach code by a route other than an import statement. `compile` as an
# attribute (re.compile) is a regular expression and is not listed here: only the bare builtin is.
DYNAMIC_NAMES = {
    "__import__", "exec", "eval", "compile", "execfile", "breakpoint", "globals", "locals",
    "vars", "getattr", "setattr", "delattr", "__builtins__", "builtins", "importlib", "runpy",
}
# Dunder names and attributes that stay usable; every other dunder reaches the interpreter's
# internals (`__class__`, `__subclasses__`, `__globals__`, `__loader__`, `__builtins__`, ...).
DUNDER_NAMES_OK = {"__name__", "__doc__", "__file__"}
DUNDER_ATTRS_OK = {"__name__", "__doc__", "__init__"}
DYNAMIC_ATTRS = {
    "import_module", "exec_module", "load_module", "find_spec", "f_globals", "f_locals",
    "f_builtins", "f_back", "f_code", "gi_frame", "gi_code", "cr_frame", "cr_code", "tb_frame",
    "ag_frame", "ag_code", "co_code", "func_globals",
}
# `os.system` and the rest of the ways a process starts another program.
PROCESS_ATTRS = {
    "system", "popen", "execl", "execle", "execlp", "execlpe", "execv", "execve", "execvp",
    "execvpe", "spawnl", "spawnle", "spawnlp", "spawnlpe", "spawnv", "spawnve", "spawnvp",
    "spawnvpe", "fork", "forkpty", "posix_spawn", "posix_spawnp", "startfile",
}
# Modules that an allowed module re-exports (`os.sys`, `tarfile.os`, `os.path.sys`): reaching one
# through another module is an import by another name.
REACHED_MODULES = {
    "sys", "subprocess", "builtins", "importlib", "socket", "ssl", "ctypes", "runpy", "urllib",
    "posix", "pkgutil", "zipimport", "pickle", "shelve", "_thread", "multiprocessing",
}
SYS_ATTRS = {"modules", "meta_path", "path_hooks", "path_importer_cache", "path", "settrace",
             "setprofile", "addaudithook", "_getframe", "_current_frames"}


def capability_violation(parts):
    """The one capability policy. `parts` is the dotted path of a member of an allowed module, resolved through
    `import a.b as c`, `from a import b` and attribute access alike; returns why it is refused, or None."""
    if not parts:
        return None
    for index, part in enumerate(parts[1:], 1):
        if part in PROCESS_ATTRS:
            return "starts another program"
        if part in REACHED_MODULES or part in DYNAMIC_ATTRS:
            return "reaches the import machinery, a frame or a module outside the allow-list"
        if part.startswith("_") and not (part.startswith("__") and part.endswith("__")):
            return "reaches a private name of an allowed module"
        if parts[0] == "sys" and index == 1 and part in SYS_ATTRS:
            return "reaches the import machinery"
    return None



def read_tree(path, role, empty_is_finding=True):
    """Parse `path` as Python 3.9 source from its bytes (so a coding cookie is honoured as the interpreter
    honours it); report and return None when it cannot be read or parsed."""
    try:
        with open(path, "rb") as handle:
            data = handle.read()
    except OSError as error:
        add(role + "-unreadable", path, None, "cannot be read: %s" % error)
        return None, b""
    if not data.strip():
        if empty_is_finding:
            add(role + "-empty", path, None, "the file is empty")
        return None, data
    try:
        tree = ast.parse(data, filename=path, feature_version=(3, 9))
    except (SyntaxError, ValueError, RecursionError, MemoryError, OverflowError) as error:
        line = getattr(error, "lineno", None)
        add(role + "-unparsable", path, line, "does not parse as Python 3.9: %s" % (error,))
        return None, data
    try:
        compile(tree, path, "exec")  # builds a code object, runs nothing: scope errors such as a module-level return
    except (SyntaxError, ValueError, RecursionError, MemoryError, OverflowError) as error:
        add(role + "-unparsable", path, getattr(error, "lineno", None), "does not compile: %s" % (error,))
        return None, data
    body = [
        n for n in tree.body
        if not isinstance(n, ast.Pass)
        and not (isinstance(n, ast.Expr) and isinstance(n.value, ast.Constant)
                 and isinstance(n.value.value, str))
    ]
    if not body:
        if empty_is_finding:
            add(role + "-empty", path, None, "the file holds no statement besides a docstring or pass")
        return None, data
    return tree, data


def fold(node):
    """The string a constant expression builds, or None: constants, `+` and ''.join of constants."""
    if isinstance(node, ast.Constant):
        if isinstance(node.value, str):
            return node.value
        if isinstance(node.value, bytes):
            return node.value.decode("latin-1")
        return None
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
        left, right = fold(node.left), fold(node.right)
        if left is not None and right is not None:
            return left + right
        return None
    if (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
            and node.func.attr == "join" and len(node.args) == 1 and not node.keywords
            and isinstance(node.args[0], (ast.List, ast.Tuple))):
        sep = fold(node.func.value)
        parts = [fold(e) for e in node.args[0].elts]
        if sep is not None and all(p is not None for p in parts):
            return sep.join(parts)
    return None


def check_strings(tree, path, producer, protocol):
    """A string may carry a frozen protocol identifier (`protocol`, exact literals); what remains of it after those
    are removed must not name a repository path."""
    patterns = [re.compile(p, re.IGNORECASE) for p in producer]
    known = re.compile("|".join(re.escape(p) for p in sorted(protocol, key=len, reverse=True))) if protocol else None
    seen = set()
    for node in ast.walk(tree):
        if not isinstance(node, (ast.Constant, ast.BinOp, ast.Call)):
            continue
        text = fold(node)
        if text is None:
            continue
        shown = text
        if known is not None:
            text = known.sub(" ", text)
        for pattern in patterns:
            if pattern.search(text) and (node.lineno, pattern.pattern) not in seen:
                seen.add((node.lineno, pattern.pattern))
                add("producer-path", path, node.lineno,
                    "the string %r names a producer path or generate.py (matches %s)"
                    % (shown if len(shown) <= 80 else shown[:77] + "...", pattern.pattern))


def check_imports(tree, path, allowed, strict):
    """`strict` is the verifier's rule (an allow-list); the others only may not reach the producer side.
    Returns the bindings name -> dotted paths that the capability policy resolves attribute chains through."""
    bindings = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                root = alias.name.split(".")[0]
                if strict:
                    if root not in allowed:
                        add("import-outside-allow-list", path, node.lineno,
                            "`import %s` is outside the allow-list (%s)" % (alias.name, " ".join(sorted(allowed))))
                    else:
                        reason = capability_violation(alias.name.split("."))
                        if reason:
                            add("dynamic-load", path, node.lineno, "`import %s` %s" % (alias.name, reason))
                elif root.startswith("maos") or root == "generate":
                    add("producer-import", path, node.lineno,
                        "`import %s` reaches MAOS code or the fixture generator" % alias.name)
                if alias.asname:
                    bindings.setdefault(alias.asname, []).append(alias.name.split("."))
                else:
                    bindings.setdefault(root, []).append([root])
        elif isinstance(node, ast.ImportFrom):
            module = node.module or ""
            root = module.split(".")[0]
            if node.level:
                if strict:
                    add("relative-import", path, node.lineno,
                        "a relative import (`from %s%s import ...`) reads source beside the verifier"
                        % ("." * node.level, module))
                continue
            if strict and root not in allowed:
                add("import-outside-allow-list", path, node.lineno,
                    "`from %s import ...` is outside the allow-list (%s)" % (module, " ".join(sorted(allowed))))
            elif not strict and (root.startswith("maos") or root == "generate"):
                add("producer-import", path, node.lineno,
                    "`from %s import ...` reaches MAOS code or the fixture generator" % module)
            for alias in node.names:
                if alias.name == "*":
                    add("star-import", path, node.lineno,
                        "`from %s import *` binds names the gate cannot see" % module)
                    continue
                full = module.split(".") + [alias.name]
                if strict and root in allowed:
                    reason = capability_violation(full)
                    if reason:
                        add("dynamic-load", path, node.lineno,
                            "`from %s import %s` %s" % (module, alias.name, reason))
                bindings.setdefault(alias.asname or alias.name, []).append(full)
    return bindings


def chain(node):
    """The names of `a.b.c` as ["a", "b", "c"], or None when the base is not a plain name."""
    parts = []
    while isinstance(node, ast.Attribute):
        parts.append(node.attr)
        node = node.value
    if isinstance(node, ast.Name):
        parts.append(node.id)
        return parts[::-1]
    return None


def check_dynamic(tree, path, bindings, allowed):
    for node in ast.walk(tree):
        if isinstance(node, ast.Name):
            if node.id in DYNAMIC_NAMES:
                add("dynamic-load", path, node.lineno, "`%s` loads, runs or reaches code dynamically" % node.id)
            elif node.id.startswith("__") and node.id.endswith("__") and node.id not in DUNDER_NAMES_OK:
                add("dynamic-load", path, node.lineno, "`%s` reaches the interpreter's internals" % node.id)
        elif isinstance(node, ast.Attribute):
            attr = node.attr
            if attr in PROCESS_ATTRS:
                add("dynamic-load", path, node.lineno, "`.%s` starts another program" % attr)
            elif attr in DYNAMIC_ATTRS:
                add("dynamic-load", path, node.lineno, "`.%s` loads code or reaches a frame" % attr)
            elif attr in REACHED_MODULES:
                add("dynamic-load", path, node.lineno,
                    "`.%s` reaches a module that is outside the allow-list through an allowed one" % attr)
            elif attr.startswith("__") and attr.endswith("__"):
                if attr not in DUNDER_ATTRS_OK:
                    add("dynamic-load", path, node.lineno, "`.%s` reaches the interpreter's internals" % attr)
            parts = chain(node)
            if parts is not None:
                for bound in bindings.get(parts[0], []):
                    if bound[0] not in allowed:
                        continue
                    reason = capability_violation(bound + parts[1:])
                    if reason:
                        add("dynamic-load", path, node.lineno,
                            "`%s` (%s) %s" % (".".join(parts), ".".join(bound + parts[1:]), reason))


def code_lines(data):
    """Meaningful source lines: stripped, no blanks, comments, imports or short lines."""
    out = []
    for number, raw in enumerate(data.decode("utf-8", "replace").splitlines(), 1):
        line = raw.strip()
        if len(line) < 12 or line.startswith("#") or line.startswith(("import ", "from ")):
            continue
        out.append((number, line))
    return out


WINDOW = 8
MIN_NODES = 40


class Anonymise(ast.NodeTransformer):
    """Rename every identifier, so a copied function with renamed variables still matches."""

    def visit_Name(self, node):
        return ast.copy_location(ast.Name(id="_", ctx=node.ctx), node)

    def visit_arg(self, node):
        node.arg = "_"
        node.annotation = None
        return node

    def visit_Attribute(self, node):
        self.generic_visit(node)
        node.attr = "_"
        return node

    def _def(self, node):
        node.name = "_"
        node.decorator_list = []
        node.returns = None
        if (node.body and isinstance(node.body[0], ast.Expr) and isinstance(node.body[0].value, ast.Constant)
                and isinstance(node.body[0].value.value, str)):
            node.body = node.body[1:] or [ast.Pass()]
        self.generic_visit(node)
        return node

    visit_FunctionDef = _def
    visit_AsyncFunctionDef = _def
    visit_ClassDef = _def


def function_hashes(tree):
    found = {}
    for node in ast.walk(tree):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            if sum(1 for _ in ast.walk(node)) < MIN_NODES:
                continue
            clone = Anonymise().visit(copy.deepcopy(node))
            digest = hashlib.sha256(ast.dump(clone, annotate_fields=False).encode()).hexdigest()
            found.setdefault(digest, (node.name, node.lineno))
    return found


def check_shared(verifier, vtree, vdata, generator):
    gtree, gdata = read_tree(generator, "generator")
    gen_windows = {}
    glines = code_lines(gdata)
    for i in range(len(glines) - WINDOW + 1):
        key = tuple(line for _, line in glines[i:i + WINDOW])
        gen_windows.setdefault(key, glines[i][0])
    vlines = code_lines(vdata)
    reported = set()
    for i in range(len(vlines) - WINDOW + 1):
        key = tuple(line for _, line in vlines[i:i + WINDOW])
        if key in gen_windows and vlines[i][0] not in reported:
            reported.add(vlines[i][0])
            add("shared-source", verifier, vlines[i][0],
                "%d consecutive code lines equal lines %d.. of %s" % (WINDOW, gen_windows[key], generator))
            break
    if vtree is not None and gtree is not None:
        theirs = function_hashes(gtree)
        for digest, (name, line) in function_hashes(vtree).items():
            if digest in theirs:
                other_name, other_line = theirs[digest]
                add("shared-source", verifier, line,
                    "`%s` has the same syntax tree (identifiers ignored) as `%s` at %s:%d"
                    % (name, other_name, generator, other_line))


def main():
    request = json.load(sys.stdin)
    allowed = set(request["allowed"])
    if sys.version_info < (3, 9):
        add("analysis-failed", "python3", None, "python3 %d.%d is older than 3.9" % sys.version_info[:2])
    else:
        verifier = request.get("verifier")
        vtree = vdata = None
        if verifier is not None:
            vtree, vdata = read_tree(verifier, "verifier")
            if vtree is not None:
                bindings = check_imports(vtree, verifier, allowed, True)
                check_dynamic(vtree, verifier, bindings, allowed)
                check_strings(vtree, verifier, request["producer"], request["protocol"])
        for other in request["others"]:
            tree, _ = read_tree(other, "file", empty_is_finding=False)
            if tree is not None:
                check_imports(tree, other, allowed, False)
                check_strings(tree, other, request["producer"], request["protocol"])
        if verifier is not None and vdata:
            for generator in request["generators"]:
                check_shared(verifier, vtree, vdata, generator)
    json.dump({"findings": FINDINGS}, sys.stdout)


try:
    main()
except Exception as error:  # a crash of the analysis is a failure of the gate, never a pass
    json.dump({"findings": FINDINGS + [{"rule": "analysis-failed", "at": "check-verifier-independence",
                                        "detail": "%s: %s" % (type(error).__name__, error)}]}, sys.stdout)
