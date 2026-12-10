#!/usr/bin/env python3
"""Build the website's perception scores from the scorer's output, or check them.

Every source is written by vigil_perception_eval (code/crates/vigil-perception-lab)
or by perception/export.py; this tool only assembles and checks, it computes no score:

  perception/models/perception_eval.json          frame-level scores, falls, UR Fall (PerceptionReport)
  docs/results/perception_v2.md                   the falls and 'State and care events' tables per
                                                  variant (the JSON keeps the last variant's falls
                                                  only; that row is cross-checked), the validation
                                                  cost weights and the rules the disclosure names
                                                  as night-motivated
  perception/models/perception_v2_validation_round1.json   validation round 1
  perception/models/perception_v2_validation_roundN.json   rounds 2 … N
  perception/models/vigilnet_{variant}.onnx/.json the shipped models (bytes, sha256, sidecar)
  perception/runs/urfall_trace_int8.jsonl         the UR Fall per-step trace (vigil_perception_eval
                                                  --real-trace): what the perceiver found on real data;
                                                  each line names the model that ran (model_sha256)
                                                  once the trace is regenerated
  perception/models/perception_v2_floor_exit_test.json   the re-score (vigil_perception_eval
                                                  --floor-exit-on-off): the test episodes on today's
                                                  simulator's frames, checked by the run, the
                                                  floor-exit rules off and on, beside the published row
  perception/models/perception_v2_floor_exit_val.json    the same on the validation episodes
  perception/models/perception_v2_validation_head.json   the validation round at the same commit (--validate,
                                                  every single change against the current defaults), kept
                                                  outside the round series: other frames than rounds 1 … N
  web/src/data/contract/generated/perceptionScoresNote.json   the scores note (vigil-perception-lab
                                                  scores_note.rs): perception_v2.md must state each
                                                  fact word for word

Output: web/public/perception/report.json, made only by this tool. It records the
sha256 of every source. Markdown is parsed strictly: any change to the table or
sentence formats is an error, never a silent default. Every source that feeds a score the site presents as
the shipped model's must name the shipped file's sha256 (finding E-18, `check_deployed`). The fields that may
have a source naming no model are listed in UNBOUND, and each one whose source names none is printed on every
run. The fields that may be kept as dated records of another model are listed in DATED; such a field names
DATED_MODEL and the report marks it "dated".

    python3 tools/perception/sync_web.py           write the report if it differs
    python3 tools/perception/sync_web.py --check   exit 1 if the report is missing or differs
    ... --root DIR                                 read the sources and the report under DIR, not
                                                   this tool's own tree (the gate runs HEAD's copy
                                                   of this tool on a patched tree this way)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = Path("web/public/perception/report.json")
EVAL = Path("perception/models/perception_eval.json")
# The shipped model's report and validation rounds: VigilNet v2, box-room scene
# (docs/results/perception.md and perception_validation*.json are v1's).
DOC = Path("docs/results/perception_v2.md")
ROUNDS = "perception_v2_validation"
MODELS = Path("perception/models")
TRACE = Path("perception/runs/urfall_trace_int8.jsonl")
# The key on each trace line naming the model that ran (vigil_perception_eval --real-trace).
TRACE_MODEL_KEY = "model_sha256"
TRACE_HOW = (
    "(cd code && cargo run --release -p vigil-perception-lab --bin vigil_perception_eval -- "
    "--models ../perception/models/vigilnet_int8.onnx --real ../perception/real/urfall/prepared "
    "--real-trace ../perception/runs/urfall_trace_int8.jsonl)"
)
GENERATOR = "tools/perception/sync_web.py"
RESCORE = Path("perception/models/perception_v2_floor_exit_test.json")
RESCORE_DOC = Path("docs/results/perception_v2_floor_exit_test.md")
# What the site shows of each configuration's re-score (the scorer's own JSON keys).
RESCORE_TALLY = (
    "falls", "fallsDetected", "medianTimeToDetectS", "falseFalls", "trueBedExits", "bedExitsDetected",
    "falseBedExits", "falseWithoutAid", "falseEvents", "stateAgreement", "stateFrames",
)
RESCORE_FRAMES = ("framesScored", "framesDiffer", "onRightOffWrong", "offRightOnWrong", "bothWrong")
VAL_ONOFF = Path("perception/models/perception_v2_floor_exit_val.json")
VAL_ONOFF_DOC = Path("docs/results/perception_v2_floor_exit_val.md")
VAL_HEAD = Path("perception/models/perception_v2_validation_head.json")
VAL_HEAD_DOC = Path("docs/results/perception_v2_validation_head.md")
NOTE = Path("web/src/data/contract/generated/perceptionScoresNote.json")


def note_missing(note: dict, md: str) -> None:
    """The page the scores come from states every fact of the scores note, word for word."""
    missing = [k for k, fact in note.items() if fact["full"] not in md]
    if missing:
        raise SourceError(f"{DOC}: does not state the scores note's {missing} word for word ({NOTE})")


class SourceError(Exception):
    """A source is missing or not in the format this tool reads."""


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read(root: Path, rel: Path, sources: list[dict]) -> bytes:
    path = root / rel
    if not path.exists():
        raise SourceError(f"missing source {rel}")
    data = path.read_bytes()
    sources.append({"path": rel.as_posix(), "sha256": sha256_bytes(data), "bytes": len(data)})
    return data


# --- docs/results/perception.md -------------------------------------------------

EVENTS_HEADING = "### State and care events on the same episodes"
EVENTS_HEADER = (
    "| Variant | resident state = truth (frames) | bed exits detected | false bed exits "
    "| false 'walking without the aid' |"
)
EVENTS_ROW = re.compile(
    r"^\| (?P<variant>[a-z0-9]+) \| (?P<agreement>\d+\.\d+) \((?P<frames>\d+) frames\) "
    r"\| (?P<detected>\d+)/(?P<true>\d+) \| (?P<false_exits>\d+) \| (?P<false_aid>\d+) \|$"
)
FALLS_HEADING_PREFIX = "## Falls, event level, on "
FALLS_HEADER = (
    "| Variant | falls | detected | recall | false alarms | precision | median time to detect (s) "
    "| false alarms per 10 h of this activity |"
)
FALLS_ROW = re.compile(
    r"^\| (?P<variant>[a-z0-9]+) \| (?P<falls>\d+) \| (?P<detected>\d+) \| (?P<recall>\d+\.\d+) "
    r"\| (?P<false>\d+) \| (?P<precision>\d+\.\d+) \| (?P<ttd>\d+\.\d+) \| (?P<per10h>\d+\.\d+) \|$"
)
COST_SENTENCE = re.compile(
    r"cost = (?P<fall>\d+) × missed falls \+ (?P<exit>\d+) × missed bed exits "
    r"\+ (?P<event>\d+) × false events \(false falls, false bed exits, "
    r"false 'walking without the aid'\)"
)


def parse_events(md: str) -> list[dict]:
    """The 'State and care events' table: one row per model variant."""
    lines = md.splitlines()
    try:
        at = lines.index(EVENTS_HEADING)
    except ValueError as e:
        raise SourceError(f"{DOC}: no line {EVENTS_HEADING!r}") from e
    rest = lines[at + 1 :]
    while rest and not rest[0].strip():
        rest = rest[1:]
    if len(rest) < 3 or rest[0] != EVENTS_HEADER or rest[1] != "|---|---|---|---|---|":
        raise SourceError(f"{DOC}: the events table header changed")
    rows = []
    for line in rest[2:]:
        if not line.strip():
            break
        m = EVENTS_ROW.match(line)
        if not m:
            raise SourceError(f"{DOC}: events row not understood: {line!r}")
        rows.append(
            {
                "variant": m["variant"],
                "stateAgreement": float(m["agreement"]),
                "stateFrames": int(m["frames"]),
                "bedExitsDetected": int(m["detected"]),
                "trueBedExits": int(m["true"]),
                "falseBedExits": int(m["false_exits"]),
                "falseWithoutAid": int(m["false_aid"]),
            }
        )
    if not rows:
        raise SourceError(f"{DOC}: the events table has no rows")
    return rows


def table_after(md: str, heading_prefix: str, header: str, columns: int) -> list[str]:
    """The data rows of the first table after the first line starting with `heading_prefix`."""
    lines = md.splitlines()
    at = next((i for i, l in enumerate(lines) if l.startswith(heading_prefix)), None)
    if at is None:
        raise SourceError(f"{DOC}: no line starting {heading_prefix!r}")
    rest = lines[at + 1 :]
    try:
        start = rest.index(header)
    except ValueError as e:
        raise SourceError(f"{DOC}: the table header after {heading_prefix!r} changed") from e
    if rest[start + 1] != "|" + "---|" * columns:
        raise SourceError(f"{DOC}: the table after {heading_prefix!r} has no separator row")
    rows = []
    for line in rest[start + 2 :]:
        if not line.strip():
            break
        rows.append(line)
    if not rows:
        raise SourceError(f"{DOC}: the table after {heading_prefix!r} has no rows")
    return rows


def parse_falls(md: str) -> list[dict]:
    """The event-level falls table: one row per model variant (the JSON keeps only the last)."""
    out = []
    for line in table_after(md, FALLS_HEADING_PREFIX, FALLS_HEADER, 8):
        m = FALLS_ROW.match(line)
        if not m:
            raise SourceError(f"{DOC}: falls row not understood: {line!r}")
        out.append(
            {
                "variant": m["variant"],
                "falls": int(m["falls"]),
                "detected": int(m["detected"]),
                "recall": float(m["recall"]),
                "falseAlarms": int(m["false"]),
                "precision": float(m["precision"]),
                "medianTimeToDetectS": float(m["ttd"]),
                "falseAlarmsPerNight": float(m["per10h"]),
            }
        )
    return out


def check_falls(rows: list[dict], report: dict) -> None:
    """The report's falls are the last scored variant's (vigil_perception_eval: falls.last())."""
    last = report["variants"][-1]["variant"]
    row = next((r for r in rows if r["variant"] == last), None)
    f = report["falls"]
    if row is None:
        raise SourceError(f"{DOC}: no falls row for {last}")
    for k in ("falls", "detected", "falseAlarms"):
        if row[k] != f[k]:
            raise SourceError(f"{DOC}: falls {k} for {last} is {row[k]}, {EVAL} says {f[k]}")
    for k, digits in (("recall", 3), ("precision", 3), ("medianTimeToDetectS", 2), ("falseAlarmsPerNight", 2)):
        if row[k] != round(f[k], digits):
            raise SourceError(f"{DOC}: falls {k} for {last} is {row[k]}, {EVAL} says {f[k]}")


def parse_cost_weights(md: str) -> dict:
    """The validation objective as declared before choosing (one sentence in the doc)."""
    found = COST_SENTENCE.findall(md)
    if len(found) != 1:
        raise SourceError(f"{DOC}: expected the cost sentence once, found {len(found)}")
    m = COST_SENTENCE.search(md)
    assert m
    return {"missedFall": int(m["fall"]), "missedBedExit": int(m["exit"]), "falseEvent": int(m["event"])}


DISCLOSURE = re.compile(r"^\*\*Disclosure\.\*\* (?P<text>.+)$", re.M)
FROZEN = re.compile(r"\*\*Frozen configuration\*\*[^`]*`(?P<cfg>PerceptionConfig \{.+?\})`")
FIELD = re.compile(r"(\w+): ([^,{}\s]+)")

# Every rule the disclosure says was designed while looking at the night
# (audit E-07): the fragment of the validation configuration names that
# change it, the phrase that names it in the disclosure, and whether a frozen
# configuration (its Debug fields) has it on. "First design" values are
# validation.rs's `first` (head split 7 cells, family split off above 1).
NIGHT_RULES = (
    ("posture-family split", "posture-family splitting", lambda c: float(c["split_family_share"]) <= 1.0),
    ("head split", "smaller head-split distance", lambda c: float(c["split_head_cells"]) < 7.0),
    ("placement", "joint-based floor placement", lambda c: c["placement"] == "Joints"),
    ("walker adjacency", "walker association by image adjacency", lambda c: float(c["aid_adjacent_px"]) >= 0.0),
    ("aid hold", "with a hold", lambda c: float(c["aid_hold_s"]) > 0.0),
    ("floor gate", "floor-distance tracking gate", lambda c: c["gate_m"] != "inf"),
    (
        "plausibility rule",
        "plausibility rule",
        lambda c: int(c["implausible_confirm_frames"]) > int(c["confirm_frames"]),
    ),
)


def disclosure(md: str) -> str:
    found = list(DISCLOSURE.finditer(md))
    if len(found) != 1:
        raise SourceError(f"{DOC}: expected the disclosure paragraph once, found {len(found)}")
    return found[0]["text"]


def parse_night_rules(md: str) -> list[str]:
    """Every rule the disclosure names as designed on the night (each must be named there)."""
    text = disclosure(md)
    missing = [phrase for _, phrase, _ in NIGHT_RULES if phrase not in text]
    if missing:
        raise SourceError(f"{DOC}: the disclosure no longer names {missing}")
    return [name for name, _, _ in NIGHT_RULES]


def parse_night_rules_on(md: str) -> list[str]:
    """The night-designed rules the frozen configuration keeps on."""
    found = list(FROZEN.finditer(md))
    if len(found) != 1:
        raise SourceError(f"{DOC}: expected the frozen configuration once, found {len(found)}")
    fields = dict(FIELD.findall(found[0]["cfg"]))
    try:
        return [name for name, _, on in NIGHT_RULES if on(fields)]
    except KeyError as e:
        raise SourceError(f"{DOC}: the frozen configuration lacks {e}") from None


# --- validation rounds ------------------------------------------------------------

ROUND_KEYS = (
    "configuration",
    "stateAgreement",
    "falls",
    "fallsDetected",
    "falseFalls",
    "trueBedExits",
    "bedExitsDetected",
    "falseBedExits",
    "falseWithoutAid",
    "medianTimeToDetectS",
)


def round_files(root: Path) -> list[tuple[int, Path]]:
    """The shipped model's validation rounds: ROUNDS_round<N>.json, N = 1, 2, …"""
    out = []
    for p in (root / MODELS).glob(f"{ROUNDS}_round*.json"):
        m = re.fullmatch(rf"{ROUNDS}_round(\d+)\.json", p.name)
        if not m:
            raise SourceError(f"unexpected validation file name {p.name}")
        out.append((int(m[1]), MODELS / p.name))
    out.sort()
    numbers = [n for n, _ in out]
    if numbers != list(range(1, len(out) + 1)):
        raise SourceError(f"validation rounds are not 1..N: {numbers}")
    return out


def cost_of(row: dict, w: dict) -> int:
    missed_falls = row["falls"] - row["fallsDetected"]
    missed_exits = row["trueBedExits"] - row["bedExitsDetected"]
    false_events = row["falseFalls"] + row["falseBedExits"] + row["falseWithoutAid"]
    return w["missedFall"] * missed_falls + w["missedBedExit"] * missed_exits + w["falseEvent"] * false_events


def build_round(n: int, rel: Path, rows: object, weights: dict, night_rules: list[str]) -> dict:
    if not isinstance(rows, list) or not rows:
        raise SourceError(f"{rel}: expected a non-empty list of configurations")
    configurations = []
    for row in rows:
        if not isinstance(row, dict):
            raise SourceError(f"{rel}: a configuration is not an object")
        missing = [k for k in ROUND_KEYS if k not in row]
        if missing:
            raise SourceError(f"{rel}: {row.get('configuration')!r} lacks {missing}")
        cost = cost_of(row, weights)
        if "cost" in row and row["cost"] != cost:
            raise SourceError(
                f"{rel}: {row['configuration']!r} states cost {row['cost']}, the declared weights give {cost}"
            )
        name = row["configuration"]
        rule = next((r for r in night_rules if r in name), None)
        configurations.append(
            {
                **{k: row[k] for k in ROUND_KEYS},
                "cost": cost,
                "costStated": "cost" in row,
                "falseEvents": row["falseFalls"] + row["falseBedExits"] + row["falseWithoutAid"],
                "nightRule": rule,
            }
        )
    candidates = [c for c in configurations if c["configuration"].startswith("candidate")]
    if len(candidates) != 1:
        raise SourceError(f"{rel}: expected one 'candidate …' configuration, found {len(candidates)}")
    doc = Path(f"docs/results/{ROUNDS}_round{n}.md")
    return {"round": n, "source": rel.as_posix(), "doc": doc.as_posix(), "configurations": configurations}


# --- models -----------------------------------------------------------------------


def build_models(root: Path, variants: list[str], spec: dict, sources: list[dict]) -> list[dict]:
    out = []
    for v in variants:
        onnx = MODELS / f"vigilnet_{v}.onnx"
        side = MODELS / f"vigilnet_{v}.json"
        data = read(root, onnx, sources)
        meta = json.loads(read(root, side, sources))
        for k in ("params", "macs"):
            if meta.get(k) != spec.get(k):
                raise SourceError(f"{side}: {k} {meta.get(k)} differs from the scored spec {spec.get(k)}")
        out.append(
            {
                "variant": v,
                "name": meta["name"],
                "int8": bool(meta["int8"]),
                "file": onnx.as_posix(),
                "bytes": len(data),
                "sha256": sha256_bytes(data),
            }
        )
    return out


# --- UR Fall trace -----------------------------------------------------------------


def median(values: list[int]) -> float:
    v = sorted(values)
    n = len(v)
    return float(v[n // 2]) if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2


def summarize_trace(lines: list[str]) -> dict:
    """Counts over the trace's steps: how many 'people' the perceiver found, their roles, the resident state;
    and, when the trace names the model that ran (TRACE_MODEL_KEY on every line, one model), its sha256 as
    modelSha256. A trace naming a model on some lines only, or more than one model, is an error."""
    steps = []
    for i, line in enumerate(lines):
        if not line.strip():
            continue
        row = json.loads(line)
        for k in ("sequence", "frame", "label", "people", "resident_state"):
            if k not in row:
                raise SourceError(f"{TRACE}: line {i + 1} lacks {k!r}")
        steps.append(row)
    if not steps:
        raise SourceError(f"{TRACE}: empty")
    named = {r.get(TRACE_MODEL_KEY) for r in steps}
    if len(named) > 1:
        raise SourceError(f"{TRACE}: its lines name {sorted(map(str, named))} as the model ({TRACE_MODEL_KEY}): one model on every line, or none")
    (model,) = named
    counts = [len(r["people"]) for r in steps]
    hist: dict[int, int] = {}
    for c in counts:
        hist[c] = hist.get(c, 0) + 1
    roles: dict[str, int] = {}
    postures: dict[str, int] = {}
    states: dict[str, int] = {}
    for r in steps:
        states[r["resident_state"]] = states.get(r["resident_state"], 0) + 1
        for person in r["people"]:
            roles[person["role"]] = roles.get(person["role"], 0) + 1
            postures[person["posture"]] = postures.get(person["posture"], 0) + 1
    named_model = {} if model is None else {"modelSha256": model}
    return {
        "variant": "int8",
        **named_model,
        "steps": len(steps),
        "sequences": len({r["sequence"] for r in steps}),
        "peoplePerStepMedian": median(counts),
        "peoplePerStepMax": max(counts),
        "peoplePerStep": [{"people": k, "steps": hist[k]} for k in sorted(hist)],
        "detections": sum(counts),
        "detectionsByRole": [{"role": k, "count": roles[k]} for k in sorted(roles)],
        "detectionsByPosture": [{"posture": k, "count": postures[k]} for k in sorted(postures)],
        "residentStates": [{"state": k, "steps": states[k]} for k in sorted(states)],
    }


# --- report -----------------------------------------------------------------------


FRAME_SOURCE = ("renderedAt", "sha256", "checkedAt", "checkedEpisodes", "checkedFrames")


def frame_source(doc: dict, rel: Path) -> dict:
    """Where an on/off run's cached frames come from, checked by the run itself: the first
    episode of each kind rendered again at the scoring commit, byte-identical to the cache."""
    f = doc.get("frameSource")
    if not isinstance(f, dict) or any(k not in f for k in FRAME_SOURCE):
        raise SourceError(f"{rel}: no frameSource {FRAME_SOURCE}")
    if f.get("identical") is not True or f["checkedAt"] != doc.get("commit") or not f["checkedEpisodes"]:
        raise SourceError(f"{rel}: its frames were not checked byte-identical at its own commit")
    return {k: f[k] for k in FRAME_SOURCE}


def build_rescore(data: bytes) -> dict:
    """The re-score's variants as the site shows them: the published row, the rules off and on."""
    doc = json.loads(data)
    if doc.get("set") != "test":
        raise SourceError(f"{RESCORE}: set {doc.get('set')!r}, expected 'test'")
    if not isinstance(doc.get("commit"), str) or doc.get("uncommittedChanges") is not False:
        raise SourceError(f"{RESCORE}: not generated at a commit without uncommitted changes (commit, uncommittedChanges)")
    frames = frame_source(doc, RESCORE)
    variants = []
    for v in doc.get("variants", []):
        row = {"variant": v["variant"], "reproduced": v.get("reproduced")}
        for side in ("off", "on"):
            missing = [k for k in RESCORE_TALLY if k not in v.get(side, {})]
            if missing:
                raise SourceError(f"{RESCORE}: {v['variant']} {side} lacks {missing}")
            row[side] = {k: v[side][k] for k in RESCORE_TALLY}
        pub = v.get("published")
        row["published"] = None if pub is None else {k: pub[k] for k in RESCORE_TALLY if k in pub}
        for k in RESCORE_FRAMES:
            if k not in v:
                raise SourceError(f"{RESCORE}: {v['variant']} lacks {k}")
            row[k] = v[k]
        variants.append(row)
    if not variants:
        raise SourceError(f"{RESCORE}: no variants")
    return {
        "source": RESCORE.as_posix(),
        "doc": RESCORE_DOC.as_posix(),
        "commit": doc["commit"],
        "episodes": doc["episodes"],
        "frames": doc["frames"],
        "frameSource": frames,
        "variants": variants,
    }


def protocol_verdict(rows: object, weights: dict) -> dict:
    """The validation round as the protocol reads it: lower cost; ties to the higher state
    agreement, then to the original choice (the floor-exit rules off). Does it keep the
    rules, and is the current configuration its fixed point (no single change cheaper, or
    as cheap with the higher state agreement)?"""
    if not isinstance(rows, list) or not rows:
        raise SourceError(f"{VAL_HEAD}: not a list of configurations")
    cand = next((r for r in rows if r["configuration"].startswith("candidate")), None)
    off = next((r for r in rows if r["configuration"] == "floor-exit rule off"), None)
    if cand is None or off is None:
        raise SourceError(f"{VAL_HEAD}: needs the candidate and 'floor-exit rule off'")
    row = lambda r: {"configuration": r["configuration"], "cost": cost_of(r, weights), "stateAgreement": r["stateAgreement"]}
    better = lambda x, y: x["cost"] < y["cost"] or (x["cost"] == y["cost"] and x["stateAgreement"] > y["stateAgreement"])
    c, f = row(cand), row(off)
    best = min((row(r) for r in rows if r is not cand), key=lambda r: (r["cost"], -r["stateAgreement"]))
    return {"candidate": c, "floorExitOff": f, "keepsFloorExit": better(c, f), "bestChange": best, "fixedPoint": not better(best, c)}


PROVENANCE = re.compile(r"^Provenance: `[^`]*` at commit (\S+?)( with uncommitted changes)?;", re.M)


def page_commit(md: str, rel: Path) -> str:
    """The commit a generated page says it was made at: an error if it does not say, or had uncommitted changes."""
    m = PROVENANCE.search(md)
    if m is None:
        raise SourceError(f"{rel}: no provenance line")
    if m.group(2):
        raise SourceError(f"{rel}: made at {m.group(1)} with uncommitted changes")
    return m.group(1)


PAGE_FRAMES = re.compile(r"^Provenance: .*; episode frames sha256 ([0-9a-f]{64});", re.M)


def page_frames(md: str, rel: Path) -> str:
    """The sha256 of the episode frames a generated page was scored on."""
    m = PAGE_FRAMES.search(md)
    if m is None:
        raise SourceError(f"{rel}: its provenance names no episode frames")
    return m.group(1)


# What the site shows of the validation off/on, the deployed variant's.
FLOOR_KEYS = ("floorHeld", "floorMisread", "agreeLostByKind", "framesScored", "framesDiffer", "onRightOffWrong", "offRightOnWrong", "bothWrong")


def build_validation_head(rows: object, head_md: str, onoff: bytes, weights: dict, commit: str) -> dict:
    """The validation round at the re-score's commit as the protocol reads it, with the validation off/on beside it."""
    if page_commit(head_md, VAL_HEAD_DOC) != commit:
        raise SourceError(f"{VAL_HEAD_DOC}: not made at the re-score's commit {commit}")
    doc = json.loads(onoff)
    if doc.get("set") != "val" or doc.get("commit") != commit or doc.get("uncommittedChanges") is not False:
        raise SourceError(f"{VAL_ONOFF}: not the validation set at {commit} without uncommitted changes")
    frames = frame_source(doc, VAL_ONOFF)
    if page_frames(head_md, VAL_HEAD_DOC) != frames["sha256"]:
        raise SourceError(f"{VAL_HEAD_DOC}: scored on other episode frames than {VAL_ONOFF}")
    deployed = doc["variants"][-1]
    for k in FLOOR_KEYS:
        if k not in deployed:
            raise SourceError(f"{VAL_ONOFF}: {deployed.get('variant')} lacks {k}")
    return {
        "doc": VAL_HEAD_DOC.as_posix(),
        "onOffDoc": VAL_ONOFF_DOC.as_posix(),
        "commit": commit,
        "frameSource": frames,
        **protocol_verdict(rows, weights),
        "deployed": {
            "variant": deployed["variant"],
            "off": {k: deployed["off"][k] for k in RESCORE_TALLY},
            "on": {k: deployed["on"][k] for k in RESCORE_TALLY},
            **{k: deployed[k] for k in FLOOR_KEYS},
        },
    }


# --- the deployed model's claims (finding E-18) ---------------------------------------

UNBOUND = frozenset()
"""Report fields the site presents as the deployed model's whose source may name no model, so that no check
can bind them to the shipped file. Empty since phase C's data commit, which regenerated the trace,
perception/runs/urfall_trace_int8.jsonl, with the shipped int8 (vigil_perception_eval --real-trace writes
TRACE_MODEL_KEY on every line) and removed urFallTrace, exempt until then (the engineering review's ruling,
2026-11-22). The trace is bound: the model it names must be the shipped int8, and a trace naming no model
fails. Every run prints each field here whose source names none. A test pins this set, so a new exemption
needs its own reviewed change."""

DATED = frozenset({"rescore"})
"""Report fields that may be published as dated records of DATED_MODEL instead of the shipped model's scores
(the C-a checklist's "dated M0" marker). Exactly {rescore} (the engineering review's ruling, 2026-11-22): its sources,
the floor-exit re-scores and the validation head, were scored with M0 and are kept as M0's records once M1
ships. Such a field is either the shipped model's, or DATED_MODEL's in every variant of every source, and the
report then marks it "dated". A row its pages still label "(deployed)" fails either way. A test pins this set
and the model, so a new exemption needs its own reviewed change."""

DATED_MODEL = {
    "model": "M0",
    "modelSha256": {
        "fp32": "ad58e04de2112d0fc4ec569789e87ec0bf26b9a9af116c8b6b16f035a7241293",
        "int8": "afb194527efa58dcccda418a5d7d10a08754b6879892c993c8c84da39d69ba30",
    },
}
"""The one model a dated record may name: M0, VigilNet2 as deployed before the M1 swap (the sha256 of its fp32
and int8 files in perception/models)."""

DEPLOYED_LABEL = "(deployed)"
"""How a re-score page's table marks a row as the deployed perceiver's."""


def trace_model(root: Path) -> str | None:
    """The model the UR Fall trace under `root` names (summarize_trace's modelSha256), or None when it names none
    or cannot be read (build() then says why)."""
    try:
        return summarize_trace((root / TRACE).read_text(encoding="utf-8").splitlines()).get("modelSha256")
    except (OSError, ValueError, SourceError):
        return None


def unbound_notes(root: Path = ROOT) -> list[str]:
    """The UNBOUND fields whose source under `root` names no model, one note each."""
    named = {"urFallTrace": trace_model(root)}
    return [f"{field}: unbound, its source names no model" for field in sorted(UNBOUND) if named.get(field) is None]


def check_deployed(root: Path, report: dict, models: list[dict], rescores: dict[Path, bytes], trace: str | None = None) -> dict | None:
    """E-18: every source feeding a report field the site presents as the shipped or deployed model's names
    the shipped file's sha256 (`models`, read from perception/models), whatever the markdown labels say.
    - `eval`: perception_eval.json's spec.modelSha256 must be the shipped int8's. `falls` and `events` come
      from perception_v2.md and are tied to `eval` (check_falls, and the same variants).
    - `rescore`: every variant of the test and validation re-score sources (`rescores`) must name the shipped
      file of that variant (output level, labels or not). The validation head names no model; it is tied to
      the validation re-score by its commit and frames (build_validation_head).
    - `rescore` may instead be a dated record (DATED): every variant of every source names DATED_MODEL's file of
      that variant. It is then returned as the report's "dated" marker for `rescore`; a mix of the two fails.
    - A row a re-score page labels "(deployed)" must have its variant in that page's source, under the shipped
      sha (the label level), dated record or not.
    - `urFallTrace`: when the trace names a model (`trace`, summarize_trace's modelSha256), it must be the
      shipped int8's. When it names none, it passes only while it is in UNBOUND.
    - `validation` (the weights, the night rules, rounds 1 to 6) is dated selection history, not a claim that
      a score is the deployed model's: not checked.
    Raises SourceError naming each record and both hashes. Returns the "dated" marker for `rescore`, or None
    when it is the shipped model's."""
    shipped = {m["variant"]: m["sha256"] for m in models}
    problems = []
    claimed = report.get("spec", {}).get("modelSha256")
    if claimed != shipped.get("int8"):
        problems.append(f"{EVAL}: the deployed model's scores name model {claimed}, but the shipped int8 is {shipped.get('int8')}")
    if trace is not None and trace != shipped.get("int8"):
        problems.append(f"{TRACE}: the report's urFallTrace is the deployed INT8's run, but the trace names model {trace} and the shipped int8 is {shipped.get('int8')}")
    if trace is None and "urFallTrace" not in UNBOUND:
        problems.append(f"{TRACE}: the trace names no model ({TRACE_MODEL_KEY}), and urFallTrace is not in UNBOUND")
    pages = {RESCORE: RESCORE_DOC, VAL_ONOFF: VAL_ONOFF_DOC}
    fed = [(rel, v.get("variant"), v.get("modelSha256")) for rel, raw in rescores.items() for v in json.loads(raw).get("variants", [])]
    dated = (
        "rescore" in DATED
        and bool(fed)
        and any(sha != shipped.get(variant) for _, variant, sha in fed)
        and all(sha == DATED_MODEL["modelSha256"].get(variant) for _, variant, sha in fed)
    )
    for rel, raw in rescores.items():
        named = {}
        for v in json.loads(raw).get("variants", []):
            named[v.get("variant")] = v.get("modelSha256")
            if v.get("modelSha256") != shipped.get(v.get("variant")) and not dated:
                problems.append(f"{rel}: {v.get('variant')} feeds the report's rescore with model {v.get('modelSha256')}, but the shipped {v.get('variant')} is {shipped.get(v.get('variant'))}")
        doc = root / pages[rel]
        for line in doc.read_text(encoding="utf-8").splitlines() if doc.exists() else []:
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if line.startswith("|") and len(cells) > 1 and DEPLOYED_LABEL in cells[1]:
                variant = cells[0]
                if named.get(variant) != shipped.get(variant):
                    problems.append(f"{pages[rel]}: its {variant} row is labelled {DEPLOYED_LABEL}, but {rel} names model {named.get(variant)} and the shipped {variant} is {shipped.get(variant)}")
    if problems:
        raise SourceError("the deployed model's claims do not name the shipped model (E-18): " + "; ".join(problems))
    if not dated:
        return None
    variants = sorted({variant for _, variant, _ in fed})
    return {"model": DATED_MODEL["model"], "modelSha256": {v: DATED_MODEL["modelSha256"][v] for v in variants}}


def build(root: Path = ROOT) -> bytes:
    """The report's bytes, deterministic for the same sources."""
    sources: list[dict] = []
    report = json.loads(read(root, EVAL, sources))
    md = read(root, DOC, sources).decode("utf-8")
    note_missing(json.loads(read(root, NOTE, sources)), md)
    variants = [v["variant"] for v in report.get("variants", [])]
    if not variants:
        raise SourceError(f"{EVAL}: no variants")

    events = parse_events(md)
    if sorted(e["variant"] for e in events) != sorted(variants):
        raise SourceError(f"{DOC}: events variants {[e['variant'] for e in events]} differ from {variants}")
    falls = parse_falls(md)
    if sorted(r["variant"] for r in falls) != sorted(variants):
        raise SourceError(f"{DOC}: falls variants {[r['variant'] for r in falls]} differ from {variants}")
    check_falls(falls, report)
    weights = parse_cost_weights(md)
    night_rules = parse_night_rules(md)
    night_rules_on = parse_night_rules_on(md)

    rounds = []
    for n, rel in round_files(root):
        rows = json.loads(read(root, rel, sources))
        rounds.append(build_round(n, rel, rows, weights, night_rules))
        if not (root / rounds[-1]["doc"]).exists():
            raise SourceError(f"round {n}: no {rounds[-1]['doc']}")

    models = build_models(root, variants, report["spec"], sources)
    if not (root / TRACE).exists():
        raise SourceError(f"missing source {TRACE}: write it with {TRACE_HOW}")
    trace = summarize_trace(read(root, TRACE, sources).decode("utf-8").splitlines())
    rescore_raw = read(root, RESCORE, sources)
    rescore = build_rescore(rescore_raw)
    for doc in (RESCORE_DOC, VAL_ONOFF_DOC):
        if not (root / doc).exists():
            raise SourceError(f"missing {doc}, a re-score page")
    # The same reads in the same order as before E-18's check (the report's sources list is unchanged).
    head_rows = json.loads(read(root, VAL_HEAD, sources))
    head_md = read(root, VAL_HEAD_DOC, sources).decode("utf-8")
    val_raw = read(root, VAL_ONOFF, sources)
    rescore["validation"] = build_validation_head(head_rows, head_md, val_raw, weights, rescore["commit"])
    dated = check_deployed(root, report, models, {RESCORE: rescore_raw, VAL_ONOFF: val_raw}, trace.get("modelSha256"))
    if dated is not None:
        rescore["dated"] = dated
    out = {
        "generator": GENERATOR,
        "sources": sources,
        "eval": report,
        "falls": falls,
        "events": events,
        "validation": {
            "weights": weights,
            "nightRules": night_rules,
            "nightRulesOn": night_rules_on,
            "rounds": rounds,
        },
        "models": models,
        "urFallTrace": {"source": TRACE.as_posix(), **trace},
        "rescore": rescore,
    }
    return (json.dumps(out, indent=1, ensure_ascii=False) + "\n").encode("utf-8")


def main(argv: list[str] | None = None, root: Path = ROOT) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="verify only; write nothing")
    ap.add_argument("--root", type=Path, help="the tree to read and check (default: this tool's own)")
    args = ap.parse_args(argv)
    if args.root is not None:
        root = args.root.resolve()
    for note in unbound_notes(root):
        print(note)
    try:
        data = build(root)
    except SourceError as e:
        print(f"ERROR: {e}", file=sys.stderr)
        return 1
    dst = root / OUT
    same = dst.exists() and sha256_bytes(dst.read_bytes()) == sha256_bytes(data)
    if same:
        print(f"ok      {OUT}")
        print("check: OK" if args.check else "sync: OK")
        return 0
    if args.check:
        print(f"DIFFERS {OUT}" if dst.exists() else f"MISSING {OUT}")
        print("check: 1 problem(s)")
        return 1
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_bytes(data)
    print(f"wrote   {OUT} ({len(data)} bytes)")
    print("sync: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
