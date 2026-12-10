"""Checks over the source code.

- firewall-grep:  simulator crates never emit product events: no EventKind::Robot* outside the
                  product crates (B-07), no "staff-app" events fired by the simulator (C-26).
- web-lint:       product views never fall back to simulator truth (B-16); "detected" styling never
                  comes from the layout (B-02); no constant confidence is presented as a model
                  output (B-11).
- modules:        every web module is reachable from web/src/main.tsx (test-only counts as dead, M-07).
- public-files:   every file under web/public is referenced by reachable code or by a referenced
                  data file (M-06).
- dep-firewall:   no crate README.md calls built (product code) depends, through normal or build
                  dependencies, on a crate it calls simulated or tools (cargo metadata, DEP-01).
- recorded-only:  no crate produces a value of the descoped walker errand (RobotBroughtAid,
                  FetchingAid, AtBedside, AidMover::Hitch, RobotLegKind::Fetch/Push), kept only so
                  recorded data still reads: product crates by the bare name, simulator crates by
                  the qualified name and with no glob import of RobotMode or AidMover (REC-01: a
                  guard, not a finding; the descope's record is docs/results/walker_delivery_descoped.md
                  at f08abbc, which closed ledger rows N-05's robot side, N-10 and N-18).
- sim-provisioning: every simulator path provisions the product from the committed reply file
                  (N-32): no simulator or bus-client crate builds a commissioning message field
                  by field, sends RobotConfig or RobotReq::Configure, or makes a care plan from the
                  layout's exit zones outside the five scoring-only replays; and vigil-world's
                  apartment rasteriser only delegates to vigil-mapping's.
- feature-firewall: no product package (every workspace member but the simulator and tool crates
                  feature_firewall.py names), as its own build or its test build, resolves the
                  simulator's checkpoint features, and every script that builds a product binary for
                  shipping checks the same before it builds (feature_firewall.py, DEP-02).
"""
from __future__ import annotations

import re
from pathlib import Path

from findings import NEW, Finding, read_text, rel

SIMULATOR_CRATES = ("vigil-world", "vigil-wing", "vigil-day", "vigil-hil", "vigil-perception-lab", "vigil-bench")
"""Crates that simulate the world or drive tests; product events must come from product crates."""

LINE_COMMENT = re.compile(r"//.*$")


def code_lines(path: Path):
    for i, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
        stripped = LINE_COMMENT.sub("", line)
        if stripped.strip():
            yield i, stripped


def check_firewall_grep(root: Path) -> list[Finding]:
    found = []
    for crate in SIMULATOR_CRATES:
        src = root / "code/crates" / crate / "src"
        if not src.is_dir():
            continue
        for f in sorted(src.rglob("*.rs")):
            kinds = set()
            staff_app = False
            for _, line in code_lines(f):
                kinds.update(re.findall(r"EventKind::(Robot\w+)", line))
                staff_app |= '"staff-app"' in line
            for k in sorted(kinds):
                found.append(Finding("B-07", "firewall-grep", f"{rel(root, f)}:{k}",
                                     f"the simulator constructs the product event EventKind::{k}"))
            if staff_app:
                found.append(Finding("C-26", "firewall-grep", rel(root, f),
                                     "the simulator fires events with source \"staff-app\" (no staff app exists)"))
    return found


WEB_RULES = [
    (re.compile(r"\?\?\s*segmentAt\(\s*truth"), "B-16", "falls back to simulator truth when nothing was detected"),
    (re.compile(r"\bDETECTED_KINDS\b"), "B-02", "draws 'detected' objects from a hard-coded list of layout kinds"),
]
RUST_RULES = [
    (re.compile(r"confidence\s*=\s*0\.5\b"), "code/crates/vigil-perception/src", "B-11",
     "a constant 0.5 is presented as a model confidence"),
]


def check_web_lint(root: Path) -> list[Finding]:
    found = []
    src = root / "web/src"
    for f in sorted(src.rglob("*.ts*")) if src.is_dir() else []:
        if ".test." in f.name:
            continue
        text = f.read_text(errors="replace")
        for pattern, fid, why in WEB_RULES:
            if pattern.search(text):
                found.append(Finding(fid, "web-lint", rel(root, f), why))
    for pattern, d, fid, why in RUST_RULES:
        for f in sorted((root / d).rglob("*.rs")) if (root / d).is_dir() else []:
            if any(pattern.search(line) for _, line in code_lines(f)):
                found.append(Finding(fid, "web-lint", rel(root, f), why))
    return found


# ---- web module reachability ------------------------------------------------------------

SPEC = re.compile(
    r"""(?:import|export)\s[^'"]*?from\s*['"]([^'"]+)['"]"""
    r"""|import\s*['"]([^'"]+)['"]"""
    r"""|import\(\s*['"]([^'"]+)['"]\s*\)"""
    r"""|new\s+URL\(\s*['"]([^'"]+)['"]\s*,\s*import\.meta\.url"""
)
EXTS = ("", ".ts", ".tsx", ".js", ".mjs", ".json", "/index.ts", "/index.tsx")
SOURCE_SUFFIXES = (".ts", ".tsx", ".css", ".json")


def resolve(src_root: Path, importer: Path, spec: str) -> Path | None:
    spec = spec.split("?")[0]
    if spec.startswith("@/"):
        base = src_root / spec[2:]
    elif spec.startswith("/src/"):
        # a dev-server URL, as a tool's in-page import('/src/...') loads it
        base = src_root / spec[len("/src/"):]
    elif spec.startswith("."):
        base = (importer.parent / spec).resolve()
    else:
        return None
    for ext in EXTS:
        p = Path(str(base) + ext)
        if p.is_file():
            return p.resolve()
    return None


def tool_entries(root: Path, src_root: Path) -> list[Path]:
    """web/src modules a repository tool imports (web/tools/**/*.mjs): used, though not by the app."""
    out = []
    tools = root / "web/tools"
    for t in sorted(tools.rglob("*.mjs")) if tools.is_dir() else []:
        if ".test." in t.name:
            continue
        for m in SPEC.finditer(t.read_text(errors="replace")):
            spec = next(g for g in m.groups() if g)
            p = resolve(src_root, t, spec)
            if p is not None and src_root in p.parents:
                out.append(p)
    return out


def reachable_modules(root: Path, with_tools: bool = True) -> set[Path]:
    """Modules reachable from web/src/main.tsx (and, with_tools, from the repository's web tools)."""
    src_root = (root / "web/src").resolve()
    entry = src_root / "main.tsx"
    seen: set[Path] = set()
    todo = [entry] if entry.is_file() else []
    if with_tools:
        todo += tool_entries(root, src_root)
    while todo:
        f = todo.pop()
        if f in seen:
            continue
        seen.add(f)
        if f.suffix not in (".ts", ".tsx"):
            continue
        for m in SPEC.finditer(f.read_text(errors="replace")):
            spec = next(g for g in m.groups() if g)
            p = resolve(src_root, f, spec)
            if p is not None and p not in seen:
                todo.append(p)
    return seen


def is_test(p: Path) -> bool:
    """Tests, their fixtures (*.fixture.*), the tests' shared helpers (web/src/test/) and
    declaration files: not app modules."""
    posix = p.as_posix()
    return (".test." in p.name or ".fixture." in p.name or p.name.endswith(".d.ts") or "/audit/" in posix
            or "/web/src/test/" in posix)


def check_modules(root: Path) -> list[Finding]:
    src = root / "web/src"
    if not src.is_dir():
        return []
    reach = reachable_modules(root)
    found = []
    for f in sorted(src.rglob("*")):
        if f.is_file() and f.suffix in SOURCE_SUFFIXES and not is_test(f) and f.resolve() not in reach:
            if "/contract/generated/" in f.as_posix():
                continue
            found.append(Finding("M-07", "modules", rel(root, f), "not reachable from web/src/main.tsx"))
    return found


PROVENANCE_RECORDS = {"manifest.json"}
TEMPLATE = re.compile(r"`([^`\n]*\$\{[^`\n]*)`")
UNFETCHED_IDS = {"renders/": "M-06", "qnx/": "D-27"}


def template_patterns(corpus: str) -> list[re.Pattern[str]]:
    """Template literals (`recordings/${id}_perception.json`) as path patterns (${...} = one segment).

    Only templates with a real file-name part count: a literal piece of at least 4 characters
    with a letter and a dot or slash (so `${a}/${b}` matches nothing)."""
    out = []
    for m in TEMPLATE.finditer(corpus):
        parts = re.split(r"\$\{[^}]*\}", m.group(1))
        if len(parts) < 2 or not any(len(p) >= 4 and re.search(r"[A-Za-z]", p) and re.search(r"[./]", p)
                                     for p in parts):
            continue
        out.append(re.compile("(?:^|/)" + "[^/]*".join(map(re.escape, parts)) + "$"))
    return out


TS_COMMENT = re.compile(r"/\*.*?\*/|(?<![:'\"`])//[^\n]*", re.S)


def code_corpus(paths) -> str:
    """Reachable sources without comments (a file named in a comment is not a fetch)."""
    out = []
    for p in sorted(paths):
        if p.suffix not in SOURCE_SUFFIXES:
            continue
        text = p.read_text(errors="replace")
        out.append(TS_COMMENT.sub("", text) if p.suffix in (".ts", ".tsx") else text)
    return "\n".join(out)


def is_referenced(r: str, name: str, corpus: str, patterns: list[re.Pattern[str]]) -> bool:
    if r in corpus or any(f"{q}{name}{q}" in corpus for q in "'\"`") or f"/{name}" in corpus:
        return True
    return any(p.search(r) for p in patterns)


def check_public_files(root: Path) -> list[Finding]:
    public = root / "web/public"
    if not public.is_dir():
        return []
    # Only what the site itself loads counts as fetching a public file (not a tool's import).
    corpus = code_corpus(reachable_modules(root, with_tools=False))
    files = sorted(p for p in public.rglob("*") if p.is_file())
    referenced: set[Path] = set()
    changed = True
    while changed:
        changed = False
        patterns = template_patterns(corpus)
        for f in files:
            if f in referenced:
                continue
            if is_referenced(rel(public, f), f.name, corpus, patterns):
                referenced.add(f)
                changed = True
                # A referenced data file names more files (the wing names each apartment's
                # recording); gzip JSON counts by its content.
                if f.name.endswith((".json", ".json.gz")):
                    corpus += "\n" + read_text(f)
    found = []
    for f in files:
        r = rel(public, f)
        if f in referenced or f.name in PROVENANCE_RECORDS or f.suffix == ".sha256" or r == "favicon.svg":
            continue
        fid = next((i for p, i in UNFETCHED_IDS.items() if r.startswith(p)), NEW)
        found.append(Finding(fid, "public-files", r, "shipped but referenced by no reachable code or data"))
    return found


# ---- dependency firewall -----------------------------------------------------------------

def crate_roles(readme: str) -> tuple[list[str], set[str]]:
    """README.md's status table decides what ships: the crates of a row whose status starts with
    "built" are product code; those of a row that starts with "simulated" or "tools" are the
    simulator and its harnesses (a crate in both, like vigil-robot, is product)."""
    section = readme.split("## Status", 1)[1].split("\n## ", 1)[0] if "## Status" in readme else ""
    product: set[str] = set()
    simulator: set[str] = set()
    for line in section.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 3:
            continue
        crates = set(re.findall(r"`(vigil-[\w-]+)`", cells[2]))
        status = cells[1].lower()
        if status.startswith("built"):
            product |= crates
        elif status.startswith(("simulated", "tools")):
            simulator |= crates
    return sorted(product), simulator - product


def dep_firewall(metadata: dict, products: list[str], simulator: set[str]) -> list[tuple[str, str, list[str]]]:
    """(product, simulator, path) for every product crate that reaches a simulator crate through
    normal or build dependencies (dev-dependencies, i.e. tests, may use the simulator). The search
    stops at the first simulator crate on each path."""
    names = {p["id"]: p["name"] for p in metadata.get("packages", [])}
    edges: dict[str, list[str]] = {}
    for node in (metadata.get("resolve") or {}).get("nodes", []):
        out = []
        for dep in node.get("deps", []):
            kinds = [k.get("kind") for k in dep.get("dep_kinds", [])] or [None]
            if any(k in (None, "build") for k in kinds):
                out.append(dep["pkg"])
        edges[node["id"]] = out
    by_name = {v: k for k, v in names.items()}
    found = []
    for product in products:
        start = by_name.get(product)
        if start is None:
            continue
        parent = {start: None}
        todo = [start]
        while todo:
            cur = todo.pop(0)
            for nxt in edges.get(cur, []):
                if nxt in parent:
                    continue
                parent[nxt] = cur
                if names.get(nxt, "") in simulator:
                    path, p = [], nxt
                    while p is not None:
                        path.append(names[p])
                        p = parent[p]
                    found.append((product, names[nxt], path[::-1]))
                    continue
                todo.append(nxt)
    return found


def check_dep_firewall(root: Path) -> list[Finding]:
    import json
    import shutil
    import subprocess
    manifest, readme = root / "code/Cargo.toml", root / "README.md"
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    if not manifest.is_file():
        return []
    products, simulator = crate_roles(readme.read_text() if readme.is_file() else "")
    if not products or not simulator:
        return [Finding(NEW, "dep-firewall", "readme-roles",
                        "README.md's status table names no built (product) or no simulated/tools crates")]
    p = subprocess.run([cargo, "metadata", "--format-version", "1", "--offline", "--manifest-path", str(manifest)],
                       capture_output=True, text=True)
    if p.returncode != 0:
        return [Finding(NEW, "dep-firewall", "cargo-metadata", f"cargo metadata failed: {p.stderr.strip()[-200:]}")]
    return [Finding("DEP-01", "dep-firewall", f"{prod} -> {sim}",
                    f"product crate {prod} depends on simulator crate {sim}: {' -> '.join(path)}")
            for prod, sim, path in dep_firewall(json.loads(p.stdout), products, simulator)]


# ---- recorded-only variants ----------------------------------------------------------------

RECORDED_ONLY = re.compile(r"\b(RobotBroughtAid|FetchingAid|AtBedside|Hitch)\b|\bRobotLegKind::(Fetch|Push)\b")
"""The walking-aid errand's wire values, kept after its descope (2026-11-15,
docs/results/walker_delivery_descoped.md) only so recorded data still reads: EventKind::RobotBroughtAid,
RobotMode::FetchingAid and AtBedside, AidMover::Hitch, RobotLegKind::Fetch and Push. Product code, by the
bare name (or RobotLegKind's path)."""

RECORDED_ONLY_QUALIFIED = re.compile(
    r"\b(RobotMode::(?:FetchingAid|AtBedside)|AidMover::Hitch|EventKind::RobotBroughtAid|RobotLegKind::(?:Fetch|Push))\b")
"""The same values in simulator code (README.md's "simulated" and "tools" rows), by the qualified name
(engineering review, 2026-11-20): a bare FetchingAid there is also the simulated carer's own phase
(vigil-wing staff.rs `Phase::FetchingAid`)."""

RECORDED_ONLY_GLOB = re.compile(r"\b(RobotMode|AidMover)::\*")
"""A glob import of RobotMode or AidMover in simulator code: past it the variants read bare, where the
qualified names do not reach (engineering review, 2026-11-20). Its finding names it `RobotMode::*`."""

MATCH_ARM = re.compile(r"\s*(?:\|[^=]*)?=>")
"""What follows a name that is a match arm's pattern: its alternatives, then `=>` (`RobotMode::X =>`)."""

RECORDED_ONLY_ALLOWED = {
    ("code/crates/vigil-core/src/care.rs", "RobotBroughtAid"): "its definition",
    ("code/crates/vigil-core/src/robot.rs", "FetchingAid"): "its definition",
    ("code/crates/vigil-core/src/robot.rs", "AtBedside"): "its definition",
    ("code/crates/vigil-contract/src/frame.rs", "Hitch"): "its definition",
    ("code/crates/vigil-cloud/src/views.rs", "RobotBroughtAid"): "reads the stage of an episode stored before the descope",
    ("code/crates/vigil-day/src/assemble.rs", "RobotMode::FetchingAid"):
        "counts the robot's help in a run's log recorded before the descope (robot_helps), and its unit test's fixture",
    ("code/crates/vigil-wing/src/errands.rs", "RobotLegKind::Fetch"):
        "scores the errand legs of a night recorded before the descope, and its unit test",
    ("code/crates/vigil-wing/src/errands.rs", "RobotLegKind::Push"):
        "scores the errand legs of a night recorded before the descope, and its unit test",
    ("code/crates/vigil-wing/src/motion.rs", "AidMover::Hitch"):
        "checks the Hitch frames of a night recorded before the descope, and its unit tests",
    ("code/crates/vigil-wing/src/motion.rs", "RobotMode::*"):
        "parked() reads a recorded frame's Waiting | AtBedside",
}
"""Files that may name a recorded-only variant anywhere, and why: the definitions and the readers of
stored or recorded data. (RobotLegKind's own definition names Fetch and Push bare, not by the path.)"""

RECORDED_ONLY_ARMS = {
    ("code/crates/vigil-day/src/robot.rs", "RobotMode::FetchingAid"):
        "labels a mode of the night recorded before the descope (note_for_episode)",
    ("code/crates/vigil-day/src/robot.rs", "RobotMode::AtBedside"):
        "labels a mode of the night recorded before the descope (note_for_episode)",
}
"""Files that may name a recorded-only variant only as a match arm's pattern (`RobotMode::X =>`),
and why: a reader whose file once held a producer, so any other use there is a finding."""


def recorded_only_names(line: str, simulator: bool):
    """(name, end) of each recorded-only value a code line names: by the bare name in product code,
    by the qualified name or a glob import in simulator code."""
    if not simulator:
        for m in RECORDED_ONLY.finditer(line):
            yield m.group(1) or f"RobotLegKind::{m.group(2)}", m.end()
        return
    for m in RECORDED_ONLY_QUALIFIED.finditer(line):
        yield m.group(1), m.end()
    for m in RECORDED_ONLY_GLOB.finditer(line):
        yield f"{m.group(1)}::*", m.end()


def check_recorded_only(root: Path) -> list[Finding]:
    """No crate names a recorded-only variant outside its definition and the readers of stored or
    recorded data (RECORDED_ONLY_ALLOWED; RECORDED_ONLY_ARMS as match arms only): nothing produces
    one again. Product crates (README.md's "built" rows) by the bare name, the simulator's
    ("simulated" and "tools" rows) by the qualified name, where a glob import of RobotMode or
    AidMover is itself a finding. Code lines only (comments, doc comments included, are left out);
    src/ only (tests may read recorded data)."""
    readme = root / "README.md"
    products, simulator = crate_roles(readme.read_text() if readme.is_file() else "")
    found = []
    for crate, sim in [(c, False) for c in products] + [(c, True) for c in sorted(simulator)]:
        src = root / "code/crates" / crate / "src"
        if not src.is_dir():
            continue
        for f in sorted(src.rglob("*.rs")):
            r = rel(root, f)
            for k, line in code_lines(f):
                for name, end in recorded_only_names(line, sim):
                    if (r, name) in RECORDED_ONLY_ALLOWED:
                        continue
                    if (r, name) in RECORDED_ONLY_ARMS and MATCH_ARM.match(line, end):
                        continue
                    if name.endswith("::*"):
                        why = (f"simulator code glob-imports {name}: past it the descoped walker errand's values "
                               "read bare, where the qualified names do not reach")
                    else:
                        who = "simulator" if sim else "product"
                        why = f"{who} code names {name}, a value of the descoped walker errand that only recorded data may hold"
                    found.append(Finding("REC-01", "recorded-only", f"{r}:{k}:{name}", why))
    return found


PROVISIONING_CLIENTS = SIMULATOR_CRATES + ("vigil-mapping-lab",)
"""The crates that drive product nodes over a bus without being one (sim-provisioning): the
simulator's, and the mapping lab, whose localisation traverse is a bus client."""

SIM_PROVISIONING_LITERAL = re.compile(r"\b(?:\w+::)*(CommissionedMsg|ConfirmedMapMsg|RobotMapMsg)\s*\{")
SIM_PROVISIONING_TYPE_POSITION = re.compile(r"(->|\bimpl\b|\bfor\b|\bstruct\b|\benum\b|\bdyn\b)\s*&?\s*(mut\s+)?$")
"""Before `Name {`: a type (a return type, an impl or type header), not a struct literal."""
SIM_PROVISIONING_CONFIGURE = re.compile(r"\b(RobotConfig|RobotReq::Configure)\b")
SIM_PROVISIONING_LAYOUT_EXITS = re.compile(r"\b(exit_zone_polygons|demo_home::care_plan)\s*\(")
FN_NAME = re.compile(r"\bfn\s+(\w+)\s*[<(]")

SIM_PROVISIONING_REPLAYS = {
    ("code/crates/vigil-wing/src/exit_strips.rs", "plan_of"):
        "the door rule's scoring replay of a recorded night: the plan its room node ran, on apartment-frame truth",
    ("code/crates/vigil-wing/src/exit_strips.rs", "self_check"):
        "the exit strips' self-check, on apartment-frame samples",
    ("code/crates/vigil-wing/src/scoring.rs", "a_door_alert_is_scored_by_the_exit_it_happened_at"):
        "a scoring reference's unit test, on the coverage's exit zones",
    ("code/crates/vigil-wing/src/resident.rs", "every_residents_door_alerts_are_those_of_the_zone_before_the_reveal"):
        "the door-alert references on the rule's and the earlier zones, a unit test",
    ("code/crates/vigil-wing/src/staff.rs", "demo_policy"):
        "the demo home's dispatch policy as the room nodes run it, for a staff unit test",
}
"""The five scoring-only replays and tests (CAREHOME's (c): this check's named exceptions), by file
and function: they build care plans in the apartment's frame and send nothing to a node."""

SIM_PROVISIONING_DEFINITIONS = {
    ("code/crates/vigil-world/src/world.rs", "exit_zone_polygons", "exit_zone_polygons"):
        "its definition: the layout's exit zones in the apartment's frame, for the replays",
    ("code/crates/vigil-world/src/demo_home.rs", "care_plan", "exit_zone_polygons"):
        "demo_home::care_plan's definition: the layout-frame plan the replays use",
}
"""The functions the replays call, where they are defined (file, function, the name it calls)."""

APARTMENT_RASTERISER = "code/crates/vigil-world/src/apartment.rs"
OWN_RASTERISING = re.compile(r"\b(fill_segment|fill_box|fill_polygon\w*|Grid::new)\s*\(")


def _replays_named() -> str:
    return "; ".join(f"{p.rsplit('/', 1)[-1]} {f}" for p, f in SIM_PROVISIONING_REPLAYS)


def check_sim_provisioning(root: Path) -> list[Finding]:
    """T-PROV (ledger N-32): every simulator path provisions the product through
    `CommissionedMsg::from_reply` on the committed reply file. In the code lines (comments left
    out) of src/ and tests/ of every bus client crate (PROVISIONING_CLIENTS), it reports:
    (1) a CommissionedMsg, ConfirmedMapMsg or RobotMapMsg struct literal (from_reply, in
    vigil-nodes, is their one constructor); (2) RobotConfig or RobotReq::Configure (removed); (3) a
    care plan from the apartment layout's exit zones (`exit_zone_polygons(`, `demo_home::care_plan(`)
    outside the five scoring-only replays (SIM_PROVISIONING_REPLAYS) and the definitions they call
    (SIM_PROVISIONING_DEFINITIONS); a call's function is the nearest `fn` at or above it. And (4):
    vigil-world keeps no rasteriser of its own: apartment.rs's `pub fn rasterise` delegates to
    vigil-mapping's `floor_plan::rasterise_in` and marks no cell itself."""
    found = []
    for crate in PROVISIONING_CLIENTS:
        for part in ("src", "tests"):
            d = root / "code/crates" / crate / part
            if not d.is_dir():
                continue
            for f in sorted(d.rglob("*.rs")):
                r = rel(root, f)
                fn = None
                for k, line in code_lines(f):
                    named = FN_NAME.search(line)
                    if named:
                        fn = named.group(1)
                    for m in SIM_PROVISIONING_LITERAL.finditer(line):
                        if not SIM_PROVISIONING_TYPE_POSITION.search(line[:m.start()]):
                            found.append(Finding("N-32", "sim-provisioning", f"{r}:{k}:{m.group(1)} literal",
                                                 f"the simulator builds a {m.group(1)} field by field; "
                                                 "CommissionedMsg::from_reply on the committed reply file is its one constructor"))
                    for m in SIM_PROVISIONING_CONFIGURE.finditer(line):
                        found.append(Finding("N-32", "sim-provisioning", f"{r}:{k}:{m.group(1)}",
                                             f"{m.group(1)} is the removed simulator-only provisioning path; "
                                             "the robot is provisioned with RobotReq::Setup and RobotReq::Commissioned"))
                    for m in SIM_PROVISIONING_LAYOUT_EXITS.finditer(line):
                        name = m.group(1)
                        if (r, fn) in SIM_PROVISIONING_REPLAYS or (r, fn, name.rsplit("::", 1)[-1]) in SIM_PROVISIONING_DEFINITIONS:
                            continue
                        found.append(Finding("N-32", "sim-provisioning", f"{r}:{k}:{name}",
                                             f"a care plan from the apartment layout's exit zones ({name}, in fn {fn}); a room node is "
                                             "provisioned from its confirmed map (CarePlanMsg::from_commissioned). Only the five "
                                             f"scoring-only replays, which send nothing to a node, may: {_replays_named()}"))
    found += _own_rasteriser(root)
    return found


def _own_rasteriser(root: Path) -> list[Finding]:
    """(4) of check_sim_provisioning: the body of apartment.rs's `pub fn rasterise`, to the first
    closing brace at column 0, calls vigil_mapping::floor_plan's rasterise_in and marks nothing."""
    path = root / APARTMENT_RASTERISER
    if not path.is_file():
        return []
    lines = path.read_text(errors="replace").splitlines()
    start = next((i for i, l in enumerate(lines) if re.match(r"pub fn rasterise\s*\(", l)), None)
    if start is None:
        return [Finding("N-32", "sim-provisioning", f"{APARTMENT_RASTERISER}:rasterise",
                        "vigil-world's apartment rasteriser (`pub fn rasterise`) is not found, so its delegation to "
                        "vigil-mapping's floor_plan::rasterise_in cannot be checked")]
    end = next((i for i in range(start + 1, len(lines)) if lines[i] == "}"), len(lines))
    body = "\n".join(LINE_COMMENT.sub("", l) for l in lines[start:end + 1])
    own = sorted(set(OWN_RASTERISING.findall(body)))
    if "vigil_mapping::floor_plan" in body and re.search(r"\brasterise_in\s*\(", body) and not own:
        return []
    return [Finding("N-32", "sim-provisioning", f"{APARTMENT_RASTERISER}:rasterise",
                    "vigil-world rasterises the apartment itself"
                    + (f" ({', '.join(own)})" if own else "")
                    + "; its `rasterise` must only delegate to vigil-mapping's floor_plan::rasterise_in, the one rasteriser")]


SHIPPING_BUILDS = ("code/tools/qnx/build.sh", "code/tools/qnx/hil.sh", "tools/deploy_web.sh", "tools/cloud/stage_function.py")
"""Every script that builds (or stages for a remote build) a product binary for shipping: each runs
the feature firewall on what it builds before it builds it."""


def check_feature_firewall(root: Path) -> list[Finding]:
    """Every product package (feature_firewall.product_packages: every workspace member but the
    simulator and tool crates feature_firewall.NOT_SHIPPED names, with or without a binary), as its
    own build with its tests, resolves no checkpoint feature; and every shipping script checks."""
    import json
    import shutil
    import subprocess
    import feature_firewall
    manifest = root / "code/Cargo.toml"
    if not manifest.is_file():
        return []
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    p = subprocess.run([cargo, "metadata", "--format-version", "1", "--offline", "--manifest-path", str(manifest)],
                       capture_output=True, text=True)
    if p.returncode != 0:
        return [Finding("DEP-02", "feature-firewall", "cargo-metadata", f"cargo metadata failed: {p.stderr.strip()[-200:]}")]
    found = []
    for pkg in feature_firewall.product_packages(json.loads(p.stdout)):
        found += [Finding("DEP-02", "feature-firewall", pkg, msg) for msg in feature_firewall.check(cargo, manifest, [pkg])]
    return found + unchecked_shipping_builds(root)


def unchecked_shipping_builds(root: Path) -> list[Finding]:
    """A shipping script (SHIPPING_BUILDS) that does not run the feature firewall."""
    return [Finding("DEP-02", "feature-firewall", script,
                    "builds a product binary for shipping without checking the feature firewall first")
            for script in SHIPPING_BUILDS
            if (root / script).is_file() and "feature_firewall.py" not in read_text(root / script)]


CHECKS = {
    "dep-firewall": check_dep_firewall,
    "feature-firewall": check_feature_firewall,
    "firewall-grep": check_firewall_grep,
    "recorded-only": check_recorded_only,
    "sim-provisioning": check_sim_provisioning,
    "web-lint": check_web_lint,
    "modules": check_modules,
    "public-files": check_public_files,
}
