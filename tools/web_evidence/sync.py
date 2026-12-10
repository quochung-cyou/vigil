#!/usr/bin/env python3
"""Publish what the real system produced to the website, or check the copies.

Sources (single source of truth, never edited here):
  docs/results/qnx/          the QNX HIL run (code/tools/qnx/hil.sh): summary,
                             compare, bench, closed-loop reports, pinned
                             inputs, the per-call timings and the QNX console
  code/crates/vigil-nodes/   the message protocol (msg.rs), the names the
                             node processes attach under (names.rs), the
                             process binaries (bin/*.rs)
  vigil-vitals-lab vigil_radar_config_json
                             the ceiling radar as the product configures
                             it (RadarConfig, carrier, lens and antenna,
                             mount, chest SNR against distance), printed
                             by the product's own code; run through cargo
                             (ledger D-19: no Rust source is parsed here)
  code/crates/vigil-core/src/radar.rs
                             RadarConfig, whose frame rate the radar
                             calls are rated at (a source of the QNX part)
  fixtures/recordings/hil/night_bed_exit.json.gz
                             the recording the QNX run replayed, gzipped (its
                             JSON checked against the run's pinned sha256)
  docs/results/qnx/closed_loop_crates.json  (when the run has one)
                             every crate the closed loop ran, with its digest
                             at the run's commit (written by --record-crates in
                             the run's own tree)

The closed-loop crates are audit-only evidence, not gate-blocking sources: the
manifest records them under "evidence" (with the run's "commit"), as the
hardware manifest does, and --changed-crates lists the ones that differ in this
tree. The closed loop runs the whole World (vigil-hil's path-dependency closure,
nearly the whole workspace), so nearly every code commit changes one of them;
the blocking sources stay the node protocol, the process binaries, radar.rs,
hil.sh and the pinned recording.

Outputs (only ever written by this tool):
  web/public/qnx/            the JSON results copied byte for byte, plus
                             processes.json (QNX console: pidin, hogs, memory;
                             protocol enums; node names), calls.json (every
                             timed call's round trip in µs, per link),
                             events.json (the care events of the QNX and the
                             Linux open loop, one lane each, and the length
                             of the recording they replayed) and
                             manifest.json (sha256 of every source and output)
  web/public/radar/          ceiling_radar.json (the tool's JSON without its
                             run record) and manifest.json

    python3 tools/web_evidence/sync.py                write what differs, report
    python3 tools/web_evidence/sync.py --check        exit 1 if any output is missing or differs
    python3 tools/web_evidence/sync.py --part radar   only web/public/radar (or --part qnx)
    python3 tools/web_evidence/sync.py --part qnx --only events.json
                                                      only that output (repeatable), and in its
                                                      manifest only its line (see narrowed)
    python3 tools/web_evidence/sync.py --record-crates
                                                      in the run's tree: write closed_loop_crates.json
    python3 tools/web_evidence/sync.py --changed-crates
                                                      the closed-loop crates that differ here (JSON)

Everything is derived deterministically: --check recomputes every output in
memory and compares bytes. A source that does not parse is an error, never a
default. The radar values come from code, not data, so --check re-runs the
tool rather than trusting a source hash: a change anywhere in the code that
moves a value shows as a differing file. The tool's run record (commit, dirty
flag, command line) changes with every commit and is not published.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parents[2]
QNX_RESULTS = Path("docs/results/qnx")
NODES_SRC = Path("code/crates/vigil-nodes/src")
CORE_SRC = Path("code/crates/vigil-core/src")
HIL_SH = Path("code/tools/qnx/hil.sh")
RADAR_TOOL = ("vigil-vitals-lab", "vigil_radar_config_json")
RADAR_TOOL_SRC = Path("code/crates/vigil-vitals-lab/src/bin/vigil_radar_config_json.rs")
RADAR_TOOL_RUN = f"cargo run -q -p {RADAR_TOOL[0]} --bin {RADAR_TOOL[1]} -- --check"
RADAR_RUN_RECORD = "provenance"
"""The tool's run record: commit, dirty flag, command line. Not published (it changes per commit)."""
RADAR_REQUIRED = {
    "": ("device", "carrierHz", "speedOfLightMS", "wavelengthM", "pointSpacingM", "rangeM", "config",
         "radialResolutionFwhmM", "lens"),
    "config": ("profile", "startPoint", "numPoints", "stepLength", "sweepsPerFrame", "sweepRateHz", "frameRateHz"),
    "lens": ("diameterM", "hpbwDeg"),
}
"""What the website's loader (web/src/data/radar/ceilingRadar.ts) reads; a tool output without it is an error."""
PARTS = ("qnx", "radar")
RECORDING = Path("fixtures/recordings/hil/night_bed_exit.json.gz")
QNX_OUT = Path("web/public/qnx")
RADAR_OUT = Path("web/public/radar")
GENERATOR = "tools/web_evidence/sync.py"

# Copied byte for byte (closed-loop reports are picked up by pattern).
VERBATIM = ("summary.json", "compare.json", "bench.json", "inputs.sha256")
CLOSED_LOOP_GLOB = "closed_loop_*report.json"
RUN_MANIFEST = "run_manifest.jsonl"
"""hil.sh's record of a run: its first line names the commit and whether code/ was dirty."""
CRATES_RECORD = "closed_loop_crates.json"
"""The closed-loop crates and their digests at the run's commit (--record-crates)."""
CLOSED_LOOP_ROOT = Path("code/crates/vigil-hil")
"""The closed loop's driver: it and its path dependencies are every crate the closed loop runs."""
CODE = Path("code")
DIGEST_RULE = ("dir: + sha256 of one '<sha256 of the file>  <path from the repository root>' line, "
               "newline-terminated, per git-tracked file under the crate's directory, sorted by path")

# Which request each timed sequence of qnx_run.json carries (code/crates/vigil-hil:
# radar.rs times every CeilingReq::Radar frame; resim.rs times one CareReq::Observe
# per frame and the two RobotReq::Tick per frame, not the untimed Alert/Scan acks).
TIMED_CALLS = (
    {"link": "gateway->vigil-ceiling-1", "node": "CEILING", "request": ("CeilingReq", "Radar"),
     "run": "open loop: 9 radar cases", "ipc": ("radar", "ipc_ns"), "handler": ("radar", "node_ns")},
    {"link": "gateway->vigil-care", "node": "CARE", "request": ("CareReq", "Observe"),
     "run": "open loop: the night recording replayed", "ipc": ("resim", "care_ipc_ns"),
     "handler": ("resim", "care_node_ns")},
    {"link": "gateway->vigil-robot", "node": "ROBOT", "request": ("RobotReq", "Tick"),
     "run": "open loop: the night recording replayed", "ipc": ("resim", "robot_ipc_ns"),
     "handler": ("resim", "robot_node_ns")},
)


class SourceError(Exception):
    """A source is missing or does not have the expected shape."""


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read(root: Path, rel: Path) -> bytes:
    path = root / rel
    if not path.exists():
        raise SourceError(f"missing source {rel}")
    return path.read_bytes()


def one(pattern: str, text: str, what: str, flags: int = 0) -> re.Match[str]:
    """The single match of `pattern`; anything else is an error."""
    found = list(re.finditer(pattern, text, flags))
    if len(found) != 1:
        raise SourceError(f"{what}: expected exactly one match, found {len(found)}")
    return found[0]


# ---- Rust sources --------------------------------------------------------------


def parse_enums(src: str) -> dict[str, list[dict[str, str]]]:
    """Every `pub enum` of a Rust file: its variants in order, with their doc comments."""
    enums: dict[str, list[dict[str, str]]] = {}
    lines = src.splitlines()
    i = 0
    while i < len(lines):
        m = re.match(r"^pub enum (\w+) \{\s*$", lines[i])
        i += 1
        if not m:
            continue
        variants: list[dict[str, str]] = []
        doc: list[str] = []
        while i < len(lines) and lines[i] != "}":
            line = lines[i]
            d = re.match(r"^    /// ?(.*)$", line)
            v = re.match(r"^    ([A-Z]\w*)\s*(?:[({,]|$)", line)
            if d:
                doc.append(d.group(1).strip())
            elif v:
                variants.append({"name": v.group(1), "doc": " ".join(doc)})
                doc = []
            elif not line.startswith("        ") and line.strip() not in ("", "},", "}", "),"):
                doc = []
            i += 1
        if i >= len(lines):
            raise SourceError(f"enum {m.group(1)} is not closed")
        enums[m.group(1)] = variants
    return enums


def parse_names(src: str) -> dict[str, str]:
    """`pub const NAME: &str = "value";` constants."""
    return dict(re.findall(r'^pub const (\w+): &str = "([^"]+)";', src, re.M))


def first_doc_line(src: str, what: str) -> str:
    return one(r"\A//! (.+)$", src, what, re.M).group(1).strip()


# ---- the ceiling radar, from the product's own code ------------------------------


def cargo_path() -> str:
    return shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")


def run_radar_tool(root: Path, cargo: str | None = None) -> bytes:
    """vigil_radar_config_json --check (prints its JSON), built from root's workspace. Cargo
    honours CARGO_TARGET_DIR and CARGO_BUILD_JOBS from the environment (tools/gate.sh sets both)."""
    cmd = [cargo or cargo_path(), "run", "-q", "-p", RADAR_TOOL[0], "--bin", RADAR_TOOL[1], "--", "--check"]
    try:
        p = subprocess.run(cmd, cwd=root / "code", capture_output=True, timeout=1800)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise SourceError(f"could not run {RADAR_TOOL[1]}: {e}") from e
    if p.returncode != 0:
        tail = " | ".join(p.stderr.decode(errors="replace").strip().splitlines()[-4:])
        raise SourceError(f"{RADAR_TOOL[1]} failed (exit {p.returncode}): {tail}")
    return p.stdout


def radar_from_tool(stdout: bytes) -> dict:
    """The tool's JSON, checked for what the website reads, without its run record."""
    try:
        doc = json.loads(stdout)
    except (json.JSONDecodeError, UnicodeDecodeError) as e:
        raise SourceError(f"{RADAR_TOOL[1]} did not print JSON: {e}") from e
    if not isinstance(doc, dict):
        raise SourceError(f"{RADAR_TOOL[1]} printed {type(doc).__name__}, not an object")
    for section, keys in RADAR_REQUIRED.items():
        obj = doc if not section else doc.get(section)
        if not isinstance(obj, dict):
            raise SourceError(f"{RADAR_TOOL[1]}: '{section}' is not an object")
        missing = [k for k in keys if obj.get(k) is None]
        if missing:
            where = f"{section}." if section else ""
            raise SourceError(f"{RADAR_TOOL[1]}: no {', '.join(where + k for k in missing)}")
    return {k: v for k, v in doc.items() if k != RADAR_RUN_RECORD}


# ---- QNX console ----------------------------------------------------------------


def size_k(text: str) -> float:
    """pidin / hogs sizes ("24M", "2248K", "2760k", "4096") in KiB."""
    m = re.fullmatch(r"([0-9.]+)([MmKk]?)", text)
    if not m:
        raise SourceError(f"size {text!r}")
    value = float(m.group(1))
    unit = m.group(2).upper()
    return value * 1024 if unit == "M" else value if unit == "K" else value / 1024


def blocks(console: str, tag: str) -> list[list[str]]:
    """The lines between VIGIL-<tag>-BEGIN and VIGIL-<tag>-END, per block."""
    out: list[list[str]] = []
    current: list[str] | None = None
    for raw in console.splitlines():
        line = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", raw)
        if line.endswith(f"VIGIL-{tag}-BEGIN"):
            current = []
        elif line.endswith(f"VIGIL-{tag}-END"):
            if current is None:
                raise SourceError(f"VIGIL-{tag}-END without BEGIN")
            out.append(current)
            current = None
        elif current is not None:
            current.append(line)
    if current is not None:
        raise SourceError(f"VIGIL-{tag} block not closed")
    return out


def parse_console(console: str) -> dict:
    ready = one(r"^VIGIL-READY (.+)$", console, "VIGIL-READY line", re.M).group(1).strip()
    # Each process's start-up line (code/crates/vigil-nodes/src/bin/*.rs): "<binary>: serving
    # <name>", after what else it reports first ("care-node: boot 1 (nonce …; counter in …),
    # serving vigil-care"), and "<binary>: listening on <addr>", before what it says of the link
    # ("gateway: listening on 0.0.0.0:7711 (Noise IK, 1 allowed host key(s))").
    serving = dict((b, n) for b, n in re.findall(r"^([\w-]+): (?:.*, )?serving ([\w-]+)$", console, re.M))
    listening = dict(re.findall(r"^([\w-]+): listening on (\S+)(?: \(.*\))?$", console, re.M))
    pidin = blocks(console, "PIDIN")
    if len(pidin) != 1:
        raise SourceError(f"expected one VIGIL-PIDIN block, found {len(pidin)}")
    procs = []
    for line in pidin[0]:
        m = re.match(r"^\s*(\d+)\s+\./([\w-]+)\s+\d+\s+.*?\s(\d+[a-z])\s*$", line)
        if m:
            procs.append({"pid": int(m.group(1)), "binary": m.group(2), "priority": m.group(3)})
    if not procs:
        raise SourceError("no processes in VIGIL-PIDIN")
    pids = {p["pid"] for p in procs}

    hogs = []
    hogs_valid = []
    vcpus = None
    for block in blocks(console, "HOGS"):
        sample: dict[int, dict] = {}
        idle = 0
        valid = True
        for line in block:
            m = re.match(r"^\s*(\d+)\s+(.+?)\s+(\d+)\s+(\d+)%\s+(\d+)%\s+(\S+)\s+\S+\s*$", line)
            if not m:
                continue
            if m.group(2) == "[idle]":
                idle += 1
                continue
            # A process above 100 % of one CPU in a 5 s sample means the block counts
            # since boot (hogs' first block), not the sample window: not a measurement.
            valid &= int(m.group(5)) <= 100
            pid = int(m.group(1))
            if pid in pids:
                sample[pid] = {"msec": int(m.group(3)), "sysPct": int(m.group(5)), "memoryK": size_k(m.group(6))}
        if idle:
            if vcpus not in (None, idle):
                raise SourceError(f"hogs samples disagree on the CPU count ({vcpus} vs {idle})")
            vcpus = idle
        hogs.append(sample)
        hogs_valid.append(valid)

    mem = []
    for block in blocks(console, "MEM"):
        sample = {}
        current = None
        for line in block:
            m = re.match(r"^\s*(\d+)\s+\d+\s+\./([\w-]+)\s+(\S+)\s+(\w+)\s+(\S+)\s+(\S+)\s+(\S+)/(\S+)\s*$", line)
            if m and int(m.group(1)) in pids:
                current = int(m.group(1))
                sample[current] = {
                    "state": m.group(4),
                    "codeK": size_k(m.group(5)),
                    "dataK": size_k(m.group(6)),
                    "stackK": size_k(m.group(7)),
                    "stackMaxK": size_k(m.group(8)),
                    "heapK": 0.0,
                }
                continue
            h = re.match(r"^\s+\*\*heap\*\*\s+@\w+\s+\(\s*\d+\)\s+(\S+)\s*$", line)
            if h and current is not None:
                sample[current]["heapK"] += size_k(h.group(1))
        mem.append(sample)
    return {"os": ready, "serving": serving, "listening": listening, "processes": procs,
            "hogs": hogs, "hogs_valid": hogs_valid, "vcpus": vcpus, "mem": mem}


def derive_processes(console: str, hil_sh: str, msg_rs: str, names_rs: str, bins: dict[str, str]) -> dict:
    parsed = parse_console(console)
    sample = one(r"hogs -i (\d+) -s (\d+)", hil_sh, "hogs command in hil.sh")
    names = parse_names(names_rs)
    enums = parse_enums(msg_rs)
    by_name = {v: k for k, v in names.items()}
    processes = []
    for p in parsed["processes"]:
        binary = p["binary"]
        if binary not in bins:
            raise SourceError(f"process {binary} has no source bin/{binary}.rs")
        registered = parsed["serving"].get(binary)
        if registered is not None and registered not in by_name:
            raise SourceError(f"{binary} serves {registered}, which names.rs does not define")
        processes.append({
            "binary": binary,
            "pid": p["pid"],
            "priority": p["priority"],
            "registeredName": registered,
            "nameConst": by_name.get(registered) if registered else None,
            "listen": parsed["listening"].get(binary),
            "purpose": bins[binary],
            "cpu": [s[p["pid"]] for s, ok in zip(parsed["hogs"], parsed["hogs_valid"]) if ok and p["pid"] in s],
            "memory": [s[p["pid"]] for s in parsed["mem"] if p["pid"] in s],
        })
    return {
        "generator": GENERATOR,
        "os": parsed["os"],
        "vcpus": parsed["vcpus"],
        "hogs": {"iterations": int(sample.group(1)), "sampleS": int(sample.group(2)),
                 "samples": sum(parsed["hogs_valid"]),
                 "rejected": len(parsed["hogs"]) - sum(parsed["hogs_valid"]),
                 "rejectRule": "a block where any process exceeds 100 % SYS counts since boot; dropped"},
        "names": names,
        "protocol": {k: v for k, v in enums.items() if k.endswith(("Req", "Rep"))},
        "processes": processes,
    }


# ---- per-call timings -------------------------------------------------------------


def us(values: list, what: str) -> list[float]:
    out = []
    for v in values:
        if not isinstance(v, (int, float)) or v < 0:
            raise SourceError(f"{what}: bad timing {v!r}")
        out.append(round(v / 1000.0, 1))
    return out


def derive_calls(qnx_run: dict, recording_meta: dict, radar: dict, enums: dict) -> dict:
    """Every timed call's round trip and handler time (µs, 0.1 µs), per link, with its measured rate."""
    links = []
    for spec in TIMED_CALLS:
        enum, variant = spec["request"]
        if variant not in [v["name"] for v in enums.get(enum, [])]:
            raise SourceError(f"{enum}::{variant} is not in msg.rs")
        section, field = spec["ipc"]
        if section == "radar":
            cases = qnx_run["radar"]
            ipc = [x for c in cases for x in c[field]]
            handler = [x for c in cases for x in c[spec["handler"][1]]]
            frames = sum(c["frames"] for c in cases)
            if frames != len(ipc):
                raise SourceError(f"radar: {frames} frames but {len(ipc)} timed calls")
            rate = radar["config"]["frameRateHz"]
            rate_source = (f"{len(ipc)} frames, one call each, at the RadarConfig frame rate "
                           f"({rate:g} Hz) over {len(cases)} cases")
        else:
            run = qnx_run[section]
            ipc = run[field]
            handler = run[spec["handler"][1]]
            duration = float(recording_meta["durationS"])
            rate = len(ipc) / duration
            rate_source = f"{len(ipc)} calls over the {duration:g} s recording"
        if len(ipc) != len(handler):
            raise SourceError(f"{spec['link']}: {len(ipc)} round trips but {len(handler)} handler times")
        links.append({
            "link": spec["link"],
            "nodeConst": spec["node"],
            "request": f"{enum}::{variant}",
            "run": spec["run"],
            "count": len(ipc),
            "ratePerS": rate,
            "rateSource": rate_source,
            "roundTripUs": us(ipc, spec["link"]),
            "handlerUs": us(handler, spec["link"]),
        })
    return {"generator": GENERATOR, "bus": qnx_run["bus"], "os": qnx_run["os"],
            "timestamps": None, "unit": "us", "links": links}


EVENT_FIELDS = ("t", "kind", "severity", "source", "message")


def derive_events(qnx_run: dict, linux_run: dict, recording_meta: dict) -> dict:
    """events.json: the care events each OS's open loop produced from the same recording
    (resim.events of qnx_run.json and linux_run.json), in order, one lane per OS, and the
    length of that recording (its meta.durationS), the span the open loops ran over (#266)."""
    duration = recording_meta.get("durationS")
    if isinstance(duration, bool) or not isinstance(duration, (int, float)) or not duration > 0:
        raise SourceError(f"{RECORDING}: meta.durationS is {duration!r}, not a length in seconds")

    def lane(run: dict, what: str) -> dict:
        events = (run.get("resim") or {}).get("events")
        if not isinstance(events, list):
            raise SourceError(f"{what}: no resim.events list")
        out = []
        for i, e in enumerate(events):
            if not isinstance(e, dict) or any(k not in e for k in EVENT_FIELDS):
                raise SourceError(f"{what}: resim.events[{i}] lacks one of {', '.join(EVENT_FIELDS)}")
            t = float(e["t"])
            if not 0 <= t <= duration:
                raise SourceError(f"{what}: resim.events[{i}] at {t:g} s lies outside the "
                                  f"{duration:g} s recording the run replayed")
            out.append({"t": t, **{k: str(e[k]) for k in EVENT_FIELDS[1:]}})
        if "os" not in run:
            raise SourceError(f"{what}: no os")
        return {"os": str(run["os"]), "events": out}
    return {"generator": GENERATOR, "durationS": float(duration),
            "qnx": lane(qnx_run, "qnx_run.json"), "linux": lane(linux_run, "linux_run.json")}


# ---- outputs ----------------------------------------------------------------------


def dump(obj, compact: bool = False) -> bytes:
    if compact:
        return (json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
    return (json.dumps(obj, ensure_ascii=False, indent=1) + "\n").encode()


def pinned_recording_sha(inputs: str) -> str:
    return one(r"^([0-9a-f]{64})\s+recording\.json$", inputs, "recording.json in inputs.sha256", re.M).group(1)


def git(root: Path, *args: str) -> str:
    out = subprocess.run(["git", "-C", str(root), *args], capture_output=True)
    if out.returncode != 0:
        raise SourceError(f"git {' '.join(args)}: {out.stderr.decode(errors='replace').strip()}")
    return out.stdout.decode()


def crate_closure(root: Path, start: Path = CLOSED_LOOP_ROOT) -> list[Path]:
    """`start` and every crate it depends on through [dependencies] and target-specific
    dependencies, transitively: a `path` dependency, or a `workspace = true` one whose
    code/Cargo.toml [workspace.dependencies] entry has a path. Dev-dependencies are left
    out (they are not in the binaries); crates from crates.io are not ours to digest."""
    ws = tomllib.loads(read(root, CODE / "Cargo.toml").decode()).get("workspace", {}).get("dependencies", {})
    seen: set[Path] = set()
    todo = [start]
    while todo:
        crate = todo.pop()
        if crate in seen:
            continue
        seen.add(crate)
        manifest_toml = tomllib.loads(read(root, crate / "Cargo.toml").decode())
        tables = [manifest_toml.get("dependencies", {})]
        tables += [t.get("dependencies", {}) for t in manifest_toml.get("target", {}).values()]
        for deps in tables:
            for name, spec in deps.items():
                if not isinstance(spec, dict):
                    continue
                if "path" in spec:
                    todo.append(Path(os.path.normpath(crate / spec["path"])))
                elif spec.get("workspace") and isinstance(ws.get(name), dict) and "path" in ws[name]:
                    todo.append(Path(os.path.normpath(CODE / ws[name]["path"])))
    return sorted(seen, key=str)


def digest_lines(entries: dict[str, str]) -> str:
    """DIGEST_RULE over (path → file sha256); vigil-hw's export.rs digest_lines is the same,
    and both are held to dir_digest_vector.json."""
    lines = "".join(f"{sha}  {path}\n" for path, sha in sorted(entries.items()))
    return "dir:" + sha256_bytes(lines.encode())


def dir_digest(root: Path, rel: Path) -> str:
    """DIGEST_RULE: changes with any tracked file's content, a file added to git or removed;
    untracked files do not count."""
    files = [p for p in git(root, "ls-files", "-z", "--", str(rel)).split("\0") if p]
    if not files:
        raise SourceError(f"{rel}: git tracks no file under it")
    return digest_lines({f: sha256_bytes(read(root, Path(f))) for f in files})


def record_crates(root: Path) -> bytes:
    """closed_loop_crates.json for the run whose results are in `root`'s docs/results/qnx, from
    `root`'s own files: refused unless `root` is checked out at the run's commit, the run recorded
    clean code, and code/ has no uncommitted change now (so the digests are of what ran)."""
    lines = read(root, QNX_RESULTS / RUN_MANIFEST).decode().splitlines()
    first = json.loads(lines[0]) if lines else {}
    head = git(root, "rev-parse", "HEAD").strip()
    if first.get("commit") != head:
        raise SourceError(f"{QNX_RESULTS / RUN_MANIFEST}: the run is at {first.get('commit')}, this tree at "
                          f"{head}: record the crates in the run's own tree")
    if first.get("dirty") is not False:
        raise SourceError(f"{QNX_RESULTS / RUN_MANIFEST}: the run did not record clean code (dirty: "
                          f"{first.get('dirty')}), so its crates are not those of commit {head}")
    if git(root, "status", "--porcelain", "--", str(CODE)).strip():
        raise SourceError(f"{CODE}/ has uncommitted changes: the digests would not be the run's")
    crates = crate_closure(root)
    return dump({
        "generator": f"{GENERATOR} --record-crates",
        "commit": head,
        "root": str(CLOSED_LOOP_ROOT),
        "digest": DIGEST_RULE,
        "crates": {str(c): dir_digest(root, c) for c in crates},
    })


def changed_crates(root: Path, record: dict) -> dict:
    """Against a crates record (the published evidence): which of the crates the closed loop
    ran differ in `root` now (or are gone), and which it depends on now but did not run."""
    ran = record.get("crates", {})
    now = {str(c) for c in crate_closure(root)}

    def differs(crate: str, digest: str) -> bool:
        try:
            return dir_digest(root, Path(crate)) != digest
        except SourceError:  # gone, or nothing under it tracked any more
            return True

    changed = [c for c, d in sorted(ran.items()) if differs(c, d)]
    return {"commit": record.get("commit"), "crates": len(ran), "changed": changed,
            "added": sorted(now - set(ran))}


RadarTool = Callable[[Path], bytes]
"""Runs vigil_radar_config_json for a repository root and returns what it printed."""


def manifest(sources: dict[Path, bytes], files: dict[str, bytes], used: list[Path], **extra) -> bytes:
    return dump({
        "generator": GENERATOR,
        **extra,
        "sources": {str(p): sha256_bytes(sources[p]) for p in sorted(used, key=str)},
        "outputs": {name: sha256_bytes(data) for name, data in sorted(files.items())},
    })


def build(root: Path, parts: tuple[str, ...] = PARTS, radar_tool: RadarTool = run_radar_tool) -> dict[Path, bytes]:
    """The outputs of the chosen parts (path relative to the repo root → bytes), with their
    manifests. The QNX part needs the radar's frame rate, so it runs the radar tool too."""
    radar = radar_from_tool(radar_tool(root))
    out: dict[Path, bytes] = {}
    if "qnx" in parts:
        out.update(build_qnx(root, radar))
    if "radar" in parts:
        files = {"ceiling_radar.json": dump(radar)}
        sources = {RADAR_TOOL_SRC: read(root, RADAR_TOOL_SRC)}
        out.update({RADAR_OUT / name: data for name, data in files.items()})
        out[RADAR_OUT / "manifest.json"] = manifest(sources, files, [RADAR_TOOL_SRC], command=RADAR_TOOL_RUN)
    return out


def build_qnx(root: Path, radar: dict) -> dict[Path, bytes]:
    """web/public/qnx: the run's files, processes.json, calls.json, events.json and the manifest."""
    sources: dict[Path, bytes] = {}

    def src(rel: Path) -> bytes:
        sources[rel] = read(root, rel)
        return sources[rel]

    qnx: dict[str, bytes] = {}
    for name in VERBATIM:
        qnx[name] = src(QNX_RESULTS / name)
    for path in sorted((root / QNX_RESULTS).glob(CLOSED_LOOP_GLOB)):
        qnx[path.name] = src(QNX_RESULTS / path.name)

    inputs = qnx["inputs.sha256"].decode()
    # The HIL's input fixture is gzip; its JSON is what the run replayed (the
    # pin). The manifest records the file as it is, like every input, and
    # fixtures/manifest.json ties the file to its JSON's sha256.
    raw = read(root, RECORDING)
    recording = gzip.decompress(raw) if raw[:2] == b"\x1f\x8b" else raw
    sources[RECORDING] = raw
    if sha256_bytes(recording) != pinned_recording_sha(inputs):
        raise SourceError(f"{RECORDING}: its JSON's sha256 {sha256_bytes(recording)} is not the recording the "
                          f"QNX run replayed ({pinned_recording_sha(inputs)} in inputs.sha256): re-run "
                          "code/tools/qnx/hil.sh on it, or point RECORDING at the run's input")
    meta = json.loads(recording)["meta"]

    msg_rs = src(NODES_SRC / "msg.rs").decode()
    names_rs = src(NODES_SRC / "names.rs").decode()
    bins = {}
    for path in sorted((root / NODES_SRC / "bin").glob("*.rs")):
        rel = NODES_SRC / "bin" / path.name
        bins[path.stem] = first_doc_line(src(rel).decode(), str(rel))
    # The radar calls are rated at RadarConfig's frame rate, which vigil-core's radar.rs sets.
    src(CORE_SRC / "radar.rs")
    processes = derive_processes(src(QNX_RESULTS / "console.txt").decode(), src(HIL_SH).decode(),
                                 msg_rs, names_rs, bins)
    qnx_run = json.loads(src(QNX_RESULTS / "qnx_run.json"))
    calls = derive_calls(qnx_run, meta, radar, processes["protocol"])
    events = derive_events(qnx_run, json.loads(src(QNX_RESULTS / "linux_run.json")), meta)
    # Compact, like calls.json: a run's console holds a hogs and a memory block every 20 s,
    # so a closed loop of hours gives each process hundreds of samples (deploy budget).
    qnx["processes.json"] = dump(processes, compact=True)
    qnx["calls.json"] = dump(calls, compact=True)
    qnx["events.json"] = dump(events)

    # The crates the closed loop ran, when the run has their record: copied like the other
    # results, and their digests in the manifest as audit-only evidence (not "sources",
    # which the provenance check holds against this tree), with the run's commit.
    extra = {}
    if (root / QNX_RESULTS / CRATES_RECORD).is_file():
        qnx[CRATES_RECORD] = src(QNX_RESULTS / CRATES_RECORD)
        record = json.loads(qnx[CRATES_RECORD])
        if not isinstance(record.get("crates"), dict) or not record.get("commit"):
            raise SourceError(f"{QNX_RESULTS / CRATES_RECORD}: no crates or no commit (write it with --record-crates)")
        extra = {"commit": record["commit"], "evidence": dict(sorted(record["crates"].items()))}

    out = {QNX_OUT / name: data for name, data in qnx.items()}
    out[QNX_OUT / "manifest.json"] = manifest(sources, qnx, list(sources), **extra)
    return out


def narrowed(root: Path, outputs: dict[Path, bytes], only: tuple[str, ...]) -> dict[Path, bytes]:
    """What --only writes (#266): the named outputs as built, and the manifest of each one's
    part as published with only those outputs' lines changed. Every other output, and every
    source sha256 the manifest records, stays byte for byte as published.

    For an output derived from the run's own files alone (events.json: qnx_run.json,
    linux_run.json and the recording the run replayed, already recorded), when the other files
    must stay the run's: processes.json and the source sha256s of a part whose sources moved on
    since the run (ledger D-07) wait for the next run, which syncs them all. A name the chosen
    parts do not produce, the manifest itself, an output the published manifest does not list,
    and a manifest not as this tool writes it are refused (the full sync is the one for those)."""
    picked: dict[Path, bytes] = {}
    for name in only:
        hits = [rel for rel in outputs if rel.name == name and name != "manifest.json"]
        if not hits:
            made = sorted({rel.name for rel in outputs if rel.name != "manifest.json"})
            raise SourceError(f"--only {name}: the part(s) chosen produce no {name} "
                              f"(they produce {', '.join(made)}; their manifest follows them)")
        picked.update((rel, outputs[rel]) for rel in hits)
    for d in sorted({rel.parent for rel in picked}, key=str):
        rel = d / "manifest.json"
        raw = read(root, rel)
        published = json.loads(raw)
        if dump(published) != raw:
            raise SourceError(f"--only: {rel} is not as this tool writes it; run the full sync")
        lines = published.get("outputs")
        for out in sorted((p for p in picked if p.parent == d), key=str):
            if not isinstance(lines, dict) or out.name not in lines:
                raise SourceError(f"--only {out.name}: {rel} lists no {out.name} to update; "
                                  "a new output needs the full sync")
            lines[out.name] = sha256_bytes(picked[out])
        picked[rel] = dump(published)
    return picked


def stale(root: Path, outputs: dict[Path, bytes], parts: tuple[str, ...] = PARTS) -> list[Path]:
    """Files in the chosen parts' output directories that this tool no longer produces."""
    found = []
    for d in [{"qnx": QNX_OUT, "radar": RADAR_OUT}[p] for p in parts]:
        if (root / d).exists():
            found += [d / p.name for p in sorted((root / d).iterdir()) if p.is_file() and d / p.name not in outputs]
    return found


def run(root: Path, check: bool, log=print, parts: tuple[str, ...] = PARTS,
        radar_tool: RadarTool = run_radar_tool, only: tuple[str, ...] = ()) -> int:
    """Writes (or with `check`, compares) the chosen parts' outputs; with `only`, a write of
    just those outputs and their manifests' lines (narrowed). A check always compares every
    output of the parts."""
    if check and only:
        log("ERROR: --only writes; --check compares every output")
        return 2
    try:
        outputs = build(root, parts, radar_tool)
        if only:
            outputs = narrowed(root, outputs, only)
    except (SourceError, KeyError, ValueError) as e:
        log(f"ERROR: {e}")
        return 1
    bad = 0
    for rel, data in outputs.items():
        path = root / rel
        if path.exists() and path.read_bytes() == data:
            log(f"ok      {rel}")
            continue
        if check:
            bad += 1
            log(f"DIFFERS {rel}" if path.exists() else f"MISSING {rel}")
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        log(f"wrote   {rel}")
    # A narrow write leaves the other files alone; the full check still names any stale one.
    for rel in [] if only else stale(root, outputs, parts):
        bad += 1
        log(f"STALE   {rel} (not produced by {GENERATOR})")
    if bad:
        log(f"check: {bad} problem(s)" if check else f"note: {bad} stale file(s) to remove by hand")
        return 1 if check else 0
    log("check: OK" if check else "sync: OK")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="verify only; write nothing")
    ap.add_argument("--part", choices=("all",) + PARTS, default="all",
                    help="only web/public/qnx or only web/public/radar (default: both)")
    ap.add_argument("--cargo", help="the cargo that builds the radar tool (default: cargo on PATH, or ~/.cargo/bin)")
    ap.add_argument("--only", action="append", default=[], metavar="FILE",
                    help="write only this output of the chosen part (repeatable) and, in its manifest, only "
                         "its line; every other output and source sha256 stays as published (not with --check)")
    ap.add_argument("--record-crates", action="store_true",
                    help=f"in the run's own tree: write {QNX_RESULTS / CRATES_RECORD}, then sync as usual")
    ap.add_argument("--changed-crates", action="store_true",
                    help="print, as JSON, the closed-loop crates whose digest here differs from the published evidence")
    ap.add_argument("--root", type=Path, default=ROOT, help=argparse.SUPPRESS)
    args = ap.parse_args()
    parts = PARTS if args.part == "all" else (args.part,)
    try:
        if args.changed_crates:
            published = json.loads(read(args.root, QNX_OUT / "manifest.json"))
            if "evidence" not in published:
                print(f"ERROR: {QNX_OUT / 'manifest.json'}: the published QNX evidence records no closed-loop crates")
                return 1
            ran = {"commit": published.get("commit"), "crates": published["evidence"]}
            print(json.dumps(changed_crates(args.root, ran), indent=1))
            return 0
        if args.record_crates:
            record = record_crates(args.root)
            (args.root / QNX_RESULTS / CRATES_RECORD).write_bytes(record)
            print(f"wrote   {QNX_RESULTS / CRATES_RECORD} ({len(json.loads(record)['crates'])} crates)")
    except SourceError as e:
        print(f"ERROR: {e}")
        return 1
    return run(args.root, args.check, parts=parts, radar_tool=lambda root: run_radar_tool(root, args.cargo),
               only=tuple(args.only))


if __name__ == "__main__":
    sys.exit(main())
