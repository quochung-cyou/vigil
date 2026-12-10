#!/usr/bin/env python3
"""Publish the device results to the website, or check the copies.

Sources (written only by their generators, never edited here):
  docs/devices/ecall_coverage.json          vigil_ecall_coverage (E-Call reachability)
  docs/devices/ecall_field.{json,bin}       tools/radio/export_field.py (the downsampled field)
  docs/devices/radio_channel/{open,open-h,closed,closed-h}.manifest.json
                                            tools/radio/fdtd869.py: the manifests of the four
                                            door sets' runs, the maps the coverage and the field
                                            are made from (the worse of the four per cell)
  docs/devices/bedroom_acoustics.json       vigil_audio_room (reverberation, STI)
  code/crates/vigil-supervisor/plans/rcu.json  the supervisor plan of the room node

The run manifests published are the field's runs: exactly the runs ecall_coverage.json names
(inputs.fullSet.runs), each with the sha256 it records, and the ones ecall_field.json's door
sets name (inputs.doorSets). If they are not, nothing is written and --check fails.

Not published:
- docs/devices/radio_channel/radio_inputs.{open,closed}.json and their fingerprints files, the
  solver's records. Each run manifest names its record by sha256 and the command that made it
  from fixtures/wing/layout.json (vigil-ecall link.rs's committed-runs test regenerates them byte
  for byte), and their 60 kB would take devices/ over its budget in docs/DEPLOY_BUDGET.md.
- docs/devices/radio_channel_manifest.json and radio_channel_manifest_h.json, the two runs of the
  maps before the door sets, which no published file is made from. They stay as the runs wrote
  them (vigil-ecall link.rs's layout test reads them), but for the cross-polar one's --out, the
  run's output folder, which tools/provenance/rerecord.py cut from a machine path to its
  repo-relative path on 2026-12-07.

Output (only ever written by this tool):
  web/public/devices/<same names>  byte-for-byte copies (the run manifests in radio_channel/)
  web/public/devices/manifest.json sha256 of every source and output
A file under web/public/devices/ that the tool does not publish is removed (--check: STALE).

    python3 tools/devices/sync_web.py           write what differs, remove what is stale, report
    python3 tools/devices/sync_web.py --check   exit 1 if any output is missing, differs or is
                                                stale, or the run manifests are not the field's
    ... --root DIR                              read the sources and the copies under DIR, not
                                                this tool's own tree (the gate runs HEAD's copy
                                                of this tool on a patched tree this way)
"""
import argparse
import hashlib
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNS = "docs/devices/radio_channel/"
SOURCES = {
    "ecall_coverage.json": "docs/devices/ecall_coverage.json",
    "radio_channel/open.manifest.json": RUNS + "open.manifest.json",
    "radio_channel/open-h.manifest.json": RUNS + "open-h.manifest.json",
    "radio_channel/closed.manifest.json": RUNS + "closed.manifest.json",
    "radio_channel/closed-h.manifest.json": RUNS + "closed-h.manifest.json",
    "bedroom_acoustics.json": "docs/devices/bedroom_acoustics.json",
    "supervisor_rcu.json": "code/crates/vigil-supervisor/plans/rcu.json",
    "ecall_field.json": "docs/devices/ecall_field.json",
    "ecall_field.bin": "docs/devices/ecall_field.bin",
}
OUT = ROOT / "web/public/devices"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def outputs(root=ROOT):
    files = {}
    for name, src in SOURCES.items():
        data = (root / src).read_bytes()
        if name.endswith(".json"):
            json.loads(data)  # a source that does not parse is an error
        files[name] = data
    manifest = {
        "tool": "tools/devices/sync_web.py",
        "sources": {src: sha(files[name]) for name, src in SOURCES.items()},
        "outputs": {name: sha(data) for name, data in sorted(files.items())},
    }
    files["manifest.json"] = (json.dumps(manifest, indent=1) + "\n").encode()
    return files


def run_problems(files):
    """Why the run manifests published are not the runs the coverage and the field name (none if they are)."""
    published = {src: sha(files[name]) for name, src in SOURCES.items() if src.startswith(RUNS)}
    try:
        runs = json.loads(files["ecall_coverage.json"])["inputs"]["fullSet"]["runs"]
        named = {r["manifest"]: r["sha256"] for r in runs}
        door_sets = json.loads(files["ecall_field.json"])["inputs"]["doorSets"]
        in_field = sorted(d[k] for d in door_sets for k in ("channelManifest", "crossPolarManifest"))
    except (KeyError, TypeError) as e:
        return [f"ecall_coverage.json's inputs.fullSet.runs or ecall_field.json's inputs.doorSets is missing ({e!r})"]
    problems = []
    for path in sorted(set(named) | set(published)):
        if path not in published:
            problems.append(f"ecall_coverage.json names the run {path}, which is not published")
        elif path not in named:
            problems.append(f"{path} is published, but ecall_coverage.json does not name that run")
        elif named[path] != published[path]:
            problems.append(f"ecall_coverage.json names {path} with sha256 {named[path]}, the file's is {published[path]}")
    if in_field != sorted(published.values()):
        problems.append("ecall_field.json's door sets name other runs than the run manifests published")
    return problems


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--root", type=pathlib.Path, help="the tree to read and check (default: this tool's own)")
    a = ap.parse_args(argv)
    root = a.root.resolve() if a.root is not None else ROOT
    out_dir = root / OUT.relative_to(ROOT)
    files = outputs(root)
    problems = run_problems(files)
    for p in problems:
        print(f"RUNS    {p}")
    if problems and not a.check:
        print("nothing written: the run manifests are not the field's runs")
        sys.exit(1)
    bad = len(problems)
    for name, data in files.items():
        p = out_dir / name
        same = p.exists() and p.read_bytes() == data
        if a.check:
            print(("ok     " if same else "DIFFERS") + f" web/public/devices/{name}")
            bad += not same
        elif not same:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(data)
            print(f"wrote  web/public/devices/{name}")
    present = sorted(f.relative_to(out_dir).as_posix() for f in out_dir.rglob("*") if f.is_file())
    for name in (n for n in present if n not in files):
        if a.check:
            print(f"STALE   web/public/devices/{name}")
            bad += 1
        else:
            (out_dir / name).unlink()
            print(f"removed web/public/devices/{name}")
    if a.check:
        print("check:", "OK" if not bad else "FAIL")
        sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
