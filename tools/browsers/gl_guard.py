#!/usr/bin/env python3
"""Every browser the gate, verify and deploy scripts start renders WebGL in SwiftShader.

The shared H100 runs the user's GPU compute jobs. A headless Chrome on its Vulkan or EGL
backend beside one loses its channel (kernel Xid 109 CTX SWITCH TIMEOUT, once Xid 31).
This guard follows everything tools/*.sh can run: the repository scripts their commands name,
the `npm run` scripts, the Python tools they start, the vitest suites, the vite build's
config and the crates cargo runs. It fails when one of them starts a browser
  - without a literal `--gl swiftshader` on that command,
  - through a tool with no --gl (Playwright's bare chromium.launch()),
  - through a tool that hard-codes another mode, or that starts a browser tool without passing
    --gl on,
or when a test vitest runs starts one. A run by hand stays off the GPU too: it fails when a
browser tool in web/tools defaults to a mode other than swiftshader, or starts Chromium itself
instead of through lib/probeBrowser.mjs. GPU use is asked for (--gl gpu-vulkan) and run only in
the GPU's idle windows; the drift check (tools/optics/gpu_window.py: camera_check --gl gpu-vulkan)
must stay unreachable from the gate, verify and deploy scripts. At run time
web/tools/lib/probeBrowser.mjs refuses every other mode while VIGIL_BROWSER_GL is set, which
those scripts export.

  python3 -I tools/browsers/gl_guard.py [--root REPO]           the audit; exit 1 on a violation
  python3 -I tools/browsers/gl_guard.py --report [--root REPO]  every browser tool, its default
                                                                --gl and every call site found
  python3 -I tools/browsers/gl_guard.py --check                 self-test, then the audit
"""

from __future__ import annotations

import argparse
import ast
import json
import re
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

LAUNCH_FUNCS = ("launchBrowser", "openSession", "launchMode")
SWIFTSHADER = re.compile(r"""--gl(?:=|\s+|['"]\s*,\s*['"])swiftshader\b""")
GL_LITERAL = re.compile(r"""--gl(?:=|\s+|['"]\s*,\s*['"])([a-z][\w-]*)""")
REF = re.compile(r"(?<![\w.-])((?:web/)?(?:hardware/)?tools/[\w./-]+\.(?:sh|py|mjs|js))")
NPM_RUN = re.compile(r"\bnpm\s+(?:run\s+([\w:-]+)|(test)\b)")
VITEST = re.compile(r"\bvitest\b|\bnpm\s+(?:run\s+)?test\b")
VITE_BUILD = re.compile(r"\bvite\s+build\b")
CARGO = re.compile(r"\bcargo\b|\$\{?CARGO\b")
MESSAGE = re.compile(r"\b(?:echo|printf|fail|warn|note)\b")
PLAYWRIGHT = re.compile(r"""import\s*\(\s*['"]playwright['"]\s*\)|from\s+['"]playwright['"]""")
LITERAL_MODE = re.compile(r"""\b(?:launchMode|launchBrowser|openSession)\(\s*['"]([\w-]+)['"]""")
GL_DEFAULT = re.compile(r"\bgl:\s*\{\s*type:\s*'string',\s*default:\s*'([\w-]+)'")
# Where call sites are looked for outside the reachable set (the report's other launches).
SCAN_DIRS = ("tools", "hardware/tools")
# This guard: the gate runs it, and its self-test cases name commands that are never run.
SELF = "tools/browsers/gl_guard.py"


def strip_js_comments(text: str) -> str:
    """JS/TS source with // and /* */ comments blanked (strings and template literals kept)."""
    out, i, n, quote = [], 0, len(text), None
    while i < n:
        c = text[i]
        if quote:
            out.append(c)
            if c == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            if c == quote:
                quote = None
        elif c in "'\"`":
            quote = c
            out.append(c)
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        elif text.startswith("/*", i):
            j = text.find("*/", i + 2)
            end = n if j < 0 else j + 2
            out.append("".join(ch if ch == "\n" else " " for ch in text[i:end]))
            i = end
            continue
        else:
            out.append(c)
        i += 1
    return "".join(out)


@dataclass
class Line:
    """One command-like unit of a file: its text, and whether a tool named in it is started."""

    no: int
    text: str
    calls: bool


def shell_lines(text: str) -> list[Line]:
    """Logical lines (backslash continuations joined), comment lines out; messages name, not call."""
    lines, buf, start = [], "", 0
    for no, raw in enumerate(text.splitlines(), 1):
        if not buf:
            start = no
            if raw.lstrip().startswith("#"):
                continue
        if raw.endswith("\\"):
            buf += raw[:-1] + " "
            continue
        lines.append(buf + raw)
        buf = ""
        lines[-1] = (start, lines[-1])
    if buf:
        lines.append((start, buf))
    return [Line(no, t, not MESSAGE.search(t.split("tools/")[0])) for no, t in lines]


def js_lines(text: str) -> list[Line]:
    return [
        Line(no, t, bool(re.search(r"\bspawn|\bexec|execPath|\bnode\b", t)))
        for no, t in enumerate(strip_js_comments(text).splitlines(), 1)
        if t.strip()
    ]


def python_lines(text: str) -> list[Line]:
    """One line per expression holding string constants (joined), docstrings left out.

    A tool named in one is started when the tool's path is a whole constant (an argv element)
    or follows `node ` in it (a command string); a name inside prose (a description) is not.
    """
    tree = ast.parse(text)
    docstrings = set()
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            body = node.body
            if body and isinstance(body[0], ast.Expr) and isinstance(body[0].value, ast.Constant):
                docstrings.add(id(body[0].value))
    parents: dict[int, ast.AST] = {}
    for node in ast.walk(tree):
        for child in ast.iter_child_nodes(node):
            parents[id(child)] = node
    out, groups = [], set()
    for node in ast.walk(tree):
        if not (isinstance(node, ast.Constant) and isinstance(node.value, str)) or id(node) in docstrings:
            continue
        group = parents.get(id(node), node)
        if isinstance(group, ast.JoinedStr):
            group = parents.get(id(group), group)
        if id(group) in groups:
            continue
        groups.add(id(group))
        consts = [n.value for n in ast.walk(group) if isinstance(n, ast.Constant) and isinstance(n.value, str)]
        calls = any(REF.fullmatch(c.strip()) or re.search(r"\bnode\s+\S*tools/", c) for c in consts)
        out.append(Line(node.lineno, " ".join(consts), calls))
    return out


def lines_of(path: Path) -> list[Line]:
    text = path.read_text(errors="replace")
    if path.suffix == ".py":
        try:
            return python_lines(text)
        except SyntaxError:
            return shell_lines(text)
    if path.suffix in (".mjs", ".js", ".ts"):
        return js_lines(text)
    return shell_lines(text)


@dataclass
class Tool:
    """A web/tools script that starts a browser, itself or through another tool it spawns."""

    path: str
    kind: str  # probeBrowser | direct | spawner
    default_gl: str
    hard_coded: list[str] = field(default_factory=list)
    children: list[str] = field(default_factory=list)
    forwards_gl: bool = False


@dataclass
class Site:
    file: str
    line: int
    tool: str
    reachable: bool
    command: str
    problem: str | None = None

    @property
    def where(self) -> str:
        return f"{self.file}:{self.line}" if self.line else self.file


def find_tools(root: Path) -> dict[str, Tool]:
    texts = {}
    for p in sorted((root / "web" / "tools").glob("*.mjs")):
        if not p.name.endswith(".test.mjs"):
            texts[p.relative_to(root).as_posix()] = strip_js_comments(p.read_text())
    tools: dict[str, Tool] = {}
    for rel, text in texts.items():
        m = re.search(r"import\s*\{([^}]*)\}\s*from\s*['\"]\./lib/probeBrowser\.mjs['\"]", text)
        default = GL_DEFAULT.search(text)
        default_gl = default.group(1) if default else "none"
        if m and any(f in m.group(1) for f in LAUNCH_FUNCS):
            tools[rel] = Tool(rel, "probeBrowser", default_gl, LITERAL_MODE.findall(text))
        elif PLAYWRIGHT.search(text):
            tools[rel] = Tool(rel, "direct", "none (Playwright's default flags)")
    grew = True
    while grew:
        grew = False
        for rel, text in texts.items():
            kids = sorted(t for t in tools if t != rel and Path(t).name in text)
            if not kids:
                continue
            if rel not in tools:
                default = GL_DEFAULT.search(text)
                tools[rel] = Tool(rel, "spawner", default.group(1) if default else "none",
                                  children=kids, forwards_gl="'--gl'" in text)
                grew = True
            elif tools[rel].kind == "spawner" and kids != tools[rel].children:
                tools[rel].children = kids
                grew = True
    return tools


def tool_named(ref: str, tools: dict[str, Tool]) -> str | None:
    for t in tools:
        if ref == t or ref == t.removeprefix("web/") or ref.endswith("/" + t):
            return t
    return None


def resolve(root: Path, ref: str) -> list[Path]:
    cands = [root / ref] + ([] if ref.startswith("web/") else [root / "web" / ref])
    return [c for c in cands if c.is_file()]


def vitest_files(root: Path) -> list[Path]:
    web, found = root / "web", set()
    for cfg in sorted(web.glob("vitest*.config.ts")) + sorted(web.glob("vite.config.ts")):
        m = re.search(r"include:\s*\[([^\]]*)\]", strip_js_comments(cfg.read_text()))
        for pat in re.findall(r"'([^']+)'", m.group(1)) if m else []:
            found.update(p for p in web.glob(pat) if "node_modules" not in p.parts)
    return sorted(found)


def relative_imports(path: Path) -> list[Path]:
    out = []
    specs = re.findall(r"""(?:from|import)\s*\(?\s*['"](\.{1,2}/[^'"]+)['"]""", strip_js_comments(path.read_text()))
    for spec in specs:
        p = (path.parent / spec).resolve()
        cands = [p] + [p.with_name(p.name + s) for s in (".ts", ".tsx", ".mjs", ".js")]
        out += [c for c in cands if c.is_file()][:1]
    return out


def audit(root: Path) -> tuple[dict[str, Tool], list[Site], list[str]]:
    """(browser tools, every call site found, violations) for the tree at `root`."""
    root = root.resolve()
    tools = find_tools(root)
    names = sorted({Path(t).name for t in tools})
    package = root / "web" / "package.json"
    scripts = json.loads(package.read_text()).get("scripts", {}) if package.is_file() else {}
    seen: set[Path] = set()
    queue = sorted((root / "tools").glob("*.sh"))
    reach: list[tuple[str, Line]] = []
    done_scripts: set[str] = set()
    runs_vitest = runs_vite = runs_cargo = False
    while queue:
        path = queue.pop()
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        rel = path.relative_to(root).as_posix()
        if rel == SELF:
            continue
        pending = [(rel, line) for line in lines_of(path)]
        while pending:
            src, line = pending.pop()
            reach.append((src, line))
            runs_vitest |= bool(VITEST.search(line.text))
            runs_vite |= bool(VITE_BUILD.search(line.text))
            runs_cargo |= src.endswith(".sh") and bool(CARGO.search(line.text))
            for name, test in NPM_RUN.findall(line.text):
                key = name or test
                if key in scripts and key not in done_scripts:
                    done_scripts.add(key)
                    pending.append((f"web/package.json scripts.{key}", Line(0, scripts[key], True)))
            for ref in REF.findall(line.text):
                if not tool_named(ref, tools):
                    queue += [p for p in resolve(root, ref) if p.suffix in (".sh", ".py", ".mjs", ".js")]
    sites = [
        Site(src, line.no, tool_named(ref, tools), True, line.text.strip())
        for src, line in reach
        if line.calls
        for ref in REF.findall(line.text)
        if tool_named(ref, tools)
    ]
    # Call sites outside the reachable set, for the report (gpu_window's drift check among them).
    for d in SCAN_DIRS:
        for path in sorted((root / d).rglob("*")) if (root / d).is_dir() else []:
            if path.suffix not in (".sh", ".py") or path in seen or path.relative_to(root).as_posix() == SELF:
                continue
            for line in lines_of(path):
                for ref in REF.findall(line.text) if line.calls else []:
                    if tool_named(ref, tools):
                        sites.append(Site(path.relative_to(root).as_posix(), line.no, tool_named(ref, tools), False, line.text.strip()))
    for key, cmd in scripts.items():
        for ref in [] if key in done_scripts else REF.findall(cmd):
            if tool_named(ref, tools):
                sites.append(Site(f"web/package.json scripts.{key}", 0, tool_named(ref, tools), False, cmd))
    problems: list[str] = []
    # A run by hand stays off the GPU too: every browser tool defaults to SwiftShader and starts
    # Chromium through lib/probeBrowser.mjs; a GPU mode is asked for (and run only in idle windows).
    for t in sorted(tools.values(), key=lambda t: t.path):
        if t.kind == "direct":
            problems.append(f"{t.path}: starts Chromium itself, with no --gl (use lib/probeBrowser.mjs launchBrowser)")
        elif t.default_gl != "swiftshader":
            problems.append(f"{t.path}: default --gl {t.default_gl}, not swiftshader (a run without --gl must stay off the GPU)")
    for s in sites:
        if not s.reachable:
            continue
        t = tools[s.tool]
        if t.kind == "direct":
            s.problem = f"{s.where}: {t.path} starts Chromium with Playwright's default flags and has no --gl"
        elif not SWIFTSHADER.search(s.command):
            s.problem = f"{s.where}: {t.path} without --gl swiftshader"
        problems += [s.problem] if s.problem else []
        stack = [s.tool]
        while stack:
            cur = tools[stack.pop()]
            bad = sorted({m for m in cur.hard_coded if m != "swiftshader"})
            if bad:
                problems.append(f"{s.where}: {cur.path} hard-codes --gl {', '.join(bad)}")
            if cur.kind == "spawner":
                if not cur.forwards_gl:
                    problems.append(f"{s.where}: {cur.path} starts {', '.join(cur.children)} without passing --gl on")
                stack += cur.children
            if cur.kind == "direct" and cur.path != s.tool:
                problems.append(f"{s.where}: {cur.path} (started by {s.tool}) has no --gl")
    if runs_vitest:
        tests = vitest_files(root)
        todo, checked = list(tests), set()
        while todo:
            p = todo.pop()
            if p in checked or p.name == "probeBrowser.mjs":
                continue
            checked.add(p)
            text = strip_js_comments(p.read_text())
            rel = p.relative_to(root).as_posix()
            if PLAYWRIGHT.search(text) or re.search(r"\bchromium\.launch\(", text):
                problems.append(f"{rel}: vitest runs it, and it starts Chromium")
            imported = re.findall(r"import\s*\{([^}]*)\}\s*from\s*['\"][^'\"]*probeBrowser\.mjs['\"]", text)
            if any(f in group for group in imported for f in LAUNCH_FUNCS):
                problems.append(f"{rel}: vitest runs it, and it imports a browser launcher from probeBrowser.mjs")
            if p not in tests and re.search(r"\b(?:launchBrowser|openSession|launchMode)\(", text):
                problems.append(f"{rel}: a vitest test imports it, and it starts a browser")
            for n in names:
                if re.search(rf"['\"](?:[^'\"]*/)?{re.escape(n)}['\"]", text):
                    problems.append(f"{rel}: vitest runs it, and it imports the browser tool {n}")
            todo += [q for q in relative_imports(p) if (root / "web") in q.parents]
    if runs_vite:
        for p in sorted((root / "web").glob("vite.config.*")) + sorted((root / "web" / "vite").glob("*.ts")):
            text = strip_js_comments(p.read_text())
            if PLAYWRIGHT.search(text) or any(n in text for n in names):
                problems.append(f"{p.relative_to(root).as_posix()}: the vite build loads it, and it starts a browser")
    if runs_cargo:
        for p in sorted((root / "code" / "crates").rglob("*.rs")):
            text = p.read_text(errors="replace")
            if any(n in text for n in names) or re.search(r"\bplaywright\b|chromium\.launch", text):
                problems.append(f"{p.relative_to(root).as_posix()}: cargo runs this crate, and it names a browser tool")
    return tools, sites, sorted(set(problems))


def report(root: Path) -> str:
    tools, sites, problems = audit(root)
    out = []
    for t in sorted(tools.values(), key=lambda t: t.path):
        how = {"probeBrowser": "lib/probeBrowser.mjs", "direct": "chromium.launch()",
               "spawner": "spawns " + ", ".join(Path(c).name for c in t.children)}[t.kind]
        out.append(f"{t.path}  [{how}]  default --gl {t.default_gl}")
        mine = [s for s in sites if s.tool == t.path]
        for s in mine:
            lit = GL_LITERAL.search(s.command)
            mode = lit.group(1) if lit else ("(non-literal)" if "--gl" in s.command else f"default ({t.default_gl})")
            state = "REACHABLE from tools/*.sh" if s.reachable else "not reachable from tools/*.sh"
            out.append(f"    {s.where}  --gl {mode}  {state}" + ("  VIOLATION" if s.problem else ""))
        if not mine:
            out.append("    no call site in tools/*.sh, tools/, hardware/tools/ or web/package.json (run by hand)")
    out.append(f"violations: {len(problems)}")
    out += [f"  {p}" for p in problems]
    return "\n".join(out)


PROBE = (
    "import { openSession } from './lib/probeBrowser.mjs';\n"
    "const { values: a } = parseArgs({ options: { gl: { type: 'string', default: 'swiftshader' } } });\n"
    "const s = await openSession(a.gl); // node tools/x.mjs\n"
)
GL_OPTION = "const o = { gl: { type: 'string', default: 'swiftshader' } };\n"
GATE = "tools/gate.sh"
CASES = [
    ("missing flag", {GATE: "cd web && node tools/probe_x.mjs --dist d\n"}, ["probe_x.mjs without --gl swiftshader"]),
    ("flag given", {GATE: "cd web && node tools/probe_x.mjs --gl swiftshader --dist d\n"}, []),
    ("flag on a continuation line", {GATE: "node tools/probe_x.mjs \\\n  --gl swiftshader\n"}, []),
    ("other mode", {GATE: "node tools/probe_x.mjs --gl gpu-vulkan\n"}, ["without --gl swiftshader"]),
    ("comment only", {GATE: "# node tools/probe_x.mjs\ntrue\n"}, []),
    ("message only", {GATE: 'fail "run node tools/probe_x.mjs by hand"\n'}, []),
    ("through python, gpu mode",
     {GATE: '"$PY" "$TREE/tools/a/run.py"\n',
      "tools/a/run.py": 'import subprocess\nsubprocess.run(["node", "tools/probe_x.mjs", "--gl", "gpu-vulkan"])\n'},
     ["tools/a/run.py:2: web/tools/probe_x.mjs without --gl swiftshader"]),
    ("through python, swiftshader",
     {GATE: "python3 tools/a/run.py\n",
      "tools/a/run.py": 'import subprocess\nsubprocess.run(["node", "tools/probe_x.mjs", "--gl", "swiftshader"])\n'}, []),
    ("python prose and docstring",
     {GATE: "python3 tools/a/run.py\n",
      "tools/a/run.py": '"""Runs node tools/probe_x.mjs."""\nD = {"claims": "page probe (web/tools/probe_x.mjs)"}\n'}, []),
    ("npm script", {"tools/deploy_web.sh": "npm run shots\n",
                    "web/package.json": json.dumps({"scripts": {"shots": "npm run build && node tools/probe_x.mjs"}})},
     ["web/package.json scripts.shots: web/tools/probe_x.mjs without --gl swiftshader"]),
    ("direct launcher", {GATE: "node tools/direct.mjs --gl swiftshader\n",
                         "web/tools/direct.mjs": "const { chromium } = await import('playwright');\nawait chromium.launch();\n"},
     ["direct.mjs starts Chromium with Playwright's default flags", "direct.mjs: starts Chromium itself"]),
    ("direct launcher, run by hand", {GATE: "true\n",
                                      "web/tools/direct.mjs": "const { chromium } = await import('playwright');\n"},
     ["web/tools/direct.mjs: starts Chromium itself, with no --gl"]),
    ("tool defaulting to auto", {GATE: "true\n",
                                 "web/tools/probe_x.mjs": PROBE.replace("default: 'swiftshader'", "default: 'auto'")},
     ["web/tools/probe_x.mjs: default --gl auto, not swiftshader"]),
    ("spawner without --gl", {GATE: "node tools/all.mjs --gl swiftshader\n",
                              "web/tools/all.mjs": GL_OPTION + "spawn(process.execPath, ['tools/probe_x.mjs']);\n"},
     ["all.mjs starts web/tools/probe_x.mjs without passing --gl on"]),
    ("spawner forwarding --gl", {GATE: "node tools/all.mjs --gl swiftshader\n",
                                 "web/tools/all.mjs": GL_OPTION + "spawn(process.execPath, ['tools/probe_x.mjs', '--gl', a.gl]);\n"}, []),
    ("hard-coded mode", {GATE: "node tools/probe_x.mjs --gl swiftshader\n",
                         "web/tools/probe_x.mjs": PROBE + "await openSession('gpu-egl');\n"},
     ["hard-codes --gl gpu-egl"]),
    ("vitest test launching", {GATE: "npx vitest run\n",
                               "web/vitest.config.ts": "export default { test: { include: ['src/**/*.test.ts'] } };\n",
                               "web/src/a.test.ts": "import { openSession } from '../tools/lib/probeBrowser.mjs';\n"},
     ["web/src/a.test.ts: vitest runs it, and it imports a browser launcher"]),
    ("vitest test, pure helpers", {GATE: "npx vitest run\n",
                                   "web/vitest.config.ts": "export default { test: { include: ['tools/**/*.test.mjs'] } };\n",
                                   "web/tools/lib/p.test.mjs": "import { fallBackFor } from './probeBrowser.mjs';\n"}, []),
    ("unreachable gpu tool", {GATE: "true\n", "tools/optics/w.py": 'A = ["tools/probe_x.mjs", "--gl", "gpu-vulkan"]\n'}, []),
    ("reachable non-literal mode", {GATE: "python3 tools/optics/w.py\n",
                                    "tools/optics/w.py": 'A = ["tools/probe_x.mjs", "--gl", g]\n'},
     ["tools/optics/w.py:1: web/tools/probe_x.mjs without --gl swiftshader"]),
    ("the guard's own cases", {GATE: 'python3 tools/browsers/gl_guard.py\n',
                               SELF: 'C = [("npm run shots",), ["tools/probe_x.mjs"]]\n',
                               "web/package.json": json.dumps({"scripts": {"shots": "node tools/probe_x.mjs"}})}, []),
    ("cargo crate naming a tool", {GATE: '"$CARGO" run -p a\n', "code/crates/a/src/main.rs": 'fn main() { run("probe_x.mjs") }\n'},
     ["code/crates/a/src/main.rs: cargo runs this crate"]),
]


def self_test() -> None:
    failed = 0
    with tempfile.TemporaryDirectory(prefix="gl_guard_") as tmp:
        for i, (name, files, want) in enumerate(CASES):
            d = Path(tmp) / str(i)
            base = {
                "web/tools/lib/probeBrowser.mjs": "export async function launchBrowser(gl) {}\n",
                "web/tools/probe_x.mjs": PROBE,
                "web/package.json": json.dumps({"scripts": {"build": "tsc -b && vite build"}}),
            }
            for rel, text in {**base, **files}.items():
                (d / rel).parent.mkdir(parents=True, exist_ok=True)
                (d / rel).write_text(text)
            got = audit(d)[2]
            if len(got) != len(want) or not all(any(w in g for g in got) for w in want):
                failed += 1
                print(f"gl_guard self-test FAIL {name}: got {got}, want {want}", file=sys.stderr)
    if failed:
        raise SystemExit(f"gl_guard self-test: {failed} of {len(CASES)} cases failed")
    print(f"gl_guard self-test: {len(CASES)} cases ok")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    ap.add_argument("--report", action="store_true", help="list every browser tool and call site")
    ap.add_argument("--check", action="store_true", help="self-test, then the audit of --root")
    a = ap.parse_args()
    if a.check:
        self_test()
    if a.report:
        print(report(a.root))
    _, sites, problems = audit(a.root)
    for p in problems:
        print(f"gl_guard: {p}", file=sys.stderr)
    reach = sum(s.reachable for s in sites)
    print(f"gl_guard: {reach} browser launch(es) reachable from tools/*.sh, {len(problems)} violation(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
