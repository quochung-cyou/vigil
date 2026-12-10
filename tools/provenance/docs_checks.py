"""Checks of the docs against the tree and the data.

- doc-paths:      every repository path a doc names (in `backticks` or a link) exists, except
                  paths that are local-only by design (gitignored datasets, vendor media).
- readme:         web/README.md names every route (as #/<route>) and every recording file;
                  README.md's status table lists every crate, and a status that says a crate
                  ran on QNX names QEMU (REAL-01).
- false-phrases:  status phrases known to be false fail (README "no code has been written",
                  PLAN "design only", "procedural only", "not yet in the loop", ...), and the
                  claims audit's overstatements (REAL_PHRASES, REAL-01); a shipped recording may
                  keep one only while its sha256 is the one docs/audit/stale_recordings.json pins.
- score-quotes:   a doc or a commit message that quotes the care-home detection score matches
                  the score recomputed from the shipped recording (C-07).
- site-map:       every route in web/src/app/routes.tsx is a row of docs/SITE_MAP.md with a purpose,
                  no two rows share a purpose (SITE-01), and a route the map calls a redirect is
                  one, not a page kept beside the one it repeats (DUP-01).
"""
from __future__ import annotations

import posixpath
import re
import shlex
from pathlib import Path

from data_checks import RECORDINGS, WING
from findings import NEW, Finding, load_json, read_text, rel, sha256_content

DOCS = ["README.md", "web/README.md", "perception/README.md", "docs", "hardware/robot", "assets/humans"]
TOP = ("code/", "web/", "docs/", "tools/", "perception/", "hardware/", "assets/", "reference/", "fixtures/")
LOCAL_ONLY = (
    "perception/data", "perception/runs", "perception/real", "perception/models-v2", "perception/runs-v2",
    "perception/data-v2", "reference/teton_media", "reference/datasheets", "reference/contact_sheets",
    "reference/_superseded", "code/target", "web/node_modules", "web/dist", "web/.deploy", "web/screenshots",
    "web/public/renders/stream/full",
)
"""Paths that exist only on a working machine (gitignored: datasets, runs, vendor media, builds)."""

DOC_IDS = {
    "docs/results/": "E-20",
    "docs/QNX.md": "D-08",
    "README.md": "M-01",
    "docs/PLAN.md": "M-02",
    "web/README.md": "C-17",
    "perception/README.md": "E-19",
    "docs/SITE_MAP.md": "SITE-01",
    "docs/audit/": "M-01",
}

TOKEN = re.compile(r"`([^`\s]+)`|\]\(([^)\s]+)\)")


def doc_files(root: Path) -> list[Path]:
    out = []
    for d in DOCS:
        p = root / d
        if p.is_file():
            out.append(p)
        elif p.is_dir():
            # Dated audit reports (docs/audit, docs/visual) describe a past tree: not checked.
            out += sorted(x for x in p.rglob("*.md") if not re.search(r"/(audit|visual)/", x.as_posix()))
    return out


def doc_id(path: str) -> str:
    best = ""
    for prefix in DOC_IDS:
        if (path == prefix or path.startswith(prefix)) and len(prefix) > len(best):
            best = prefix
    return DOC_IDS[best] if best else NEW


def candidate_path(token: str) -> str | None:
    t = token.strip().rstrip(".,;:)")
    if t.startswith(("http://", "https://", "#", "mailto:")):
        return None
    if any(c in t for c in "*<>{}$|?=") or "..." in t:
        return None
    t = re.sub(r"#.*$", "", t)
    t = re.sub(r":\d+(-\d+)?(,\d+(-\d+)?)*$", "", t)
    if t.startswith("crates/"):
        t = "code/" + t
    if not t.startswith(TOP):
        return None
    return t.rstrip("/")


CARGO_BIN = re.compile(r"-p\s+([\w-]+)(?:\s+--release)?\s+--bin\s+([\w-]+)")

# Fenced shell blocks: the paths their commands read are checked too (a reproduce
# command must not cite an input that is gone). Outputs are not inputs.
FENCE = re.compile(r"^(```|~~~)[ \t]*([\w-]*)[^\n]*\n(.*?)^\1[ \t]*$", re.M | re.S)
SHELL_LANGS = {"", "sh", "bash", "shell", "console"}
OUTPUT_FLAGS = ("--out", "--out-dir", "--site-dir", "-o")
REDIRECTS = (">", ">>", "2>", "&>")
OUTPUT_DIRS = ("target", "out")


def _read_path(token: str, cwd: str) -> str | None:
    """The repository path a command argument reads, resolved against the block's
    working directory, or None (not a path, an output dir, outside the repository)."""
    if "/" not in token or token.startswith("/"):
        return None
    p = posixpath.normpath(posixpath.join(cwd, token))
    if p == ".." or p.startswith("../"):
        return None
    if any(c in OUTPUT_DIRS or c.startswith("target-") for c in p.split("/")):
        return None
    return candidate_path(p)


def fenced_inputs(text: str) -> list[str]:
    """Paths the commands in a doc's shell code blocks read, in order. Each block
    starts at the repository root, or at code/ when it runs cargo before any `cd`;
    `cd DIR` moves it. The argument of an output flag and redirect targets are skipped,
    and so is a path an earlier command of the same block writes (`--out x` then `--model x`)."""
    out: list[str] = []
    for m in FENCE.finditer(text):
        if m.group(2) not in SHELL_LANGS:
            continue
        cwd: str | None = None
        written: set[str] = set()
        for line in m.group(3).replace("\\\n", " ").splitlines():
            for cmd in re.split(r"&&|;|\|", line):
                try:
                    toks = shlex.split(cmd, comments=True)
                except ValueError:
                    continue
                if not toks:
                    continue
                if toks[0] == "cd":
                    if len(toks) > 1:
                        cwd = posixpath.normpath(posixpath.join(cwd or "", toks[1]))
                    continue
                if cwd is None and toks[0] == "cargo":
                    cwd = "code"
                here = cwd or ""
                writes = False
                for t in toks[1:]:
                    if writes:
                        writes = False
                        written.add(posixpath.normpath(posixpath.join(here, t)))
                        continue
                    if t in OUTPUT_FLAGS or t in REDIRECTS:
                        writes = True
                        continue
                    if t.startswith(tuple(f"{f}=" for f in OUTPUT_FLAGS)):
                        written.add(posixpath.normpath(posixpath.join(here, t.split("=", 1)[1])))
                        continue
                    if t.startswith(REDIRECTS):
                        continue
                    value = t.split("=", 1)[1] if t.startswith("--") and "=" in t else t
                    if value.startswith("-"):
                        continue
                    p = _read_path(value, here)
                    if p and posixpath.normpath(posixpath.join(here, value)) not in written:
                        out.append(p)
    return out


def crate_bins(root: Path, crate: str) -> set[str] | None:
    """The binaries a crate builds (src/bin/*.rs and src/main.rs), or None if no such crate."""
    d = root / "code/crates" / crate
    if not (d / "Cargo.toml").is_file():
        return None
    bins = {p.stem for p in (d / "src/bin").glob("*.rs")} if (d / "src/bin").is_dir() else set()
    bins |= {p.parent.name for p in (d / "src/bin").glob("*/main.rs")} if (d / "src/bin").is_dir() else set()
    if (d / "src/main.rs").is_file():
        bins.add(crate)
    bins |= set(re.findall(r'\[\[bin\]\]\s*\n\s*name\s*=\s*"([\w-]+)"', (d / "Cargo.toml").read_text()))
    return bins


def check_doc_paths(root: Path) -> list[Finding]:
    """Paths (root- or doc-relative) and `cargo run -p <crate> --bin <bin>` commands must exist."""
    found = []
    for doc in doc_files(root):
        drel = rel(root, doc)
        text = doc.read_text(errors="replace")
        seen = set()
        for m in TOKEN.finditer(text):
            path = candidate_path(m.group(1) or m.group(2))
            if not path or path in seen or path.startswith(LOCAL_ONLY):
                continue
            seen.add(path)
            if not (root / path).exists() and not (doc.parent / path).exists():
                found.append(Finding(doc_id(drel), "doc-paths", f"{drel}:{path}", "names a path that does not exist"))
        for path in fenced_inputs(text):
            if path in seen or path.startswith(LOCAL_ONLY):
                continue
            seen.add(path)
            if not (root / path).exists():
                found.append(Finding(doc_id(drel), "doc-paths", f"{drel}:{path}",
                                     "a command in a code block reads a path that does not exist"))
        for crate, binary in sorted(set(CARGO_BIN.findall(text))):
            bins = crate_bins(root, crate)
            if bins is None:
                found.append(Finding(doc_id(drel), "doc-paths", f"{drel}:-p {crate}", "names a crate that does not exist"))
            elif binary not in bins:
                found.append(Finding(doc_id(drel), "doc-paths", f"{drel}:-p {crate} --bin {binary}",
                                     f"{crate} has no binary {binary} (it has: {', '.join(sorted(bins)) or 'none'})"))
    return found


QNX_RUN = re.compile(r"\b(?:ran|runs|running|run)\b(?:\s+[\w.-]+){0,3}?\s+QNX\b", re.I)
NEGATED = re.compile(r"\b(?:not|never|no|neither|nor)\b(?:\s+\w+){0,2}\s*$", re.I)


def qnx_runs_without_qemu(text: str) -> list[str]:
    """The sentences of `text` that claim a QNX run ("ran on QNX", "run as QNX processes") without
    naming QEMU, where every QNX run so far ran (QNX 8.0 x86_64, emulated; REAL-01). A negated
    claim ("not yet run on QNX") claims nothing. The website's probe applies the same rule
    (web/tools/lib/claims.mjs `qnxRunsWithoutQemu`)."""
    out: list[str] = []
    for sentence in re.split(r"(?<=[.!?;])\s+|\n+", text):
        if re.search("qemu", sentence, re.I):
            continue
        if any(not NEGATED.search(sentence[:m.start()]) for m in QNX_RUN.finditer(sentence)):
            if sentence.strip() not in out:
                out.append(sentence.strip())
    return out


def status_rows(readme: str) -> list[tuple[str, str]]:
    """(area, status) of every row of README.md's status table."""
    section = readme.split("## Status", 1)[1].split("\n## ", 1)[0] if "## Status" in readme else ""
    rows = []
    for line in section.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) == 3 and cells[0] not in ("area", "") and not set(cells[0]) <= set("-"):
            rows.append((cells[0], cells[1]))
    return rows


def check_readme(root: Path) -> list[Finding]:
    """README.md lists every crate, and a status that says a crate ran on QNX names QEMU (REAL-01);
    web/README.md lists every route and recording."""
    found = []
    top = root / "README.md"
    crates = root / "code/crates"
    if top.is_file() and crates.is_dir():
        top_text = top.read_text(errors="replace")
        for c in sorted(p.name for p in crates.iterdir() if (p / "Cargo.toml").is_file()):
            if f"`{c}`" not in top_text:
                found.append(Finding("M-01", "readme", f"crate:{c}", "README.md's status table does not list this crate"))
        for area, status in status_rows(top_text):
            for sentence in qnx_runs_without_qemu(status):
                found.append(Finding("REAL-01", "readme", f"status:{area[:60]}",
                                     f"says it ran on QNX without naming QEMU, where every QNX run so far ran: '{sentence[:160]}'"))
    readme = root / "web/README.md"
    routes = root / "web/src/app/routes.tsx"
    if not (readme.is_file() and routes.is_file()):
        return found
    text = readme.read_text(errors="replace")
    for seg in re.findall(r"path:\s*'([a-z][\w-]*)", routes.read_text()):
        if f"#/{seg}" not in text:
            found.append(Finding("C-17", "readme", f"route:{seg}", f"web/README.md does not describe #/{seg}"))
    families = name_families(text)
    for f in recording_files(root / RECORDINGS):
        if f.name not in text and not any(p.fullmatch(f.name) for p in families):
            found.append(Finding("C-17", "readme", f"recording:{f.name}", "web/README.md does not list this recording"))
    return found


def recording_files(rec: Path) -> list[Path]:
    """The recordings the site ships, plain or gzip; manifest.json is their provenance record."""
    if not rec.is_dir():
        return []
    return sorted(f for f in rec.iterdir()
                  if f.is_file() and f.name.endswith((".json", ".json.gz")) and f.name != "manifest.json")


FAMILY = re.compile(r"`(?:[^`\s<>]*/)?((?:[^`\s/<>]*<[^`<>\n]+>)+[^`\s/<>]*\.json(?:\.gz)?)`")
PLACEHOLDER = re.compile(r"<[^>]+>")


def name_families(text: str) -> list[re.Pattern[str]]:
    """Backticked file names with <placeholders> (`wing_night_apt-<N>.json.gz`): one pattern per
    family of files. A placeholder is one id segment (letters, digits, '-'), so that name does
    not also list the `wing_night_apt-<N>_perception.json.gz` beside it; only names with a
    literal stem of 3 or more characters count, so `<name>.json` lists nothing."""
    out = []
    for m in FAMILY.finditer(text):
        parts = PLACEHOLDER.split(m.group(1))
        stem = "".join(parts).removesuffix(".gz").removesuffix(".json")
        if len(stem) >= 3:
            out.append(re.compile(r"[A-Za-z0-9-]+".join(map(re.escape, parts))))
    return out


def phrase(words: str) -> re.Pattern[str]:
    """A case-insensitive phrase that may wrap across lines."""
    return re.compile(r"\s+".join(map(re.escape, words.split())), re.I)


FALSE_PHRASES = [
    (phrase("no code has been written"), ["README.md"], "M-01"),
    (re.compile(phrase("no code has been written").pattern + "|" + phrase("status: design only").pattern, re.I),
     ["docs/PLAN.md"], "M-02"),
    (phrase("all geometry and textures are procedural"), ["web/README.md"], "M-05"),
    (phrase("not yet in the loop"), ["web/public/recordings/*.json", "web/public/recordings/*.json.gz",
                                     "code/crates/*/src/**/*.rs"], "D-01"),
    (phrase("exactly what is not built yet"), ["web/src/**/*.tsx"], "D-21"),
]


RECORDING_GLOBS = ["web/public/recordings/*.json", "web/public/recordings/*.json.gz"]
CRATE_SOURCES = ["code/crates/*/src/**/*.rs"]
WEB_SOURCES = ["web/src/**/*.ts", "web/src/**/*.tsx"]

REAL_PHRASES = [
    ("real physics", phrase("simulated with real physics"), ["README.md", "web/README.md"]),
    ("physics simulator", phrase("runs against a physics simulator"), ["README.md", "web/README.md"]),
    ("executed physically", phrase("executed physically"), ["docs/*.md"] + CRATE_SOURCES + RECORDING_GLOBS),
    ("coupling is physical", phrase("coupling is physical"), ["docs/*.md"]),
    ("10 Hz physics", phrase("10 Hz physics"), CRATE_SOURCES + RECORDING_GLOBS),
    ("live push", phrase("live push"), ["README.md", "docs/*.md"]),
    ("runs on the robot", phrase("runs on the robot"), ["README.md"]),
    ("validated limits", phrase("validated 95 %"), CRATE_SOURCES + RECORDING_GLOBS),
    ("STI lower bound", phrase("conservative (a lower bound)"),
     ["docs/devices/*.md", "code/crates/vigil-audio/src/**/*.rs"]),
    ("30 mm lens note", phrase("30 mm lens aperture model"), CRATE_SOURCES + RECORDING_GLOBS),
    ("30 mm lens beam", phrase("30 mm lens beam"), CRATE_SOURCES + RECORDING_GLOBS),
    ("integrated rate", phrase("breathing is an integrated rate"), CRATE_SOURCES + RECORDING_GLOBS),
    ("capsule mannequins", phrase("capsule mannequins"), ["README.md"]),
    ("same engine", phrase("not yet the same engine"), ["README.md"]),
    ("audio fall response", phrase("fall response: two-way audio"), CRATE_SOURCES + RECORDING_GLOBS),
    ("room node saw it", phrase("as the room node saw it"), WEB_SOURCES),
    ("measured by radar", phrase("measured by radar"), WEB_SOURCES),
    ("product path latency", phrase("latency, product path"), WEB_SOURCES),
    ("care plan fall risk", phrase("fall risk from the care plan"), WEB_SOURCES),
    ("duvet at 850 nm", phrase("sees it at 850 nm through vigil-optics"), WEB_SOURCES),
    ("falls detected", phrase("falls detected"), ["web/src/pages/perception/*.tsx"]),
    ("running QNX", phrase("running QNX"), WEB_SOURCES + ["README.md", "web/README.md"]),
    ("hardware-in-the-loop", phrase("hardware-in-the-loop"),
     ["README.md", "web/README.md", "code/tools/qnx/*.sh", "code/crates/vigil-hil/src/**/*.rs"] + WEB_SOURCES),
    ("simulation bridge reads", phrase("which the simulation bridge reads"), ["code/drivers/irled/*.c"]),
    ("prototype built", phrase("Prototype = hackathon build"),
     ["hardware/robot/BOM.md", "code/crates/vigil-hw/src/docs.rs"]),
]
"""REAL-01, the claims audit of 2026-11-14: (label, phrase, files). Each phrase overstated the
evidence; the label names it in the finding's key (`<file>:<label>`)."""

STALE_DATA = "docs/audit/stale_recordings.json"
"""Published recordings that still carry a REAL-01 phrase from before the fix, each pinned by the
sha256 of its JSON content: the instances are allowed only in exactly that file. A regenerated
file has another sha256, so it must be clean."""


def stale_allowed(root: Path) -> dict[str, tuple[str, set[str]]]:
    """STALE_DATA's entries: path -> (content sha256, the phrase labels allowed in it)."""
    p = root / STALE_DATA
    if not p.is_file():
        return {}
    files = load_json(p).get("files", {})
    return {path: (e.get("sha256", ""), set(e.get("phrases", []))) for path, e in files.items()}


def check_false_phrases(root: Path) -> list[Finding]:
    found = []
    for pattern, globs, fid in FALSE_PHRASES:
        for g in globs:
            for f in sorted(root.glob(g)):
                if f.is_file() and pattern.search(read_text(f)):
                    found.append(Finding(fid, "false-phrases", rel(root, f), f"says '{pattern.pattern}', which is false"))
    allowed = stale_allowed(root)
    for label, pattern, globs in REAL_PHRASES:
        for f in sorted({f for g in globs for f in root.glob(g)}):
            if not (f.is_file() and pattern.search(read_text(f))):
                continue
            path = rel(root, f)
            sha, labels = allowed.get(path, ("", set()))
            if label in labels and sha256_content(f) == sha:
                continue
            found.append(Finding("REAL-01", "false-phrases", f"{path}:{label}",
                                 f"says '{pattern.pattern}', which overstates the evidence (claims audit, REAL-01)"))
    return found + walker_delivery_findings(root, allowed)


WALKER_DELIVERY = re.compile(
    r"\b(?:fetch|fetches|fetched|fetching|bring|brings|bringing|brought|tow|tows|towed|towing|deliver|delivers"
    r"|delivered|delivering|delivery)\b[^.;\n]{0,40}?\b(?:walker|walking aid|aid)\b"
    r"|\b(?:walker|walking aid|aid)\b[^.;\n]{0,25}?\b(?:delivered|delivery|brought by the robot|on the hitch"
    r"|tows|fetches|brings|delivers)\b", re.I)
"""A claim that the robot fetches, brings, tows or delivers the walker (walking aid). The page
probe's copy is web/tools/lib/claims.mjs `WALKER_DELIVERY`."""
WALKER_DESCOPED = re.compile(r"descoped on 2026-11-15", re.I)
WALKER_RECORD = "docs/results/walker_delivery_descoped.md"
WALKER_STUDIES = "docs/results/walker_delivery_descoped/"
"""The record's own evidence: its pre-registrations and studies, which describe the delivery they tested."""
WALKER_DOCS = ["README.md", "web/README.md", "perception/README.md", "docs/**/*.md"]


def walker_delivery_findings(root: Path, allowed: dict[str, tuple[str, set[str]]]) -> list[Finding]:
    """Walker delivery by the robot was descoped on 2026-11-15 (WALKER_RECORD). A doc may still
    describe it only as history: it must carry the descope banner (WALKER_DESCOPED), or be the
    record or one of its studies (WALKER_STUDIES). Dated audits are not checked; a doc whose owner is removing the claim may keep it
    while its sha256 is the one STALE_DATA pins under "walker delivery"."""
    found = []
    for f in sorted({f for g in WALKER_DOCS for f in root.glob(g)}):
        path = rel(root, f)
        if (not f.is_file() or path == WALKER_RECORD or path.startswith(WALKER_STUDIES)
                or re.search(r"(^|/)(audit|visual)/", path)):
            continue
        text = read_text(f)
        m = WALKER_DELIVERY.search(text)
        if m is None or WALKER_DESCOPED.search(text):
            continue
        sha, labels = allowed.get(path, ("", set()))
        if "walker delivery" in labels and sha256_content(f) == sha:
            continue
        found.append(Finding("REAL-01", "false-phrases", f"{path}:walker delivery",
                             f"says '{m.group(0)}' without the descope banner: walker delivery by the robot was "
                             f"descoped on 2026-11-15 ({WALKER_RECORD})"))
    return found


SCORE = [
    re.compile(r"\b(\d+)\s*/\s*(\d+)\s+(?:true\s+)?events?\s+detected", re.I),
    re.compile(r"\b(\d+)\s+of\s+(\d+)\s+(?:true\s+)?events?\s+detected", re.I),
]


def wing_score(root: Path) -> tuple[int, int] | None:
    path = root / RECORDINGS / WING
    if not path.is_file():
        return None
    # Detected of the detectable: an event no installed device can detect
    # (DetectionScore.notDetectable) is not the room node's to detect.
    det = [d for s in load_json(path).get("summaries", []) for d in s.get("detection", []) if not d.get("notDetectable")]
    return sum(d.get("detectedT") is not None for d in det), len(det)


def score_quote_findings(text: str, where: str, score: tuple[int, int]) -> list[Finding]:
    out = []
    for pattern in SCORE:
        for m in pattern.finditer(text):
            quoted = (int(m.group(1)), int(m.group(2)))
            if quoted != score:
                out.append(Finding("C-07", "score-quotes", f"{where}:{m.group(0)}",
                                   f"quotes {quoted[0]}/{quoted[1]} but the shipped care-home night has "
                                   f"{score[0]}/{score[1]} events detected"))
    return out


def check_score_quotes(root: Path, message: Path | None = None) -> list[Finding]:
    score = wing_score(root)
    if score is None:
        return []
    found = []
    for doc in doc_files(root):
        found += score_quote_findings(doc.read_text(errors="replace"), rel(root, doc), score)
    if message is not None:
        found += score_quote_findings(message.read_text(errors="replace"), "commit message", score)
    return found


def route_key(path: str) -> str:
    """'/t/:tenant/s/:site' and 't/:tenant/s/:site?' -> 't/:*/s/:*'; '/twin?apt=N' -> 'twin'; '/' -> ''."""
    p = path.strip().strip("`").split("?apt")[0].split("?")[0] if "?apt" in path else path.strip().strip("`")
    p = p.strip("/")
    return "/".join(":*" if s.startswith(":") else s for s in p.split("/") if s).replace("?", "")


def route_keys(path: str) -> list[str]:
    """A routes.tsx path's keys, with and without its optional trailing segments ('twin/:id?')."""
    segs = path.strip("/").split("/")
    keys = [route_key(path)]
    while segs and segs[-1].endswith("?"):
        segs = segs[:-1]
        keys.append(route_key("/".join(segs)))
    return keys


def route_objects(src: str) -> dict[str, tuple[list[str], str]]:
    """routes.tsx: route key -> (its keys, the text of its route object); the index route is ''.
    A layout route (one with `children:`, e.g. the app shell at `path: '/'`) is not a page:
    it is skipped, so it never takes the index route's '' key."""
    out = {}
    for m in re.finditer(r"\{\s*(index:\s*true|path:\s*'([^']+)')(.*?)\n\s*\},", src, re.S):
        if m.group(2) == "*" or re.search(r"\bchildren:", m.group(3)):
            continue
        keys = [""] if m.group(1).startswith("index") else route_keys(m.group(2))
        out[keys[0]] = (keys, m.group(3))
    return out


def site_map_rows(text: str) -> list[tuple[list[str], str]]:
    """The '## Routes' table of docs/SITE_MAP.md: (route keys of the row, its purpose)."""
    section = text.split("## Routes", 1)[1].split("\n## ", 1)[0] if "## Routes" in text else ""
    rows = []
    for line in section.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 3 or cells[0] == "route" or set(cells[0]) <= set("-: "):
            continue
        keys = [route_key(p) for p in re.findall(r"`([^`]+)`", cells[0])]
        rows.append((keys, re.sub(r"\*\*|`", "", cells[1]).strip()))
    return rows


def check_site_map(root: Path) -> list[Finding]:
    """Every route is in docs/SITE_MAP.md with a purpose; no two rows share a purpose; a route
    the map calls a redirect is one in routes.tsx (DUP-01: a page kept beside the one it repeats)."""
    sm, routes = root / "docs/SITE_MAP.md", root / "web/src/app/routes.tsx"
    if not (sm.is_file() and routes.is_file()):
        return []
    rows = site_map_rows(sm.read_text())
    mapped = {k: purpose for keys, purpose in rows for k in keys}
    objects = route_objects(routes.read_text())
    found = []
    for key, (keys, _) in sorted(objects.items()):
        hit = next((k for k in keys if k in mapped), None)
        if hit is None:
            found.append(Finding("SITE-01", "site-map", f"route:/{key}", "routes.tsx has a route docs/SITE_MAP.md does not list"))
        elif not mapped[hit]:
            found.append(Finding("SITE-01", "site-map", f"route:/{key}", "docs/SITE_MAP.md gives this route no purpose"))
    by_key = {k: body for keys, body in objects.values() for k in keys}
    seen: dict[str, list[str]] = {}
    for keys, purpose in rows:
        if "redirect" not in purpose.lower():
            seen.setdefault(purpose.lower(), []).extend(keys)
    for purpose, keys in sorted(seen.items()):
        if purpose and len(set(keys)) > 1 and sum(1 for ks, p in rows if p.lower() == purpose) > 1:
            found.append(Finding("SITE-01", "site-map", f"purpose:{purpose[:60]}", f"rows {keys} share one purpose"))
    for keys, purpose in rows:
        if "redirect" not in purpose.lower():
            continue
        for key in keys:
            body = by_key.get(key)
            if body is not None and not re.search(r"\bNavigate\b|\bredirect\(", body):
                found.append(Finding("DUP-01", "site-map", f"route:/{key}",
                                     "docs/SITE_MAP.md says this route redirects, but routes.tsx still renders a page"))
    return found


CHECKS = {
    "site-map": check_site_map,
    "doc-paths": check_doc_paths,
    "readme": check_readme,
    "false-phrases": check_false_phrases,
    "score-quotes": check_score_quotes,
}
