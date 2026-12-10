#!/usr/bin/env python3
"""Two versions of a Python file, top-level definition by definition.

A solver's manifest records its bytes (fdtd869.py's toolSha256), so any edit makes a new
solver. Whether maps solved by one version stand for the other is a question of which of its
definitions changed, and how. This tool answers it for every top-level function, class and
assignment (and the other top-level statements):

- same: its source text is identical;
- text only: its source text differs, but its code does not (the AST, with every docstring
  set aside, is equal: a docstring or a comment changed);
- differs: its code differs;
- added / removed: it is in one version only.

  python3 tools/radio/defs_diff.py OLD.py NEW.py [--json FILE]
  python3 tools/radio/defs_diff.py --check     the self-test

Exit 0 when every definition is same or text only, 1 otherwise.
"""
import argparse
import ast
import copy
import json
import os
import sys
import tempfile


def strip_docstrings(node):
    """A copy of `node` without docstrings (a module's, a class's or a function's first
    statement when it is a string constant)."""
    node = copy.deepcopy(node)
    for n in ast.walk(node):
        if isinstance(n, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
            body = n.body
            if body and isinstance(body[0], ast.Expr) and isinstance(body[0].value, ast.Constant) \
                    and isinstance(body[0].value.value, str):
                n.body = body[1:] or [ast.Pass()]
    return node


def name_of(stmt):
    """A top-level statement's key: its name for a def, class or assignment; else its kind."""
    if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef)):
        return f"def {stmt.name}"
    if isinstance(stmt, ast.ClassDef):
        return f"class {stmt.name}"
    if isinstance(stmt, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
        targets = stmt.targets if isinstance(stmt, ast.Assign) else [stmt.target]
        return "= " + ", ".join(ast.unparse(t) for t in targets)
    if isinstance(stmt, (ast.Import, ast.ImportFrom)):
        return "import " + ", ".join(a.name for a in stmt.names)
    if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Constant) and isinstance(stmt.value.value, str):
        return "module docstring"
    if isinstance(stmt, ast.If) and ast.unparse(stmt.test).replace("'", '"') == '__name__ == "__main__"':
        return 'if __name__ == "__main__"'
    return type(stmt).__name__.lower()


def definitions(source):
    """{key: (source text, code)} of a file's top-level statements, in order; a key met again
    gets #2, #3."""
    tree = ast.parse(source)
    out = {}
    for stmt in tree.body:
        key = name_of(stmt)
        n = 2
        base = key
        while key in out:
            key, n = f"{base} #{n}", n + 1
        code = ast.dump(strip_docstrings(ast.Module(body=[stmt], type_ignores=[])), include_attributes=False)
        out[key] = (ast.get_source_segment(source, stmt), code)
    return out


def compare(old_source, new_source):
    """[(key, status)] for every top-level statement of either version, in the new file's
    order, then what only the old one has."""
    old, new = definitions(old_source), definitions(new_source)
    rows = []
    for key, (text, code) in new.items():
        if key not in old:
            rows.append((key, "added"))
        elif old[key][0] == text:
            rows.append((key, "same"))
        elif old[key][1] == code:
            rows.append((key, "text only"))
        else:
            rows.append((key, "differs"))
    rows += [(key, "removed") for key in old if key not in new]
    return rows


def report(rows):
    counts = {}
    for _, status in rows:
        counts[status] = counts.get(status, 0) + 1
    lines = [f"  {status:9s}  {key}" for key, status in rows]
    lines.append("defs_diff: " + ", ".join(f"{n} {s}" for s, n in sorted(counts.items())))
    return "\n".join(lines)


def ok(rows):
    return all(status in ("same", "text only") for _, status in rows)


def check():
    old = '''"""A module."""
import math

SCALE = 2


def kept(x):
    """Doubles."""
    return SCALE * x


def documented(x):
    """Old words."""
    return x + 1


def commented(x):
    # old comment
    return x - 1


def changed(x):
    return x * 3


def gone():
    return None


class Grid:
    def step(self):
        return 1


if __name__ == "__main__":
    kept(1)
'''
    new = old.replace('"""Old words."""', '"""New words, more of them."""') \
             .replace("# old comment", "# a new comment") \
             .replace("return x * 3", "return x * 4") \
             .replace("def gone():\n    return None\n\n\n", "") \
             .replace("SCALE = 2", "SCALE = 2.0") \
             .replace("        return 1", "        return 2") \
        + "\n\ndef fresh():\n    return 0\n"
    want = {"module docstring": "same", "import math": "same", "= SCALE": "differs", "def kept": "same",
            "def documented": "text only", "def commented": "text only", "def changed": "differs",
            "class Grid": "differs", 'if __name__ == "__main__"': "same", "def fresh": "added", "def gone": "removed"}
    fails = []
    got = dict(compare(old, new))
    if got != want:
        fails.append(f"statuses {got}, expected {want}")
    if ok(compare(old, new)) or not ok(compare(old, old)):
        fails.append("the exit rule: differs, added or removed fails; same and text only pass")
    if dict(compare(old, old)) != {k: "same" for k in definitions(old)}:
        fails.append("a file against itself is not all same")
    dup = "def f():\n    return 1\n\n\ndef f():\n    return 2\n"
    if list(definitions(dup)) != ["def f", "def f #2"]:
        fails.append(f"a name defined twice: {list(definitions(dup))}")
    # The files' route: two paths, and the JSON report.
    with tempfile.TemporaryDirectory() as d:
        a, b, j = (os.path.join(d, n) for n in ("old.py", "new.py", "report.json"))
        open(a, "w").write(old)
        open(b, "w").write(new)
        code = main([a, b, "--json", j], quiet=True)
        if code != 1 or json.load(open(j))["defs"]["def changed"] != "differs":
            fails.append(f"the files' route: exit {code}")
    for f in fails:
        print("defs_diff check:", f)
    print("check:", "OK" if not fails else "FAIL")
    return not fails


def main(argv=None, quiet=False):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("old", nargs="?")
    ap.add_argument("new", nargs="?")
    ap.add_argument("--json", help="write {old, new, defs: {key: status}} here")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args(argv)
    if args.check:
        return 0 if check() else 1
    if not (args.old and args.new):
        ap.error("give OLD.py and NEW.py (or --check)")
    rows = compare(open(args.old).read(), open(args.new).read())
    if not quiet:
        print(report(rows))
    if args.json:
        with open(args.json, "w") as fh:
            json.dump({"old": os.path.basename(args.old), "new": os.path.basename(args.new), "defs": dict(rows)}, fh, indent=1)
    return 0 if ok(rows) else 1


if __name__ == "__main__":
    sys.exit(main())
