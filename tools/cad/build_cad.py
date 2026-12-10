#!/usr/bin/env python3
"""
Build the hardware CAD from the vigil-hw assembly export: a STEP for every
part of every device and an STL for every part we make (printed, laser-cut,
machined), published as downloads in web/public/hardware/cad/<device>/; one
compressed GLB per device for the website; print checks for the parts we
print; and a manifest that chains every output back to the export.

  tools/cad/build_cad.sh                      build (venv + gltfpack set up on first run)
  tools/cad/build_cad.sh --check              verify web/public/hardware/cad against the export (no build)
  tools/cad/build_cad.sh --self-test          unit tests of the builders, mesher, GLB writer and print checks
  tools/cad/build_cad.sh --only robot         one device

Inputs: web/public/hardware/assembly.json, whose sha256 must be the one
web/public/hardware/manifest.json records (written together by
vigil_robot_files --web-out), so the CAD is never built from a stale export.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)  # run with python -I: the package sits beside this file

from vigil_cad.printing import LAYER_MM, bed_from_export, profiles  # noqa: E402

SCHEMA = "vigil-cad/1"
WEB_TOL = (0.08, 0.35)  # mm, rad: website mesh
# Print mesh: chord error a quarter of the finest layer a profile prints (0.2 mm -> 0.05 mm),
# below what the printer resolves; 0.2 rad between facet normals.
STL_TOL = (LAYER_MM / 4, 0.2)
GLB_BUDGET_BYTES = 2_000_000  # per device, a sanity cap; the deploy gate (docs/DEPLOY_BUDGET.md, area "hardware") is the budget


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def rel(path: str) -> str:
    return os.path.relpath(path, ROOT)


def git_head() -> str:
    """The commit this tree is built from (full sha)."""
    out = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True)
    return out.stdout.strip()


def input_files(assembly: str) -> list[str]:
    """What the CAD is made from: the assembly export and this tool's own sources and pinned versions."""
    files = [assembly, os.path.join(HERE, "build_cad.py"), os.path.join(HERE, "build_cad.sh"), os.path.join(HERE, "requirements.lock")]
    pkg = os.path.join(HERE, "vigil_cad")
    files += [os.path.join(pkg, n) for n in sorted(os.listdir(pkg)) if n.endswith(".py")]
    return files


def load_export(assembly: str, hardware_manifest: str) -> tuple[dict, str]:
    sha = sha256_file(assembly)
    with open(hardware_manifest) as fh:
        recorded = json.load(fh).get("outputs", {}).get("assembly.json")
    if recorded != sha:
        raise SystemExit(
            f"{rel(assembly)} sha256 {sha[:12]}… is not the one {rel(hardware_manifest)} records "
            f"({str(recorded)[:12]}…): rerun vigil_robot_files --web-out first"
        )
    with open(assembly) as fh:
        return json.load(fh), sha


def tool_versions(gltfpack: str) -> dict:
    import build123d

    out = subprocess.run([gltfpack], capture_output=True, text=True)
    first = (out.stdout or out.stderr).splitlines()[0].strip() if (out.stdout or out.stderr) else "?"
    return {"build123d": build123d.__version__, "gltfpack": first, "python": sys.version.split()[0]}


def wall_of(part: dict) -> float | None:
    for d in part.get("dims", []):
        if "wall" in d["quantity"] and d["valueMm"] > 0:
            return float(d["valueMm"])
    return None


def build(args) -> int:
    from dataclasses import asdict

    from build123d import Compound, export_stl

    from vigil_cad.mesh import Mesh, write_glb
    from vigil_cad.stepfile import write_step
    from vigil_cad.parts import bbox_mm, body_pieces, feature_groups, part_pieces
    from vigil_cad.printing import check

    export, export_sha = load_export(args.assembly, args.hardware_manifest)
    PROFILES = profiles(bed_from_export(export))
    out = args.out
    os.makedirs(out, exist_ok=True)
    manifest: dict = {
        "schema": SCHEMA,
        # Provenance, as every published manifest gives it (tools/provenance): the command, the
        # commit built from, every input with its sha256, every output with its sha256.
        "generator": "tools/cad/build_cad.sh" + (f" --only {' '.join(args.only)}" if args.only else ""),
        "commit": git_head(),
        "inputs": {rel(p): sha256_file(p) for p in input_files(args.assembly)},
        "outputs": {},
        "tools": tool_versions(args.gltfpack),
        "input": {"file": rel(args.assembly), "sha256": export_sha, "schema": export.get("schema")},
        "tolerances": {"webMm": WEB_TOL[0], "webRad": WEB_TOL[1], "stlMm": STL_TOL[0], "stlRad": STL_TOL[1]},
        "printProfiles": {k: asdict(p) | {"minWallMm": p.min_wall_mm} for k, p in PROFILES.items()},
        "devices": {},
        "printNotes": [],
    }
    devices = [d for d in export["devices"] if not args.only or d["id"] in args.only]
    for dev in devices:
        # The published downloads of the device: STEP for every part, STL for the parts we make.
        # The directory holds only this build's files (a part that left the design leaves no file).
        ddir = os.path.join(out, dev["id"])
        os.makedirs(ddir, exist_ok=True)
        for name in os.listdir(ddir):
            if name.endswith((".step", ".stl")):
                os.remove(os.path.join(ddir, name))
        glb_parts = []
        entries = {}
        for part in dev["parts"]:
            pieces = part_pieces(part)
            children = []
            for key, solid in pieces:
                # Named by material key; no STEP colours: OpenCASCADE writes colour styles in
                # hash order, which would make every rebuild differ (the GLB carries the palette).
                solid.label = key
                children.append(solid)
            comp = Compound(children=children, label=part["id"])
            step = os.path.join(ddir, f"{part['id']}.step")
            write_step(comp, step)  # ids per file, not per process: untouched parts stay byte-stable
            # STL only for the parts we make (print, cut, machine); bought parts get STEP only.
            made = part["supply"]["type"] == "made"
            stl = os.path.join(ddir, f"{part['id']}.stl") if made else None
            if stl:
                export_stl(comp, stl, tolerance=STL_TOL[0], angular_tolerance=STL_TOL[1])
            # The GLB: the part's body as its node's mesh, each feature its own named child node
            # (<part>.<feature>), so a page can find a chip or a connector by name.
            by: dict[str, Mesh] = {}
            for key, solid in body_pieces(part):
                by.setdefault(key, Mesh()).add(solid, *WEB_TOL)
            feats = []
            for fid, fpieces in feature_groups(part):
                fb: dict[str, Mesh] = {}
                for key, solid in fpieces:
                    fb.setdefault(key, Mesh()).add(solid, *WEB_TOL)
                feats.append((fid, fb))
            glb_parts.append((part["id"], by, feats))
            lo, hi = bbox_mm(pieces)
            entry = {
                "label": part["label"],
                "model": part["model"],
                "supply": part["supply"],
                "material": part.get("material"),
                "tag": part["tag"],
                "datasheet": part.get("datasheet"),
                "bboxMm": [round(hi[i] - lo[i], 2) for i in range(3)],
                "step": {"file": rel(step), "sha256": sha256_file(step), "bytes": os.path.getsize(step)},
                "stl": {"file": rel(stl), "sha256": sha256_file(stl), "bytes": os.path.getsize(stl)} if stl else None,
                "webTriangles": sum(m.triangles for m in by.values()) + sum(m.triangles for _, fb in feats for m in fb.values()),
            }
            sup = part["supply"]
            if sup["type"] == "made" and sup["process"]["type"] == "print":
                mat = sup["process"]["material"]
                profile = PROFILES.get(mat)
                if profile is None:
                    raise SystemExit(f"{part['id']}: no print profile for {mat!r}")
                pm = Mesh()
                for _, solid in body_pieces(part):  # the printed body only, not the bought parts on it
                    pm.add(solid, *STL_TOL)
                res = check(part, list(pm.triangles_mm()), wall_of(part), profile)
                res["profile"] = mat  # listed once under printProfiles
                entry["print"] = res
                # How the part prints, as a fact of the design (the split itself is a design record in layout).
                facts = []
                if not res["fitsBed"]:
                    facts.append(f"{res['bboxMm'][0]:.0f} × {res['bboxMm'][1]:.0f} × {res['bboxMm'][2]:.0f} mm: prints in "
                                 f"{res['segments']} or more segments on the {profile.bed_mm[0]:.0f} mm bed")
                if not res["wallOk"]:
                    facts.append(f"wall {res['wallMm']} mm, under the {profile.min_wall_mm:.1f} mm the profile prints")
                if res["supports"]:
                    facts.append(f"supports under {res['overhangMm2']:.0f} mm² past {profile.max_overhang_deg:.0f}° ({res['orientation']})")
                if facts:
                    manifest["printNotes"].append({"device": dev["id"], "part": part["id"], "text": "; ".join(facts)})
            entries[part["id"]] = entry
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, f"{dev['id']}.raw.glb")
            info = write_glb(raw, dev["id"], glb_parts)
            glb = os.path.join(out, f"{dev['id']}.glb")
            subprocess.run([args.gltfpack, "-i", raw, "-o", glb, "-cc", "-kn", "-km"], check=True, capture_output=True)
            raw_bytes = os.path.getsize(raw)
        manifest["devices"][dev["id"]] = {
            "label": dev["label"],
            "glb": {"file": rel(glb), "sha256": sha256_file(glb), "bytes": os.path.getsize(glb),
                    "rawBytes": raw_bytes, "triangles": info["triangles"], "materials": info["materials"]},
            "parts": entries,
        }
        print(f"{dev['id']}: {len(entries)} parts, {info['triangles']} triangles, GLB {os.path.getsize(glb) / 1e6:.2f} MB "
              f"(raw {raw_bytes / 1e6:.2f} MB)")
    # Every published file, relative to the manifest: the GLBs and the downloads.
    for dm in manifest["devices"].values():
        for f in [dm["glb"]] + [p[k] for p in dm["parts"].values() for k in ("step", "stl") if p[k]]:
            manifest["outputs"][os.path.relpath(os.path.join(ROOT, f["file"]), out)] = f["sha256"]
    with open(os.path.join(out, "manifest.json"), "w") as fh:
        json.dump(manifest, fh, separators=(",", ":"), sort_keys=True)  # compact: it ships in the hardware budget
        fh.write("\n")
    for f in manifest["printNotes"]:
        print(f"print: {f['device']}/{f['part']}: {f['text']}")
    return 0


def check_outputs(args) -> int:
    from vigil_cad.mesh import read_glb_json

    fails: list[str] = []
    mpath = os.path.join(args.out, "manifest.json")
    if not os.path.exists(mpath):
        print(f"FAIL {rel(mpath)} missing: run tools/cad/build_cad.sh")
        return 1
    with open(mpath) as fh:
        m = json.load(fh)
    export, sha = load_export(args.assembly, args.hardware_manifest)
    if m["input"]["sha256"] != sha:
        fails.append(f"CAD built from assembly.json {m['input']['sha256'][:12]}…, the export is now {sha[:12]}…: rebuild")
    # Provenance (the gate's rule for every published manifest).
    for field in ("generator", "commit", "inputs", "outputs"):
        if field not in m:
            fails.append(f"manifest has no '{field}'")
    for src, want in sorted(m.get("inputs", {}).items()):
        p = os.path.join(ROOT, src)
        if not os.path.isfile(p):
            fails.append(f"input {src} does not exist")
        elif sha256_file(p) != want:
            fails.append(f"input {src} changed since the build: rebuild")
    for name, want in sorted(m.get("outputs", {}).items()):
        p = os.path.join(args.out, name)
        if not os.path.isfile(p) or sha256_file(p) != want:
            fails.append(f"output {name} missing or not its listed sha256")
    total = 0
    for dev in export["devices"]:
        dm = m["devices"].get(dev["id"])
        if dm is None:
            fails.append(f"{dev['id']}: no CAD")
            continue
        # The GLB and the published downloads (STEP for every part, STL for the parts we make).
        files = [dm["glb"]] + [p[k] for p in dm["parts"].values() for k in ("step", "stl") if p[k]]
        for f in files:
            path = os.path.join(ROOT, f["file"])
            if not os.path.exists(path):
                fails.append(f"{f['file']} missing")
                continue
            total += os.path.getsize(path)
            if sha256_file(path) != f["sha256"]:
                fails.append(f"{f['file']} differs from its manifest sha256")
        listed = {os.path.join(ROOT, p[k]["file"]) for p in dm["parts"].values() for k in ("step", "stl") if p[k]}
        ddir = os.path.join(args.out, dev["id"])
        for name in sorted(os.listdir(ddir)) if os.path.isdir(ddir) else []:
            if os.path.join(ddir, name) not in listed:
                fails.append(f"{rel(os.path.join(ddir, name))} is not in the CAD manifest (a stale file): rebuild")
        if dm["glb"]["bytes"] > GLB_BUDGET_BYTES:
            fails.append(f"{dm['glb']['file']} {dm['glb']['bytes']} B over the {GLB_BUDGET_BYTES} B budget")
        names = {n.get("name") for n in read_glb_json(os.path.join(ROOT, dm["glb"]["file"])).get("nodes", [])}
        for p in dev["parts"]:
            if p["id"] not in dm["parts"]:
                fails.append(f"{dev['id']}/{p['id']}: no STEP/STL")
            if p["id"] not in names:
                fails.append(f"{dev['id']}/{p['id']}: no node in {dm['glb']['file']}")
    for f in fails:
        print(f"FAIL {f}")
    print(f"check: {'OK' if not fails else 'FAILED'} ({total / 1e6:.2f} MB of CAD on the site)")
    return 0 if not fails else 1


def self_test() -> int:
    import unittest

    suite = unittest.defaultTestLoader.discover(HERE, pattern="test_*.py", top_level_dir=HERE)
    return 0 if unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful() else 1


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--assembly", default=os.path.join(ROOT, "web/public/hardware/assembly.json"))
    ap.add_argument("--hardware-manifest", default=os.path.join(ROOT, "web/public/hardware/manifest.json"))
    ap.add_argument("--out", default=os.path.join(ROOT, "web/public/hardware/cad"), help="GLBs, downloads (STEP, STL) and the manifest, all published")
    ap.add_argument("--gltfpack", default=os.environ.get("GLTFPACK", "gltfpack"))
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    if a.check:
        return check_outputs(a)
    return build(a)


if __name__ == "__main__":
    sys.exit(main())
