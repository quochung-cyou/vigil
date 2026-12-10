#!/usr/bin/env python3
"""The product's breathing rate on Parralejo et al. 2026's 60 GHz radar
dataset, as docs/results/vitals_real_preregistration.md Amendment 2 fixes it.

  parralejo.py extract --data EXTRACT --out OUT        # displacement per test, OUT/disp/*.f64le + OUT/meta.jsonl
  (vigil_rate_on_displacement --fs 10 --disp OUT/disp --out OUT/records_product.jsonl --rate psd, and --rate count)
  parralejo.py windows --data EXTRACT --meta OUT/meta.jsonl --records OUT/records_product.jsonl \
      --extra count=OUT/records_count.jsonl --participants ParticipantsInfo.xlsx --out OUT
  parralejo.py summary --windows OUT/windows.jsonl --min-quality Q --out OUT   # Q: the product's gate (records_*.jsonl.provenance.json)
  parralejo.py --check

Data: Zenodo record 18599983 (v1.1), CC BY 4.0. Each test folder
P###/{Lying|Sitting}/{Rest|Post-exercise}/ holds radar_rFFTs.zlib (a zlib'd
pickle of [rFFTs complex (frames, 8 virtual antennas, 64 range bins), rBins
(64,)]), radar_timestamps.csv (one time per 10 Hz frame), radar_chirpConfig.json
(LAMBDA, PERIODICITY), movesense_acc.csv (Timestamp, X, Y, Z m/s²) and, at rest,
non_breathing_ts.csv (the breath hold's begin and end). The pickles are never
unpickled: their two array payloads are read as raw bytes with pickletools
(the only globals they name are numpy's _frombuffer and dtype), checked
against the dtypes and sizes they declare. Run with `python -I` from outside
the data; nothing in the data is executed.

Displacement (Amendment 2 item 2, the authors' example notebook): the
complex profile averaged over the 8 virtual antennas; the bin whose complex
mean over frames and antennas has the largest magnitude (the notebook's
abs(mean(rFFTs, axis=(0, 1))) argmax); its phase unwrapped, × LAMBDA / 4π.

Reference (item 3): the accelerometer's three axes on a uniform 26 Hz grid
(linear interpolation of the timestamps [D]), each band-passed 0.05–0.5 Hz
(4th-order Butterworth, zero phase), their first principal component over
the test, and over each estimate's window its zero-crossing rate (the
ref_zc method) and NeuroKit2 khodadad2018 peaks (ref_nk). The window is the
200 radar frames the estimate was made from, placed in time by their own
timestamps (the estimate at t ends at frame round(10 t) - 1).

Summary (item 5): the product (A) and the counting candidate (B) on the same
windows (real_rate_methods.py adapter_stats: the subject-cluster bootstrap of
section 6, and each method's bias, LoA, MAE and p95), by test and by age and
health; hold windows are not rate-scored, and how many the product's gate
refuses is reported. Every file written is strict JSON with its
provenance_<step>.json (real_rate_methods.py write_provenance).
"""

import argparse
import csv
import json
import math
import pickletools
import sys
import zlib
from datetime import datetime
from pathlib import Path

import numpy as np
import scipy.signal

sys.path.insert(0, str(Path(__file__).resolve().parent))
import real_rate_methods as rrm  # noqa: E402  (this repo's own tool, beside this one)

TOOL_SHA256 = rrm.hashlib_sha256(__file__)  # this file as the run started (provenance)

FS_RADAR = 10.0
FS_ACC = 26.0
WINDOW_FRAMES = 200  # the product's 20 s at 10 Hz
TESTS = ("Lying/Rest", "Sitting/Rest", "Sitting/Post-exercise", "Lying/Post-exercise")
PRIMARY_TEST = "Lying/Rest"


# ---------------------------------------------------------------- reading

def pickled_arrays(raw):
    """(rFFTs, rBins) from the zlib'd pickle, without unpickling: the two
    BYTEARRAY8 payloads, typed by the dtype strings the pickle declares."""
    data = zlib.decompress(raw)
    payloads, dtypes = [], []
    for op, arg, _ in pickletools.genops(data):
        if op.name in ("BYTEARRAY8", "BINBYTES", "BINBYTES8", "SHORT_BINBYTES"):
            payloads.append(bytes(arg))
        elif op.name in ("SHORT_BINUNICODE", "BINUNICODE", "UNICODE") and arg in ("c16", "f8", "<c16", "<f8"):
            dtypes.append(arg.lstrip("<"))
    if len(payloads) != 2 or dtypes[:2] != ["c16", "f8"]:
        raise ValueError(f"unexpected pickle layout: {len(payloads)} payloads, dtypes {dtypes}")
    rffts, rbins = payloads
    if len(rbins) != 64 * 8 or len(rffts) % (8 * 64 * 16):
        raise ValueError(f"unexpected sizes {len(rffts)} / {len(rbins)}")
    n = len(rffts) // (8 * 64 * 16)
    return np.frombuffer(rffts, dtype="<c16").reshape(n, 8, 64), np.frombuffer(rbins, dtype="<f8")


def times(path):
    out = []
    with open(path) as f:
        for row in csv.reader(f):
            if row and row[0].strip():
                out.append(datetime.fromisoformat(row[0].strip()[:26]).timestamp())
    return np.asarray(out)


def accel(path):
    t, xyz = [], []
    with open(path) as f:
        r = csv.reader(f)
        next(r)
        for row in r:
            if len(row) >= 4:
                t.append(datetime.fromisoformat(row[0].strip()).timestamp())
                xyz.append([float(v) for v in row[1:4]])
    return np.asarray(t), np.asarray(xyz)


def hold(path):
    if not path.exists():
        return None
    d = {}
    with open(path) as f:
        for row in csv.reader(f):
            if len(row) >= 2:
                d[row[0].strip()] = datetime.fromisoformat(row[1].strip()[:26]).timestamp()
    return (d["begin"], d["end"]) if "begin" in d and "end" in d else None


def tests(root):
    for p in sorted(Path(root).glob("P*/*/*/radar_rFFTs.zlib")):
        folder = p.parent
        yield folder, f"{folder.parent.parent.name}_{folder.parent.name}_{folder.name}"


def displacement(rffts, lam):
    profile = rffts.mean(axis=1)
    b = int(np.argmax(np.abs(rffts.mean(axis=(0, 1)))))
    phase = np.unwrap(np.angle(profile[:, b]))
    return phase * lam / (4 * math.pi), b


# ---------------------------------------------------------------- extract

def read_files(folder, data, names):
    """{path under DATA: sha256} of the files of a test folder this step reads."""
    return {str((folder / n).relative_to(data)): rrm.hashlib_sha256(folder / n) for n in names if (folder / n).exists()}


def cmd_extract(a):
    out = Path(a.out)
    (out / "disp").mkdir(parents=True, exist_ok=True)
    inputs = {}
    with open(out / "meta.jsonl", "w") as meta:
        for folder, name in tests(a.data):
            inputs.update(read_files(folder, a.data, ("radar_rFFTs.zlib", "radar_chirpConfig.json", "radar_timestamps.csv")))
            rffts, rbins = pickled_arrays((folder / "radar_rFFTs.zlib").read_bytes())
            cfg = json.loads((folder / "radar_chirpConfig.json").read_text())
            fs = 1.0 / (cfg["PERIODICITY"] * 1e-3)
            if abs(fs - FS_RADAR) > 1e-9:
                raise SystemExit(f"{name}: frame rate {fs}")
            d, b = displacement(rffts, cfg["LAMBDA"])
            ts = times(folder / "radar_timestamps.csv")
            if len(ts) != len(d):
                raise SystemExit(f"{name}: {len(ts)} timestamps for {len(d)} frames")
            d.astype("<f8").tofile(out / "disp" / f"{name}.f64le")
            meta.write(rrm.dumps({"test": name, "folder": str(folder.relative_to(a.data)), "frames": len(d), "bin": b, "binRangeM": float(rbins[b]),
                                   "radarT0": float(ts[0]), "lambda": cfg["LAMBDA"]}) + "\n")
    rrm.write_provenance(out, "extract", __file__, TOOL_SHA256, inputs)
    print(f"extracted -> {out}")
    return 0


# ---------------------------------------------------------------- windows

def acc_component(t, xyz):
    """First principal component of the band-passed axes on a uniform 26 Hz grid."""
    grid = np.arange(t[0], t[-1], 1.0 / FS_ACC)
    cols = [scipy.signal.sosfiltfilt(scipy.signal.butter(4, rrm.MICHLER_BAND_HZ, btype="bandpass", fs=FS_ACC, output="sos"), np.interp(grid, t, xyz[:, k])) for k in range(3)]
    m = np.column_stack(cols)
    m = m - m.mean(axis=0)
    _, _, vt = np.linalg.svd(m, full_matrices=False)
    return grid, m @ vt[0]


def participants(path):
    import openpyxl

    wb = openpyxl.load_workbook(path, read_only=True, data_only=True)
    ws = wb["Participants"]
    rows = list(ws.iter_rows(values_only=True))
    head = [str(h).strip() if h else "" for h in rows[0]]
    out = {}
    for r in rows[1:]:
        d = dict(zip(head, r))
        if d.get("PARTICIPANT ID"):
            out[str(d["PARTICIPANT ID"]).strip()] = {"age": d.get("AGE"), "healthy": str(d.get("HEALTHY", "")).strip().upper() == "YES"}
    return out


def cmd_windows(a):
    meta = {m["test"]: m for m in map(json.loads, open(a.meta))}
    recs = {}
    for line in open(a.records):
        r = json.loads(line)
        recs.setdefault(r["recording"], []).append(r)
    extra = {}
    for spec in a.extra or []:
        nm, path = spec.split("=", 1)
        extra[nm] = {(r["recording"], round(r["t"], 3)): r["rateBpm"] for r in map(json.loads, open(path))}
    people = participants(a.participants)
    inputs = {p: rrm.hashlib_sha256(p) for p in [a.meta, a.records, a.participants] + [s.split("=", 1)[1] for s in a.extra or []]}
    rows, dropped = [], 0
    for name, m in sorted(meta.items()):
        folder = Path(a.data) / m["folder"]
        inputs.update(read_files(folder, a.data, ("radar_timestamps.csv", "movesense_acc.csv", "non_breathing_ts.csv")))
        ts = times(folder / "radar_timestamps.csv")
        t_acc, xyz = accel(folder / "movesense_acc.csv")
        grid, comp = acc_component(t_acc, xyz)
        peaks = rrm.nk_peak_times(comp, FS_ACC)
        held = hold(folder / "non_breathing_ts.csv")
        pid, posture, state = name.split("_", 2)
        for r in recs.get(name, []):
            # The estimate ends at frame round(10 t) - 1; its window is the 200 frames to it, placed by their own timestamps.
            e = int(round(r["t"] * FS_RADAR)) - 1
            if e - WINDOW_FRAMES + 1 < 0 or e >= len(ts):
                raise SystemExit(f"{name}: an estimate at {r['t']} s is outside the test's {len(ts)} frames")
            t0, t1 = float(ts[e - WINDOW_FRAMES + 1]), float(ts[e])
            if t0 < grid[0] or t1 > grid[-1]:
                dropped += 1
                continue
            i0, i1 = np.searchsorted(grid, [t0, t1])
            row = {"recording": name, "subject": pid, "test": f"{posture}/{state}", "t": r["t"], "product": r["rateBpm"], "quality": r["quality"],
                   "label": "hold" if held and held[0] < t1 and held[1] > t0 else "breathing",
                   "ref_acc_zc": rrm.zc_bpm(comp[i0:i1], FS_ACC), "ref_acc_nk": rrm.count_rate(peaks + 0.0, t0 - grid[0], t1 - grid[0]),
                   "age": people.get(pid, {}).get("age"), "healthy": people.get(pid, {}).get("healthy")}
            for nm, by in extra.items():
                row["x_" + nm] = by.get((name, round(r["t"], 3)))
            rows.append(row)
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    with open(out / "windows.jsonl", "w") as f:
        for r in rows:
            f.write(rrm.dumps(r) + "\n")
    rrm.write_provenance(out, "windows", __file__, TOOL_SHA256, inputs)
    print(f"{len(rows)} windows, {dropped} without accelerometer cover -> {out}")
    return 0


# ---------------------------------------------------------------- summary

def refused(r, min_quality):
    """Whether the product's peak-quality gate refuses the estimate. A quality
    that is not finite (the records write it null) is not refused, as in the
    product, where `quality < min_quality` is false for NaN; such estimates are
    listed in the summary (qualityNotFinite)."""
    return r["quality"] is not None and r["quality"] < min_quality


def cmd_summary(a):
    rows = [json.loads(l) for l in open(a.windows)]
    scored = [r for r in rows if r["label"] == "breathing"]
    holds = [r for r in rows if r["label"] == "hold"]
    groups = {"all": lambda r: True, "age < 65": lambda r: r["age"] is not None and r["age"] < 65, "age >= 65": lambda r: r["age"] is not None and r["age"] >= 65,
              "healthy": lambda r: r["healthy"] is True, "not healthy": lambda r: r["healthy"] is False}
    refs = ("ref_acc_zc", "ref_acc_nk")
    s = {"windows": len(rows), "minQuality": a.min_quality, "holdWindows": len(holds),
         "holdRefused": {m: sum(1 for r in holds if refused(r, a.min_quality)) for m in ("product",)},
         "qualityNotFinite": [[r["recording"], r["t"], r["label"]] for r in rows if r["quality"] is None], "byTest": {}}
    for test in TESTS:
        s["byTest"][test] = {g: {ref: rrm.adapter_stats([r for r in scored if r["test"] == test and w(r)], ref) for ref in refs} for g, w in groups.items()}
    out = Path(a.out)
    with open(out / "summary.json", "w") as f:
        f.write(rrm.dumps(s, indent=1))
    lines = [f"Windows {s['windows']}; {s['holdWindows']} overlap a breath hold and are not rate-scored, {s['holdRefused']['product']} of them refused by the "
             f"product's peak-quality gate (quality < {a.min_quality}). Product = spectral peak (A), counting = B, on the same windows; against the "
             f"accelerometer's zero crossings (ref_acc_zc, primary) and NeuroKit2 peaks (ref_acc_nk). Primary row: {PRIMARY_TEST}, all.", ""]
    lines += rrm.adapter_table(("test", "group", "reference"), [((test, g, ref), st) for test, gs in s["byTest"].items() for g, by in gs.items() for ref, st in by.items()])
    (out / "report.md").write_text("\n".join(lines) + "\n")
    rrm.write_provenance(out, "summary", __file__, TOOL_SHA256, {a.windows: rrm.hashlib_sha256(a.windows)})
    print("\n".join(lines[:12]))
    return 0


# ---------------------------------------------------------------- self-test

def check():
    import io
    import pickle

    # A pickle shaped like the dataset's, read back without unpickling.
    n = 5
    rf = (np.arange(n * 8 * 64) + 1j * np.arange(n * 8 * 64)[::-1]).astype("<c16").reshape(n, 8, 64)
    rb = np.linspace(0, 19.986, 64).astype("<f8")
    raw = zlib.compress(pickle.dumps([rf, rb], protocol=5))
    a, b = pickled_arrays(raw)
    assert a.shape == (n, 8, 64) and np.array_equal(a, rf) and np.array_equal(b, rb)
    # Displacement: a reflector at bin 3 moving 2 mm sinusoidally.
    lam = 0.004975808431535269
    t = np.arange(300) / FS_RADAR
    d_true = 0.002 * np.sin(2 * math.pi * 0.25 * t)
    prof = np.zeros((300, 8, 64), complex)
    prof[:, :, 3] = (5.0 * np.exp(1j * 4 * math.pi * d_true / lam))[:, None]
    prof[:, :, 10] = 0.1
    d, bin_ = displacement(prof, lam)
    assert bin_ == 3 and np.allclose(d - d[0], d_true - d_true[0], atol=1e-9)
    # The accelerometer's principal component on a uniform grid carries a breathing tilt on any axis.
    ta = 1000.0 + np.cumsum(np.full(60 * 27, 1 / 26.6))
    xyz = np.column_stack([0.02 * np.sin(2 * math.pi * 0.25 * (ta - 1000)), 9.81 + 0.01 * np.sin(2 * math.pi * 0.25 * (ta - 1000)), np.zeros_like(ta)])
    grid, comp = acc_component(ta, xyz)
    i0, i1 = np.searchsorted(grid, [grid[0] + 20, grid[0] + 40])
    assert abs(rrm.zc_bpm(comp[i0:i1], FS_ACC) - 15.0) < 0.6, rrm.zc_bpm(comp[i0:i1], FS_ACC)
    # Times from the files' formats.
    f = io.StringIO("2025-02-20T12:24:06.077960000\n2025-02-20T12:24:06.177960000\n")
    assert abs(datetime.fromisoformat(f.readline().strip()[:26]).timestamp() + 0.1 - datetime.fromisoformat(f.readline().strip()[:26]).timestamp()) < 1e-6
    # The summary: breathing windows scored by test and group, hold windows counted with the gate's refusals.
    import tempfile

    rows = [{"recording": f"P{p:03d}_Lying_Rest", "subject": f"P{p:03d}", "test": "Lying/Rest", "t": 25.0 + 10 * k, "product": 14.0 + 0.2 * k, "x_count": 14.5,
             "quality": 4.0, "label": "breathing", "ref_acc_zc": 14.5, "ref_acc_nk": float("nan"), "age": 70 if p else 30, "healthy": True} for p in range(3) for k in range(3)]
    rows += [{**rows[0], "label": "hold", "quality": 1.0}, {**rows[0], "label": "hold", "quality": 3.0}, {**rows[0], "label": "hold", "t": 85.0, "quality": None}]
    with tempfile.TemporaryDirectory() as tmp:
        (Path(tmp) / "windows.jsonl").write_text("".join(rrm.dumps(r) + "\n" for r in rows))
        cmd_summary(argparse.Namespace(windows=str(Path(tmp) / "windows.jsonl"), min_quality=2.0, out=tmp))
        s = json.loads((Path(tmp) / "summary.json").read_text())
        lr = s["byTest"]["Lying/Rest"]
        assert (s["holdWindows"], s["holdRefused"]["product"], s["qualityNotFinite"]) == (3, 1, [["P000_Lying_Rest", 85.0, "hold"]]) and lr["all"]["ref_acc_zc"]["n"] == 9 and lr["age >= 65"]["ref_acc_zc"]["subjects"] == 2
        assert lr["all"]["ref_acc_nk"] == {"n": 0} and lr["all"]["ref_acc_zc"]["point"]["maeB"] == 0.0
        assert "| Lying/Rest | all | ref_acc_zc | 3 | 9 |" in (Path(tmp) / "report.md").read_text()
    print("check: OK")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    sub = ap.add_subparsers(dest="cmd")
    e = sub.add_parser("extract")
    e.add_argument("--data", required=True)
    e.add_argument("--out", required=True)
    w = sub.add_parser("windows")
    w.add_argument("--data", required=True)
    w.add_argument("--meta", required=True)
    w.add_argument("--records", required=True)
    w.add_argument("--extra", action="append")
    w.add_argument("--participants", required=True)
    w.add_argument("--out", required=True)
    s = sub.add_parser("summary")
    s.add_argument("--windows", required=True)
    s.add_argument("--min-quality", type=float, required=True, help="the product's peak-quality gate, from records_*.jsonl.provenance.json")
    s.add_argument("--out", required=True)
    a = ap.parse_args()
    if a.check:
        return check()
    return {"extract": cmd_extract, "windows": cmd_windows, "summary": cmd_summary}.get(a.cmd, lambda _: ap.print_help() or 2)(a)


if __name__ == "__main__":
    sys.exit(main())
