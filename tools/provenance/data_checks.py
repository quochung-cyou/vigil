"""Checks over the data the website ships (web/public) and the evidence it is derived from.

- provenance:   every file under web/public is listed, with its sha256, by a manifest.json
                that names its generator command, the commit and every input's sha256 (and the
                inputs resolve): one record for the folder (generator, commit, outputs, inputs)
                or one per file (`files`, vigil-contract SiteFileEntry, sha256 of the JSON
                content, inflated for .gz).
- commits:      every commit a published manifest names (web/public, docs/results, fixtures;
                top level and per-file records) is a commit of this repository and an ancestor
                of HEAD, so the code that made the data can be checked out ("abc+wip" or a
                temporary commit that never landed cannot).
- baselines:    scores must beat the trivial baseline (E-04), must not equal a configuration
                constant (E-03), and simulated vital signs must not be ideal (D-17).
- one-site:     recordings of the same residents agree on ward, rooms and the events of the
                overlapping hours, unless they declare different nights (A-05, A-06, A-26).
- acceptance:   the whole home's night carries the record of its own story check (vigil-wing
                story.rs, meta.acceptance), and the check passed (C-08); detection of the
                reference alerts is a score, not a condition. Detection latencies are signed
                (C-24).
- qnx-cpu:      CPU samples come only from valid hogs blocks (no process above 100 %, D-05),
                and rates labelled "measured" have per-call timestamps (D-04).
"""
from __future__ import annotations

import fnmatch
import os
import re
import statistics
import subprocess
import sys
import zlib
from pathlib import Path, PurePosixPath

from findings import NEW, Finding, load_json, rel, sha256_content, sha256_file

PUBLIC = Path("web/public")
RECORDINGS = PUBLIC / "recordings"
WING = "wing_night.json.gz"
"""The whole home's night (vigil-wing): events and summaries of every apartment, no breathing."""
TWIN_NIGHT = "wing_night_apt-1.json.gz"
"""Apartment 1's recording, the night the Twin plays (night_bed_exit.json before)."""
APARTMENT_RECORDINGS = "wing_night_apt-*.json.gz"
PERCEPTION_SUFFIXES = ("_perception.json.gz", "_perception_timing.json.gz")
"""An apartment's camera perception and its measured timing sit beside its recording and match
the same glob."""
STATIC = {"favicon.svg"}
"""Hand-made static assets, not generated (nothing to trace)."""

# Which ledger finding covers a missing or broken provenance record, by public path: a key with
# '*' is an fnmatch pattern of the whole path (a prefix cannot tell an apartment's perception
# copy from its recording), any other a prefix. The longest matching key wins. Anything else is
# NEW and blocks.
PROVENANCE_IDS = {
    "recordings/day.json": "A-22",
    "recordings/manifest.json": "C-16",
    "recordings/wing_night.json.gz": "C-16",
    "recordings/wing_night_log.json.gz": "C-16",
    "recordings/wing_night_apt-*.json.gz": "B-23",
    "recordings/wing_night_apt-*_perception.json.gz": "E-18",
    "recordings/wing_night_apt-*_perception_timing.json.gz": "E-18",
    "renders/stream/": "B-23",
    "renders/": "M-06",
    "perception/": "E-18",
    "qnx/": "D-07",
    "radar/": "D-19",
    "humans/": "M-11",
    "devices/": "D-21",
}
MANIFEST_FIELDS = ("generator", "commit", "outputs")
INPUT_FIELDS = ("inputs", "sources")
FILE_FIELDS = ("sha256", "generator", "command", "commit")
"""Fields every `files` record needs besides `inputs` (vigil-contract SiteFileEntry)."""


def provenance_id(path: str) -> str:
    best = ""
    for key in PROVENANCE_IDS:
        hit = fnmatch.fnmatchcase(path, key) if "*" in key else path.startswith(key)
        if hit and len(key) > len(best):
            best = key
    return PROVENANCE_IDS[best] if best else NEW


def apartment_recordings(rec: Path) -> list[Path]:
    """Every apartment's recording on the site (not its perception copy or timing), by name."""
    return sorted(p for p in rec.glob(APARTMENT_RECORDINGS) if not p.name.endswith(PERCEPTION_SUFFIXES))


def _manifests(public: Path) -> dict[Path, dict]:
    out = {}
    for m in sorted(public.rglob("manifest.json")):
        try:
            out[m] = load_json(m)
        except ValueError:
            out[m] = {}
    return out


def repo_path(root: Path, src: str) -> Path | None:
    """ROOT/src, or None when src is absolute or leaves the repository: such an input names a
    file of the tree that generated it, which a clean export of this one cannot check."""
    norm = os.path.normpath(src)
    if not src or os.path.isabs(src) or norm == ".." or norm.startswith("../"):
        return None
    return root / norm


def _inputs(root: Path, fid: str, key: str, inputs: dict) -> list[Finding]:
    """Each input by its sha256: a file (`path`), or one record of a per-file manifest
    (`path#name`, its `files[name]`) by that record's own `sha256`, so a record that depends on
    one entry is not broken by records added beside it (B-23: the stream folders' records pin
    their recording's entry of recordings/manifest.json, not the whole file)."""
    found = []
    for src, sha in sorted(inputs.items()):
        path, entry_sep, name = src.partition("#")
        p = repo_path(root, path)
        if p is None:
            found.append(Finding(fid, "provenance", f"{key}:{src}", "input is not a path inside the repository"))
        elif not p.is_file():
            found.append(Finding(fid, "provenance", f"{key}:{src}", "input does not exist"))
        elif entry_sep:
            try:
                doc = load_json(p)
            except ValueError:
                doc = None
            files = doc.get("files") if isinstance(doc, dict) else None
            entry = files.get(name) if isinstance(files, dict) else None
            if not isinstance(entry, dict):
                found.append(Finding(fid, "provenance", f"{key}:{src}", f"input entry does not exist (no files[{name!r}])"))
            elif entry.get("sha256") != sha:
                found.append(Finding(fid, "provenance", f"{key}:{src}", "input entry's sha256 does not match"))
        elif sha256_file(p) != sha:
            found.append(Finding(fid, "provenance", f"{key}:{src}", "input sha256 does not match"))
    return found


def _file_records(root: Path, mpath: Path, mrel: str, files, covered: set[Path]) -> list[Finding]:
    """A per-file manifest (vigil-wing's): each record names its file's generator, command,
    commit, inputs and the sha256 of its JSON content. Findings take the file's id."""
    if not isinstance(files, dict):
        return [Finding(provenance_id(mrel), "provenance", f"{mrel}:files", "'files' is not an object (name → record)")]
    found: list[Finding] = []
    for name, entry in sorted(files.items()):
        entry = entry if isinstance(entry, dict) else {}
        fid = provenance_id((PurePosixPath(mrel).parent / name).as_posix())
        key = f"{mrel}:{name}"
        p = mpath.parent / name
        covered.add(p.resolve())
        for field in FILE_FIELDS:
            if field not in entry:
                found.append(Finding(fid, "provenance", f"{key}:{field}", f"record has no '{field}'"))
        if not isinstance(entry.get("inputs"), dict):
            found.append(Finding(fid, "provenance", f"{key}:inputs", "record lists no inputs with their sha256"))
        else:
            found += _inputs(root, fid, key, entry["inputs"])
        if not p.is_file():
            found.append(Finding(fid, "provenance", key, "listed file does not exist"))
        elif "sha256" in entry:
            try:
                sha = sha256_content(p)
            except (OSError, EOFError, zlib.error) as e:
                found.append(Finding(fid, "provenance", key, f"listed file does not inflate ({e})"))
            else:
                if sha != entry["sha256"]:
                    found.append(Finding(fid, "provenance", key, "sha256 of its JSON content does not match"))
    return found


def check_provenance(root: Path) -> list[Finding]:
    public = root / PUBLIC
    found: list[Finding] = []
    manifests = _manifests(public)
    covered: set[Path] = set()
    for mpath, m in manifests.items():
        mrel = rel(public, mpath)
        if "files" in m:
            found += _file_records(root, mpath, mrel, m["files"], covered)
            continue
        fid = provenance_id(mrel)
        for field in MANIFEST_FIELDS:
            if field not in m:
                found.append(Finding(fid, "provenance", f"{mrel}:{field}", f"manifest has no '{field}'"))
        inputs_field = next((f for f in INPUT_FIELDS if f in m), None)
        if inputs_field is None:
            found.append(Finding(fid, "provenance", f"{mrel}:inputs", "manifest lists no inputs with their sha256"))
        else:
            found += _inputs(root, fid, mrel, m[inputs_field])
        for name, sha in sorted((m.get("outputs") or {}).items()):
            p = mpath.parent / name
            covered.add(p.resolve())
            if not p.is_file():
                found.append(Finding(fid, "provenance", f"{mrel}:{name}", "listed output does not exist"))
            elif sha256_file(p) != sha:
                found.append(Finding(fid, "provenance", f"{mrel}:{name}", "output sha256 does not match"))
    for f in sorted(public.rglob("*")):
        if not f.is_file() or f.name == "manifest.json" or rel(public, f) in STATIC:
            continue
        if f.resolve() not in covered:
            r = rel(public, f)
            found.append(Finding(provenance_id(r), "provenance", r, "no manifest.json lists it (generator, commit, inputs)"))
    return found


# ---- commits -------------------------------------------------------------------------

COMMIT_ROOTS = (PUBLIC, Path("docs/results"), Path("fixtures"))
"""Where published manifests live (every manifest.json below these)."""
COMMIT_IDS = {
    "web/public/tenants/manifest.json": "M-17",
}
"""Which ledger finding covers a manifest whose commit cannot be checked out, by its path
from the repository root. Anything else is NEW and blocks."""
COMMIT_ID = re.compile(r"[0-9a-f]{7,40}")


COMMIT_FIELDS = ("commit", "renderCommit")
"""Fields that name a commit: where a record was written, and (stream folders) where the
clips it describes were rendered."""


def _commit_fields(doc, path: str = ""):
    """(key path, value) of every commit field (COMMIT_FIELDS) in a manifest, nested records
    included."""
    if isinstance(doc, dict):
        for k, v in doc.items():
            here = f"{path}:{k}" if path else k
            if k in COMMIT_FIELDS:
                yield here, v
            else:
                yield from _commit_fields(v, here)
    elif isinstance(doc, list):
        for i, v in enumerate(doc):
            yield from _commit_fields(v, f"{path}:{i}" if path else str(i))


def _git(root: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)


def commit_problem(root: Path, commit) -> str | None:
    """Why `commit` does not name code that made the data and can be checked out, or None."""
    if not isinstance(commit, str) or not COMMIT_ID.fullmatch(commit):
        return f"{commit!r} is not a commit id (data made from uncommitted work cannot be reproduced)"
    full = _git(root, "rev-parse", "--verify", "--quiet", f"{commit}^{{commit}}")
    if full.returncode != 0:
        return f"commit {commit} does not exist in this repository"
    if _git(root, "merge-base", "--is-ancestor", full.stdout.strip(), "HEAD").returncode != 0:
        return f"commit {commit} is not an ancestor of HEAD (the code that made the data never landed)"
    return None


def check_commits(root: Path) -> list[Finding]:
    if _git(root, "rev-parse", "--verify", "--quiet", "HEAD").returncode != 0:
        return [Finding(NEW, "commits", ".", "not a git checkout with a HEAD: the manifests' commits cannot be resolved")]
    found: list[Finding] = []
    for base in COMMIT_ROOTS:
        for mpath in sorted((root / base).rglob("manifest.json")):
            mrel = rel(root, mpath)
            try:
                doc = load_json(mpath)
            except ValueError:
                continue  # an unreadable manifest is the provenance check's finding
            for key, commit in _commit_fields(doc):
                problem = commit_problem(root, commit)
                if problem:
                    found.append(Finding(COMMIT_IDS.get(mrel, NEW), "commits", f"{mrel}:{key}", problem))
    return found


# ---- baselines and realism ---------------------------------------------------------


def _metric(metrics: list[dict], name: str) -> float | None:
    for m in metrics:
        if m.get("class") == name:
            return float(m["value"])
    return None


def trivial_floor_baseline(n: float, precision: float, recall: float, accuracy: float) -> tuple[float, float]:
    """(base rate, F1 of always answering 'on the floor'), from a model's frame metrics.

    With P positives of N: TP = rP, FP = TP(1-p)/p, TN = N - P - FP, and
    accuracy = (TP + TN)/N, so P = N(acc - 1) / (r - 1 - r(1-p)/p).
    """
    denom = recall - 1.0 - recall * (1.0 - precision) / precision
    positives = n * (accuracy - 1.0) / denom
    b = positives / n
    return b, 2.0 * b / (1.0 + b)


F1_MARGIN = 0.05
"""A frame classifier must beat the trivial baseline's F1 by this much to count as skill [D]."""


def check_baselines(root: Path) -> list[Finding]:
    found: list[Finding] = []
    report_path = root / PUBLIC / "perception/report.json"
    if report_path.is_file():
        report = load_json(report_path)
        ev = report.get("eval", {})
        for ds in ev.get("realDataset", []):
            ms = ds.get("metrics", [])
            n = _metric(ms, "frames scored")
            p = _metric(ms, "frame precision (on the floor)")
            r = _metric(ms, "frame recall (on the floor)")
            a = _metric(ms, "frame accuracy")
            f1 = _metric(ms, "frame F1")
            if None in (n, p, r, a, f1) or not p:
                continue
            base, base_f1 = trivial_floor_baseline(n, p, r, a)
            if f1 <= base_f1 + F1_MARGIN:
                found.append(Finding("E-04", "baselines", f"perception/report.json:{ds.get('name')}",
                                     f"frame F1 {f1:.3f} does not beat always-'on the floor' F1 {base_f1:.3f} "
                                     f"(base rate {base:.3f}) by {F1_MARGIN}"))
        falls = ev.get("falls") or {}
        rate = (ev.get("spec") or {}).get("rateHz")
        state_rs = root / "code/crates/vigil-perception/src/state.rs"
        ttd = falls.get("medianTimeToDetectS")
        if ttd is not None and rate and state_rs.is_file():
            m = re.search(r"pub const FLOOR_CONFIRM_FRAMES: u32 = (\d+);", state_rs.read_text())
            if m:
                by_config = (int(m.group(1)) - 1) / float(rate)
                if abs(float(ttd) - by_config) < 1e-3:
                    found.append(Finding("E-03", "baselines", "perception/report.json:eval.falls.medianTimeToDetectS",
                                         f"median time to detect {float(ttd):.3f} s equals (FLOOR_CONFIRM_FRAMES-1)/rate "
                                         f"= {by_config:.3f} s: a configuration constant, not a measurement"))
    # The breathing is in each apartment's recording; the wing's overview carries none.
    for path in apartment_recordings(root / RECORDINGS):
        rec = path.name
        by_source: dict[str, list[tuple[float, float]]] = {}
        for b in load_json(path).get("breathing", []):
            if "rateBpm" in b and b.get("truthBpm") is not None:
                by_source.setdefault(str(b.get("source")), []).append((float(b["rateBpm"]), float(b["truthBpm"])))
        for source, pairs in sorted(by_source.items()):
            if len(pairs) < 5:
                continue
            truths = {round(t, 2) for _, t in pairs}
            err = statistics.median(abs(x - t) for x, t in pairs)
            if len(truths) <= 3 and err < 0.01:
                found.append(Finding("D-17", "baselines", f"recordings/{rec}:{source}",
                                     f"median breathing error {err:.4f} bpm against {len(truths)} constant truth "
                                     "rate(s): the simulated signal is too ideal to show accuracy"))
    return found


# ---- one site model ------------------------------------------------------------------

EVENT_TOLERANCE_S = 5.0


def check_one_site(root: Path) -> list[Finding]:
    rec = root / RECORDINGS
    day_path, wing_path, night_path = rec / "day.json", rec / WING, rec / TWIN_NIGHT
    if not (day_path.is_file() and wing_path.is_file()):
        return []
    day = load_json(day_path)
    wing = load_json(wing_path)
    night = load_json(night_path) if night_path.is_file() else None
    found: list[Finding] = []
    nights = {day["meta"].get("nightId"), wing["meta"].get("nightId")}
    declared_apart = None not in nights and len(nights) == 2

    ward = day.get("wardName")
    site = (wing.get("layout") or {}).get("name")
    if ward and site and ward != site and ward not in site:
        found.append(Finding("A-06", "one-site", "ward-name", f"day.json calls the ward '{ward}', {WING} '{site}'"))

    rooms: dict[str, dict[str, str]] = {}
    for r in day.get("residents", []):
        rooms.setdefault(r["info"]["id"], {})["day.json"] = r["info"].get("room")
    for r in wing.get("residents", []):
        rooms.setdefault(r["id"], {})[WING] = r.get("room")
    for r in (night or {}).get("residents", []):
        rooms.setdefault(r["id"], {})[TWIN_NIGHT] = r.get("room")
    for rid, by_file in sorted(rooms.items()):
        if len(set(by_file.values())) > 1:
            found.append(Finding("A-26", "one-site", rid, "room ids differ: " +
                                 ", ".join(f"{f} '{v}'" for f, v in sorted(by_file.items()))))

    if declared_apart:
        return found
    start = float(wing["meta"]["startClockS"])
    end = start + float(wing["meta"]["durationS"])
    wing_events: dict[str, list[tuple[float, str]]] = {}
    for e in wing.get("events", []):
        ev = e["event"]
        if ev.get("kind") != "StateChanged" and ev.get("residentId"):
            wing_events.setdefault(ev["residentId"], []).append((start + float(ev["t"]), ev["kind"]))
    for r in day.get("residents", []):
        rid = r["info"]["id"]
        if rid not in rooms or WING not in rooms[rid]:
            continue
        day_events = [(float(e["t"]), e["kind"]) for e in r.get("events", [])
                      if e.get("kind") != "StateChanged" and start <= float(e["t"]) <= end]
        theirs = list(wing_events.get(rid, []))
        unmatched = []
        for t, kind in day_events:
            hit = next((i for i, (u, k) in enumerate(theirs) if k == kind and abs(u - t) <= EVENT_TOLERANCE_S), None)
            if hit is None:
                unmatched.append(f"day {kind}@{t:.0f}")
            else:
                theirs.pop(hit)
        unmatched += [f"wing {k}@{u:.0f}" for u, k in theirs]
        if unmatched:
            found.append(Finding("A-05", "one-site", rid,
                                 f"day.json and {WING} disagree on {start:.0f}-{end:.0f} s without "
                                 f"declaring different nights: {', '.join(unmatched[:6])}"
                                 + (" ..." if len(unmatched) > 6 else "")))
    return found


# ---- acceptance and signed latency ---------------------------------------------------


def check_acceptance(root: Path) -> list[Finding]:
    """C-24 for every detected reference alert, then C-08 for the night's acceptance record.

    C-08: the condition is the night's own story check (vigil-wing story.rs `check`), which
    the recorder writes into meta.acceptance (`story::acceptance`: its rule, `passed`, and the
    blocking `failures`; known findings are listed apart and do not fail it). Detection of the
    reference alerts is a score, not a condition (the rule's own words, story.rs `rule`), so a
    reference alert the room nodes missed is no finding here. The site shows no acceptance
    record, so a night that failed its check is a finding even when the record names the
    failures, as are a night with no record and a record that contradicts itself."""
    path = root / RECORDINGS / WING
    if not path.is_file():
        return []
    wing = load_json(path)
    found: list[Finding] = []
    for s in wing.get("summaries", []):
        for d in s.get("detection", []):
            if d.get("detectedT") is not None and d.get("timeToDetectS") is not None \
                    and float(d["detectedT"]) < float(d["trueT"]) and float(d["timeToDetectS"]) >= 0:
                found.append(Finding("C-24", "acceptance", f"{s.get('apartmentId')}:{d.get('kind')}:{d.get('trueT')}",
                                     f"detected {d['detectedT']} before the true {d['trueT']} but latency "
                                     f"reported as {d['timeToDetectS']} (clamped, not signed)"))
    acc = (wing.get("meta") or {}).get("acceptance")
    key = f"recordings/{WING}:acceptance"
    if not isinstance(acc, dict) or not isinstance(acc.get("passed"), bool):
        found.append(Finding("C-08", "acceptance", key,
                             "the night carries no record of its story check (meta.acceptance with passed), "
                             "so whether it passed is not recorded"))
        return found
    failures = acc.get("failures") or []
    if acc["passed"] and failures:
        found.append(Finding("C-08", "acceptance", key,
                             f"meta.acceptance says passed but lists {len(failures)} failure(s): {'; '.join(map(str, failures))}"))
    elif not acc["passed"] and not failures:
        found.append(Finding("C-08", "acceptance", key, "meta.acceptance says failed but names no failure"))
    elif not acc["passed"]:
        found.append(Finding("C-08", "acceptance", key,
                             f"the night failed its story check ({len(failures)} failure(s): {'; '.join(map(str, failures))}), "
                             "and the site does not show it"))
    return found


# ---- QNX evidence ----------------------------------------------------------------------


def _sync_module(root: Path):
    sys.path.insert(0, str(root / "tools/web_evidence"))
    try:
        import sync  # type: ignore
        return sync
    finally:
        sys.path.pop(0)


HOGS_ROW = re.compile(r"^\s*(\d+)\s+(.+?)\s+(\d+)\s+(\d+)%\s+(\d+)%\s+(\S+)\s+\S+\s*$")


def valid_hogs_blocks(console: str, blocks) -> list[bool]:
    """Per hogs block: True unless some process shows more than 100 % SYS (cumulative since boot)."""
    out = []
    for block in blocks(console, "HOGS"):
        sys_pcts = [int(m.group(5)) for line in block if (m := HOGS_ROW.match(line)) and m.group(2) != "[idle]"]
        out.append(all(p <= 100 for p in sys_pcts))
    return out


def check_qnx(root: Path) -> list[Finding]:
    found: list[Finding] = []
    console_path = root / "docs/results/qnx/console.txt"
    procs_path = root / PUBLIC / "qnx/processes.json"
    if console_path.is_file() and procs_path.is_file():
        sync = _sync_module(root)
        valid = valid_hogs_blocks(console_path.read_text(errors="replace"), sync.blocks)
        n_valid = sum(valid)
        for p in load_json(procs_path).get("processes", []):
            if len(p.get("cpu", [])) != n_valid:
                found.append(Finding("D-05", "qnx-cpu", f"qnx/processes.json:{p.get('binary')}",
                                     f"{len(p.get('cpu', []))} CPU samples, but only {n_valid} of {len(valid)} hogs "
                                     "blocks are valid (a block with a process above 100 % SYS is cumulative)"))
    calls_path = root / PUBLIC / "qnx/calls.json"
    if calls_path.is_file() and load_json(calls_path).get("timestamps") is None:
        for f in sorted((root / "web/src").rglob("*.ts*")):
            if ".test." in f.name:
                continue
            text = f.read_text(errors="replace")
            if re.search(r"measured rate", text, re.I):
                found.append(Finding("D-04", "qnx-cpu", rel(root, f),
                                     "says 'measured rate' but calls.json has no per-call timestamps"))
    return found


CHECKS = {
    "provenance": check_provenance,
    "commits": check_commits,
    "baselines": check_baselines,
    "one-site": check_one_site,
    "acceptance": check_acceptance,
    "qnx-cpu": check_qnx,
}
