#!/usr/bin/env python3
"""Downsample the wing's full-wave E-Call channel for the website.

Input: the interior-door sets of tools/radio/fdtd869.py (tools/radio/solve_sets.sh solves
them), each the receiver's two polarisations, each a directory with manifest.json, one map
per apartment (path gain in dB per 2.5 cm cell at three heights) and the radio-inputs record
the maps were solved for (vigil_ecall::radio_inputs; fdtd869.py copies it in), under BASE
(--base, default $VIGIL_ECALL_CHANNEL, else code/target-devices/out):
  --set both (default)   both door sets below, the worse of the two per cell
  --set open|closed      BASE/radio-<set>     the vertical dipole
                         BASE/radio-<set>-h   its cross-polar part
  --channel DIR / --cross DIR name one set's two directories instead.
Each map's sha256 is checked against the committed copy of its manifest,
docs/devices/radio_channel/<set>.manifest.json and <set>-h.manifest.json; each directory's
record against its manifest's radioInputs.layoutFingerprint, and a set's two must hold the
same record. The walls drawn on the website, and their materials, come from that record: one
layout, the one the maps were solved for (two sets must hold the same walls; they differ in
the en-suite leaves only). A material the website does not draw stops the run.

--check needs the maps (they are not in git: tools/radio/SHA256SUMS pins them); without them
it fails, since nothing could say the committed field is theirs. --self-test runs the tool's
own round trip on synthetic map sets alone.

Output (committed, the source the website copies through tools/devices/sync_web.py):
  docs/devices/ecall_field.bin   uint8 pairs per cell, height-major then row (y) then column (x):
                                 [path-gain code, serving receiver index]
  docs/devices/ecall_field.json  grid, quantisation, heights, receivers, the wing's walls,
                                 input sha256s, command

Reduction [D]:
- per receiver and 2.5 cm cell, the worse of its two polarisations: the pendant's
  orientation varies and the receiver's antenna is mostly, not purely, vertical;
- with both door sets, then the worse of the two: the en-suite door is open or closed;
- per cell, the best of the site's receivers: every RCU listens for every pendant;
- 4 x 4 blocks of 2.5 cm cells become one 10 cm cell holding the block's MINIMUM path gain,
  the deepest fade a pendant could sit in. So the map never shows more signal than some
  point of the cell has;
- path gain is quantised to 0.5 dB: code = round((pg + 140) * 2), 0..254; 255 = no data.

  ~/tools/venvs/vigil-perception/bin/python -I tools/radio/export_field.py --base DIR
  ... --check        the round trip, then recompute from the maps and compare with the committed files
  ... --self-test    the round trip alone
"""
import argparse
import hashlib
import json
import os
import sys
import tempfile

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT_BIN = os.path.join(ROOT, "docs/devices/ecall_field.bin")
OUT_JSON = os.path.join(ROOT, "docs/devices/ecall_field.json")
COMMITTED = os.path.join(ROOT, "docs/devices/radio_channel")
OUT_DIR = os.path.join(ROOT, "code/target-devices/out")
EXAMPLE_RECORD = os.path.join(os.path.dirname(os.path.abspath(__file__)), "example", "inputs-open.json")
# The wall materials the website's map draws (web/src/data/devices: a field wall's material).
WEB_MATERIALS = ("concrete", "plasterboard")
FACTOR = 4
PG_FLOOR_DB = -140.0
STEP_DB = 0.5
NO_DATA = 255


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest()


def load_set(channel, committed_path):
    """One run's maps, each checked against the committed copy of its manifest, and the record
    it was solved for, checked against the manifest's layout fingerprint."""
    manifest_bytes = open(os.path.join(channel, "manifest.json"), "rb").read()
    manifest = json.loads(manifest_bytes)
    inputs = manifest.get("radioInputs")
    if not inputs:
        raise SystemExit(f"{channel}: the manifest has no radioInputs: solved before layout fingerprints")
    copy = os.path.basename(inputs["file"])  # the record, copied into the run under its committed file name
    record_bytes = open(os.path.join(channel, copy), "rb").read()
    if sha256_bytes(record_bytes) != inputs["layoutFingerprint"]:
        raise SystemExit(f"{channel}/{copy}: sha256 {sha256_bytes(record_bytes)}, but the manifest's "
                         f"layoutFingerprint is {inputs['layoutFingerprint']}")
    committed = json.load(open(committed_path))
    want = {r["apartment"]: r["sha256"] for r in committed["receivers"]}
    maps = {}
    for r in manifest["receivers"]:
        raw = open(os.path.join(channel, r["file"]), "rb").read()
        if sha256_bytes(raw) != want.get(r["apartment"]):
            raise SystemExit(f"{r['file']}: sha256 differs from {os.path.relpath(committed_path, ROOT)}")
        maps[r["apartment"]] = (r, np.frombuffer(raw, dtype="<f4").reshape(r["shape"]))
    return manifest_bytes, manifest, maps, json.loads(record_bytes)


def load_door_set(channel, cross, committed, committed_cross):
    """One interior-door set: its vertical and cross-polar runs, solved for one record on one
    grid, combined per receiver and 2.5 cm cell into the worse of the two polarisations [D]."""
    manifest_bytes, manifest, by_apt, record = load_set(channel, committed)
    cross_bytes, cross_manifest, cross_maps, _ = load_set(cross, committed_cross)
    fp = manifest["radioInputs"]["layoutFingerprint"]
    if cross_manifest["radioInputs"]["layoutFingerprint"] != fp:
        raise SystemExit(f"{cross}: solved for layout {cross_manifest['radioInputs']['layoutFingerprint']}, {channel} for {fp}")
    if cross_manifest["dxM"] != manifest["dxM"] or cross_manifest["heightsM"] != manifest["heightsM"]:
        raise SystemExit(f"{cross}: a different grid from {channel}")
    maps = []
    for r in manifest["receivers"]:
        apt = r["apartment"]
        m = by_apt[apt][1]
        if apt not in cross_maps:
            raise SystemExit(f"{cross}: no cross-polar map for {apt}")
        cr, cm = cross_maps[apt]
        if cr["shape"] != r["shape"] or cr["originM"] != r["originM"] or cr["positionM"] != r["positionM"]:
            raise SystemExit(f"{cross}: {apt} is on a different grid or receiver position")
        maps.append(np.minimum(m, cm))
    return {"channel": channel, "manifest": manifest, "record": record, "maps": maps,
            "inputs": {"interiorDoors": record["interiorDoors"], "layoutFingerprint": fp,
                       "channelManifest": sha256_bytes(manifest_bytes), "crossPolarManifest": sha256_bytes(cross_bytes)},
            "crossAxis": cross_manifest["sourceAxis"]}


def build(door_sets):
    """The field of one or both interior-door sets, each (vertical run, cross-polar run, their
    committed manifests). With both, the worse of the two per receiver and 2.5 cm cell [D]: the
    en-suite door's state varies through a night. The sets must hold the same walls, grid and
    receivers (they differ in the en-suite leaves only, which the website does not draw)."""
    sets = [load_door_set(*d) for d in door_sets]
    first = sets[0]
    manifest, record = first["manifest"], first["record"]
    for s in sets[1:]:
        if s["record"]["walls"] != record["walls"] or s["record"]["ceilingMm"] != record["ceilingMm"]:
            raise SystemExit(f"{s['channel']}: its record's walls are not {first['channel']}'s")
        if s["manifest"]["dxM"] != manifest["dxM"] or s["manifest"]["heightsM"] != manifest["heightsM"] or \
                [(r["apartment"], r["positionM"], r["shape"], r["originM"]) for r in s["manifest"]["receivers"]] != \
                [(r["apartment"], r["positionM"], r["shape"], r["originM"]) for r in manifest["receivers"]]:
            raise SystemExit(f"{s['channel']}: a different grid or receivers from {first['channel']}")
    unknown = sorted({w["material"] for w in record["walls"]} - set(WEB_MATERIALS))
    if unknown:
        raise SystemExit(f"{first['channel']}: the record's walls are {', '.join(unknown)}, which the website's map does not draw "
                         f"(it knows {', '.join(WEB_MATERIALS)})")
    maps = [np.minimum.reduce([s["maps"][k] for s in sets]) for k in range(len(manifest["receivers"]))]
    receivers = [{"apartment": r["apartment"], "positionM": r["positionM"]} for r in manifest["receivers"]]
    origin = manifest["receivers"][0]["originM"]
    dx = manifest["dxM"]
    stack = np.stack(maps)  # (receivers, heights, ny, nx)
    best = stack.max(axis=0)
    serving = stack.argmax(axis=0).astype(np.uint8)
    nh, ny, nx = best.shape
    by, bx = ny // FACTOR, nx // FACTOR
    blocks = best[:, : by * FACTOR, : bx * FACTOR].reshape(nh, by, FACTOR, bx, FACTOR)
    flat = blocks.transpose(0, 1, 3, 2, 4).reshape(nh, by, bx, FACTOR * FACTOR)
    worst = flat.argmin(axis=-1)
    pg_min = np.take_along_axis(flat, worst[..., None], axis=-1)[..., 0]
    sblocks = serving[:, : by * FACTOR, : bx * FACTOR].reshape(nh, by, FACTOR, bx, FACTOR)
    sflat = sblocks.transpose(0, 1, 3, 2, 4).reshape(nh, by, bx, FACTOR * FACTOR)
    srv = np.take_along_axis(sflat, worst[..., None], axis=-1)[..., 0]
    walls = [{"a": [w["aMm"][0] / 1000, w["aMm"][1] / 1000], "b": [w["bMm"][0] / 1000, w["bMm"][1] / 1000],
              "material": w["material"]} for w in record["walls"]]
    # Only the building: outside the walls' footprint the grid holds the solver's absorbing layer.
    wx = [p[0] for w in walls for p in (w["a"], w["b"])]
    wy = [p[1] for w in walls for p in (w["a"], w["b"])]
    cdx = dx * FACTOR
    xc = origin[0] + (np.arange(bx) + 0.5) * cdx
    yc = origin[1] + (np.arange(by) + 0.5) * cdx
    inside = (yc[:, None] >= min(wy)) & (yc[:, None] <= max(wy)) & (xc[None, :] >= min(wx)) & (xc[None, :] <= max(wx))
    code = np.round((pg_min - PG_FLOOR_DB) / STEP_DB)
    code = np.where(np.isfinite(pg_min) & inside[None, :, :], np.clip(code, 0, 254), NO_DATA).astype(np.uint8)
    out = np.stack([code, srv], axis=-1).astype(np.uint8)  # (nh, by, bx, 2)
    data = out.tobytes()
    meta = {
        "tool": "tools/radio/export_field.py",
        "frequencyHz": manifest["frequencyHz"],
        "heightsM": manifest["heightsM"],
        "grid": {"nx": bx, "ny": by, "dxM": dx * FACTOR, "originM": origin},
        "encoding": {
            "layout": "uint8 pairs [pathGainCode, servingReceiver], height-major, then y, then x",
            "pathGainDb": f"code * {STEP_DB} + ({PG_FLOOR_DB})",
            "noData": NO_DATA,
            "reduction": "the worse of the receiver's two polarisations" + (" and of the interior-door sets" if len(sets) > 1 else "")
                         + f", then the best receiver per 2.5 cm cell, then the minimum over {FACTOR} x {FACTOR} cells",
        },
        "polarisation": {
            "vertical": manifest.get("sourceAxis", [0.0, 0.0, 1.0]),
            "crossPolar": first["crossAxis"],
            "rule": "the worse (lower) path gain of the two per cell [D]: the pendant's orientation varies and the receiver's meander antenna is mostly, not purely, vertical (vigil_hw::room)",
        },
        "interiorDoors": {
            "sets": [s["record"]["interiorDoors"] for s in sets],
            "rule": "the worse (lower) path gain of the sets per cell [D]: each apartment's en-suite door is open or closed through a night"
                    if len(sets) > 1 else "one set",
        },
        "link": {"txDbm": 10.0, "sensitivityDbm": -118.0, "note": "margin = txDbm + pathGainDb - sensitivityDbm, no body loss"},
        "receivers": receivers,
        "walls": walls,
        "ceilingHeightM": record["ceilingMm"] / 1000,
        "inputs": {"doorSets": [s["inputs"] for s in sets]},
        "binSha256": sha256_bytes(data),
    }
    return data, (json.dumps(meta, indent=1) + "\n").encode()


def committed_paths(doors):
    return os.path.join(COMMITTED, f"{doors}.manifest.json"), os.path.join(COMMITTED, f"{doors}-h.manifest.json")


def door_sets(which, base, channel=None, cross=None):
    """(vertical run, cross-polar run, their committed manifests) for --set: open, closed or
    both, under base (--channel and --cross name one set's two directories instead)."""
    names = ("open", "closed") if which == "both" else (which,)
    if (channel or cross) and len(names) != 1:
        raise SystemExit("--channel and --cross name one door set's runs: give --set open or closed")
    return [(channel or os.path.join(base, f"radio-{d}"), cross or os.path.join(base, f"radio-{d}-h"), *committed_paths(d))
            for d in names]


def write_set(d, record_bytes, pg_db, tag, axis):
    """A synthetic run directory as fdtd869.py writes one: the record, one apartment's map of a
    constant path gain, the manifest; and its committed copy beside it."""
    os.makedirs(d)
    doors = json.loads(record_bytes)["interiorDoors"]
    open(os.path.join(d, f"radio_inputs.{doors}.json"), "wb").write(record_bytes)
    shape = (3, 40, 40)
    m = np.full(shape, pg_db, dtype="<f4")
    name = f"apt-1.{tag}.f32" if tag else "apt-1.f32"
    m.tofile(os.path.join(d, name))
    manifest = {"frequencyHz": 869.225e6, "dxM": 0.025, "heightsM": [0.15, 0.6, 1.2], "sourceAxis": axis, "tag": tag,
                "radioInputs": {"file": f"docs/devices/radio_channel/radio_inputs.{doors}.json", "layoutFingerprint": sha256_bytes(record_bytes),
                                "interiorDoors": doors},
                "receivers": [{"apartment": "apt-1", "file": name, "sha256": sha256_bytes(m.tobytes()), "shape": list(shape),
                               "originM": [-0.1, -1.1], "positionM": [0.51, 1.51, 2.2]}]}
    json.dump(manifest, open(os.path.join(d, "manifest.json"), "w"))
    json.dump(manifest, open(d + ".committed.json", "w"))


def self_test():
    """A synthetic open set built from the solver's example record round-trips: the walls and
    materials are the record's, every footprint cell carries the worse polarisation's code;
    with the closed set beside it, the worse of the two sets; a record that is not the
    manifest's, a cross set of another record, door sets of different walls, and a material
    the website does not draw are refused."""
    fails = []
    record = open(EXAMPLE_RECORD, "rb").read()
    closed_record = open(EXAMPLE_RECORD.replace("inputs-open", "inputs-closed"), "rb").read()
    rec = json.loads(record)
    cross_axis = [0.7071067811865476, 0.7071067811865476, 0.0]
    with tempfile.TemporaryDirectory() as t:
        v, h = os.path.join(t, "radio-open"), os.path.join(t, "radio-open-h")
        write_set(v, record, -80.0, "", [0.0, 0.0, 1.0])
        write_set(h, record, -90.0, "h", cross_axis)
        cv, ch = os.path.join(t, "radio-closed"), os.path.join(t, "radio-closed-h")
        write_set(cv, closed_record, -95.0, "", [0.0, 0.0, 1.0])
        write_set(ch, closed_record, -85.0, "h", cross_axis)
        one = [(v, h, v + ".committed.json", h + ".committed.json")]
        both = one + [(cv, ch, cv + ".committed.json", ch + ".committed.json")]
        data, meta_bytes = build(one)
        meta = json.loads(meta_bytes)
        both_data, both_meta = build(both)
        both_meta = json.loads(both_meta)
        both_cells = np.frombuffer(both_data, dtype=np.uint8).reshape(3, meta["grid"]["ny"], meta["grid"]["nx"], 2)[..., 0]
        both_inside = both_cells != NO_DATA
        if set(np.unique(both_cells[both_inside])) != {round((-95.0 - PG_FLOOR_DB) / STEP_DB)} or \
                both_meta["interiorDoors"]["sets"] != ["open", "closed"] or len(both_meta["inputs"]["doorSets"]) != 2:
            fails.append(f"both door sets: codes {np.unique(both_cells)}, expected the worse set's -95 dB; "
                         f"sets {both_meta['interiorDoors']['sets']}")
        cells = np.frombuffer(data, dtype=np.uint8).reshape(3, meta["grid"]["ny"], meta["grid"]["nx"], 2)
        walls = [(w["a"], w["b"], w["material"]) for w in meta["walls"]]
        want = [([x / 1000 for x in w["aMm"]], [x / 1000 for x in w["bMm"]], w["material"]) for w in rec["walls"]]
        if walls != want or meta["ceilingHeightM"] != rec["ceilingMm"] / 1000:
            fails.append(f"walls {walls} (expected the record's {want}), ceiling {meta['ceilingHeightM']}")
        code = round((-90.0 - PG_FLOOR_DB) / STEP_DB)
        inside = cells[..., 0] != NO_DATA
        if not inside.any() or set(np.unique(cells[..., 0][inside])) != {code} or cells[..., 1].any():
            fails.append(f"codes {np.unique(cells[..., 0])}, expected {code} (the worse, cross-polar, -90 dB) in the footprint")
        if inside[:, 0, :].any() or not inside[:, 1, 1].all():
            fails.append("the footprint is not the record's walls' extent")
        if meta["binSha256"] != sha256_bytes(data) or meta["inputs"]["doorSets"][0]["layoutFingerprint"] != sha256_bytes(record):
            fails.append("the output's sha256 or layout fingerprint is not its own")
        # Door sets of different walls: the closed set solved for a record with a wall moved.
        moved = json.loads(closed_record)
        moved["walls"][0]["aMm"] = [moved["walls"][0]["aMm"][0] + 6, moved["walls"][0]["aMm"][1]]
        raw = json.dumps(moved, separators=(",", ":")).encode()
        mv, mh = os.path.join(t, "moved"), os.path.join(t, "moved-h")
        write_set(mv, raw, -95.0, "", [0.0, 0.0, 1.0])
        write_set(mh, raw, -85.0, "h", cross_axis)
        try:
            build(one + [(mv, mh, mv + ".committed.json", mh + ".committed.json")])
            fails.append("door sets of different walls were accepted")
        except SystemExit as e:
            if "walls are not" not in str(e):
                fails.append(f"door sets of different walls: {e}")
        open(os.path.join(v, "radio_inputs.open.json"), "ab").write(b" ")
        try:
            build(one)
            fails.append("a record that is not the manifest's was accepted")
        except SystemExit as e:
            if "layoutFingerprint" not in str(e):
                fails.append(f"a record that is not the manifest's: {e}")
        for name, edit, words in [
            ("a cross set of another record", lambda r: r["walls"][0].update(aMm=[1006, 0]), "solved for layout"),
            ("a wall the website does not draw", lambda r: [w.update(material="wood") for w in r["walls"] if w["id"] == "s-stub"],
             "wood"),
        ]:
            other = json.loads(record)
            edit(other)
            raw = json.dumps(other, separators=(",", ":")).encode()
            d2 = os.path.join(t, name.replace(" ", "-"))
            write_set(d2, raw, -90.0, "h", cross_axis)
            vv = os.path.join(t, name.replace(" ", "-") + "-v")
            write_set(vv, raw if "draw" in name else record, -80.0, "", [0.0, 0.0, 1.0])
            try:
                build([(vv, d2, vv + ".committed.json", d2 + ".committed.json")])
                fails.append(f"{name} was accepted")
            except SystemExit as e:
                if words not in str(e):
                    fails.append(f"{name}: {e}")
    for f in fails:
        print("export_field check:", f)
    print(f"round trip: {'OK' if not fails else 'FAIL'}")
    return not fails


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--set", choices=("both", "open", "closed"), default="both",
                    help="the interior-door set(s) to export: both (the worse of the two per cell), open or closed")
    ap.add_argument("--base", default=os.environ.get("VIGIL_ECALL_CHANNEL") or OUT_DIR,
                    help="the directory holding the runs radio-<set> and radio-<set>-h "
                         "(default $VIGIL_ECALL_CHANNEL, else code/target-devices/out)")
    ap.add_argument("--channel", help="with --set open or closed: the vertical run (default BASE/radio-<set>)")
    ap.add_argument("--cross", help="with --set open or closed: the cross-polar run (default BASE/radio-<set>-h)")
    ap.add_argument("--check", action="store_true",
                    help="the round trip, then the committed files recomputed from the maps; fails when the maps are not there")
    ap.add_argument("--self-test", action="store_true", help="the round trip on synthetic maps only (no maps needed)")
    a = ap.parse_args()
    if a.self_test:
        sys.exit(0 if self_test() else 1)
    sets = door_sets(a.set, a.base, a.channel, a.cross)
    if a.check:
        ok = self_test()
        missing = [d for s in sets for d in s[:2] if not os.path.exists(os.path.join(d, "manifest.json"))]
        if missing:
            # Without the maps nothing here can say the committed field is theirs (#188).
            print(f"check: FAIL: no channel maps at {', '.join(missing)}: the committed field cannot be recomputed "
                  f"(name the solved runs with --base or $VIGIL_ECALL_CHANNEL; --self-test runs the round trip alone)")
            sys.exit(1)
    data, meta = build(sets)
    if a.check:
        same = open(OUT_BIN, "rb").read() == data and open(OUT_JSON, "rb").read() == meta
        print("check:", "OK" if same else "FAIL (re-run without --check)")
        sys.exit(0 if ok and same else 1)
    open(OUT_BIN, "wb").write(data)
    open(OUT_JSON, "wb").write(meta)
    print(f"wrote {OUT_BIN} ({len(data)} bytes) and {OUT_JSON}")


if __name__ == "__main__":
    main()
