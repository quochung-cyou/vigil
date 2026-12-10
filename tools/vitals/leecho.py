#!/usr/bin/env python3
"""The product's breathing rate on Lee, Cho, Kim and Cho 2026's overnight
IR-UWB radar and polysomnography dataset, as
docs/results/vitals_real_preregistration.md Amendment 3 fixes it.

  leecho.py layout FILE.mat|FILE.xlsx...           # fields, shapes, dtypes, ranges (nothing written)
  leecho.py extract --data DOWNLOAD --out OUT [--workers 4]
      # per night: 300 s segments of displacement OUT/disp/<night>__seg<t0>.f64le,
      # the night's PSG and radar times OUT/psg/<night>.npz, OUT/meta.jsonl, OUT/nights.jsonl
  (vigil_rate_on_displacement --fs 10 --disp OUT/disp --out OUT/records_product.jsonl --rate psd, and --rate count)
  leecho.py windows --out OUT --records OUT/records_product.jsonl --extra count=OUT/records_count.jsonl \\
      --demographics Demographic_Table_Full2.xlsx
  leecho.py summary --windows OUT/windows.jsonl --nights OUT/nights.jsonl --min-quality Q --out OUT
  leecho.py --check

Data: Science Data Bank doi:10.57760/sciencedb.010gz (V1), CC BY 4.0. Each
PolysomnographyDataset_<room>_d<date>.mat (MATLAB 5, read with
scipy.io.loadmat as data only) holds Alice_Array (the PSG on
Time_Compensated, MATLAB datenums at 10 Hz: SleepStage 5 wake / 4 N1 / 3 N2 /
2 N3 / 1 REM, EventsN 0 none / 1 hypopnea / 2 apnea, ABD, HR, BR) and
Radar_Array (Time, datenums; RawDataArray, slow-time frames x fast-time bins,
real-valued RF of a Novelda X4M02 at 10 frames/s). The night's key is
<room>_d<date>, as the demographic table names it. Run with `python -I` from
outside the data; nothing in the data is executed.

Overlap: the radar frames nearest the PSG's first and last time, as the
authors' script takes them (SLEEP__Breathing_Extraction__v_3_22.m). A night
whose overlap is under 2 h is excluded and listed (item 5).

Radar (item 1): the bins the authors' script analyses (columns 92:452 of a
recording wider than 359 bins, then 1:205 of those, MATLAB indices); each
frame made analytic along fast time (scipy.signal.hilbert); the overlap cut
into 300 s segments from its first frame [D] (a last segment under 60 s is
dropped); per segment, the bin with the largest slow-time variance of its
complex samples over the segment's first 60 s [D: the product's presence
principle] (a segment where every bin is constant is dropped, and a night
with none left is excluded); its phase unwrapped, x c / (4 pi f_c), f_c the
night's fast-time spectral peak with the bins 1 / F_S apart, F_S = 23.328
GS/s (Novelda, X4 datasheet Rev A, 12 Feb 2023, Table 1.3, linked from
novelda.com/technology/datasheets). The rate stage starts afresh in each
segment and runs at the nominal 10 Hz; the frames' own timestamps place each
window for the reference (the measured frame interval is reported per night).

Reference (item 2): ABD over the overlap band-passed as section 5's ref_zc
(4th-order Butterworth 0.05-0.5 Hz, zero phase) and its zero-crossing rate
over the PSG samples inside each window's first and last frame times
(ref_abd_zc, primary); the PSG's BR trend averaged over the same samples
beside it (ref_br; a window with a zero BR sample has none), reported with
the distribution of its values, since its units are not documented.

Windows (item 3): stage = the most frequent SleepStage over the window [D],
with whether the window is mixed; event = the largest EventsN code in it.
Scored: event 0. Apnea (2) and hypopnea (1) windows are reported apart.
"""

import argparse
import json
import math
import sys
from collections import Counter
from pathlib import Path

import numpy as np
import scipy.io
import scipy.signal

sys.path.insert(0, str(Path(__file__).resolve().parent))
import real_rate_methods as rrm  # noqa: E402  (this repo's own tool, beside this one)

TOOL_SHA256 = rrm.hashlib_sha256(__file__)  # this file as the run started (provenance)

FS_RADAR = 10.0
FS_PSG = 10.0
X4_FS_HZ = 23.328e9  # Novelda X4 datasheet Rev A, Table 1.3 (RX sampling rate, typical)
C = 299_792_458.0
DAY_S = 86400.0
WIDE_FROM, WIDE_TO = 91, 452  # MATLAB 92:452
ANALYSED_BINS = 205  # MATLAB Range_Man_fasttime = 1:205
SEGMENT_FRAMES = 3000  # 300 s [D]
SELECT_FRAMES = 600  # 60 s [D]
MIN_OVERLAP_S = 2 * 3600.0
WINDOW_FRAMES = 200  # the product's 20 s at 10 Hz
STAGES = {5: "wake", 4: "N1", 3: "N2", 2: "N3", 1: "REM"}
EVENTS = {0: "none", 1: "hypopnea", 2: "apnea"}


def night_key(path):
    """PolysomnographyDataset_912_d230303.mat -> 912_d230303."""
    return Path(path).stem.replace("PolysomnographyDataset_", "")


def load(path, names):
    return scipy.io.loadmat(path, variable_names=list(names), squeeze_me=True, struct_as_record=False)


# ---------------------------------------------------------------- layout

def describe(v):
    a = np.asarray(v)
    s = f"{a.dtype} {a.shape}"
    if a.dtype.kind in "fiu" and a.size:
        f = a.astype(float).ravel()
        fin = f[np.isfinite(f)]
        if fin.size:
            s += f" min {fin.min():.6g} max {fin.max():.6g} first {f[0]:.6g} last {f[-1]:.6g}"
            if a.ndim == 1 and a.size > 1:
                s += f" median step {np.median(np.diff(f)):.6g}"
    elif a.dtype.kind in "OU" and a.size:
        s += f" first {a.ravel()[0]!r:.80}"
    return s


def cmd_layout(a):
    for p in a.files:
        print(p)
        if p.endswith(".xlsx"):
            import openpyxl

            wb = openpyxl.load_workbook(p, read_only=True, data_only=True)
            for ws in wb.worksheets:
                rows = list(ws.iter_rows(values_only=True))
                print(f"  sheet {ws.title!r}: {len(rows)} rows")
                for r in rows[:4]:
                    print(f"    {r}")
            continue
        for name, _, cls in scipy.io.whosmat(p):
            print(f"  {name} ({cls})")
            st = load(p, [name])[name]
            for f in getattr(st, "_fieldnames", []):
                print(f"    {f}: {describe(getattr(st, f))}")
    return 0


# ---------------------------------------------------------------- radar

def overlap_indices(t_psg, t_radar):
    """The radar frames nearest the PSG's first and last time (the authors' rule), inclusive."""
    return int(np.argmin(np.abs(t_psg[0] - t_radar))), int(np.argmin(np.abs(t_psg[-1] - t_radar)))


def analysed_bins(raw):
    """The authors' bins: 92:452 of a recording wider than 359 bins, then 1:205 (MATLAB indices)."""
    x = raw[:, WIDE_FROM:WIDE_TO] if raw.shape[1] > 359 else raw
    return x[:, :ANALYSED_BINS], (WIDE_FROM if raw.shape[1] > 359 else 0)


def carrier_hz(x, fs=X4_FS_HZ, every=100, nfft=4096, floor_hz=1e9):
    """The fast-time spectral peak (mean power over every `every`th frame), Hz."""
    sub = x[::every] - x[::every].mean(axis=1, keepdims=True)
    p = (np.abs(np.fft.rfft(sub, n=nfft, axis=1)) ** 2).mean(axis=0)
    f = np.fft.rfftfreq(nfft, 1.0 / fs)
    p[f < floor_hz] = 0.0
    return float(f[int(np.argmax(p))])


def segments(z, seg=SEGMENT_FRAMES, select=SELECT_FRAMES):
    """(first frame, bin, its variance) per segment: the bin with the largest
    slow-time variance of the complex samples over the segment's first `select`
    frames; segments shorter than `select` or with every bin constant are skipped
    and returned apart as (first frame, reason)."""
    kept, dropped = [], []
    for k0 in range(0, len(z), seg):
        s = z[k0 : k0 + seg]
        if len(s) < select:
            dropped.append((k0, "shorter than 60 s"))
            continue
        head = s[:select]
        v = np.mean(np.abs(head - head.mean(axis=0)) ** 2, axis=0)
        b = int(np.argmax(v))
        if not v[b] > 0:
            dropped.append((k0, "every bin constant"))
            continue
        kept.append((k0, b, float(v[b])))
    return kept, dropped


def displacement(z_bin, fc):
    return np.unwrap(np.angle(z_bin)) * C / (4 * math.pi * fc)


def listed_sha256(path):
    """The file's sha256 as the download's SHA256SUMS beside it lists it, or None."""
    sums = Path(path).parent / "SHA256SUMS"
    if not sums.exists():
        return None
    for line in sums.read_text().splitlines():
        h, _, name = line.partition("  ")
        if name.strip() == Path(path).name:
            return h
    return None


def provenance(out, cmd, inputs):
    rrm.write_provenance(out, cmd, __file__, TOOL_SHA256, inputs)


def extract_one(job):
    path, out = job
    key = night_key(path)
    sha = rrm.hashlib_sha256(path)
    m = load(path, ["Alice_Array", "Radar_Array"])
    A, R = m["Alice_Array"], m["Radar_Array"]
    tp, tr = np.asarray(A.Time_Compensated, float), np.asarray(R.Time, float)
    raw = np.asarray(R.RawDataArray, float)
    if raw.ndim != 2 or raw.shape[0] != len(tr):
        raise ValueError(f"{key}: RawDataArray {raw.shape} for {len(tr)} radar times")
    for f in ("SleepStage", "EventsN", "ABD", "BR"):
        if len(np.asarray(getattr(A, f))) != len(tp):
            raise ValueError(f"{key}: {f} is not on Time_Compensated")
    i0, i1 = overlap_indices(tp, tr)
    t_ref = tr[i0]
    tr_s = (tr[i0 : i1 + 1] - t_ref) * DAY_S
    tp_s = (tp - t_ref) * DAY_S
    night = {"night": key, "file": Path(path).name, "sha256": sha, "sha256Listed": listed_sha256(path), "radarFrames": int(len(tr)), "fastTimeBins": int(raw.shape[1]), "overlapFrames": int(i1 - i0 + 1),
             "overlapS": float(tr_s[-1]), "radarStart": float(t_ref), "psgSamples": int(len(tp)), "psgStepS": float(np.median(np.diff(tp_s))),
             "frameIntervalMedianS": float(np.median(np.diff(tr_s))), "frameIntervalMeanS": float(np.mean(np.diff(tr_s))),
             "frameGapsOver0.5s": int(np.sum(np.diff(tr_s) > 0.5)), "maxFrameGapS": float(np.max(np.diff(tr_s)))}
    if night["overlapS"] < MIN_OVERLAP_S:
        night["excluded"] = f"radar and PSG overlap {night['overlapS'] / 3600:.2f} h, under 2 h"
        return night, []
    x, first_col = analysed_bins(raw[i0 : i1 + 1])
    fc = carrier_hz(x)
    z = scipy.signal.hilbert(x, axis=1)
    kept, dropped = segments(z)
    night.update({"carrierHz": fc, "firstColumn": first_col, "segments": len(kept), "segmentsDropped": [{"frame": k, "why": w} for k, w in dropped]})
    if not kept:
        night["excluded"] = "no segment has a bin that varies"
        return night, []
    meta = []
    for k0, b, var in kept:
        d = displacement(z[k0 : k0 + SEGMENT_FRAMES, b], fc)
        name = f"{key}__seg{k0 / FS_RADAR:g}"
        d.astype("<f8").tofile(Path(out) / "disp" / f"{name}.f64le")
        seg_t = tr_s[k0 : k0 + len(d)]
        meta.append({"night": key, "segment": name, "frame0": k0, "frames": int(len(d)), "bin": b, "column": first_col + b,
                     "rangeFromFirstAnalysedBinM": b * C / (2 * X4_FS_HZ), "variance": var, "gapsOver0.5s": int(np.sum(np.diff(seg_t) > 0.5))})
    np.savez(Path(out) / "psg" / f"{key}.npz", radar_t=tr_s, psg_t=tp_s, abd=np.asarray(A.ABD), stage=np.asarray(A.SleepStage),
             events=np.asarray(A.EventsN), br=np.asarray(A.BR, float))
    return night, meta


def cmd_extract(a):
    out = Path(a.out)
    (out / "disp").mkdir(parents=True, exist_ok=True)
    (out / "psg").mkdir(parents=True, exist_ok=True)
    files = sorted(Path(a.data).glob("PolysomnographyDataset_*.mat"))
    jobs = [(str(p), str(out)) for p in files]
    if a.workers > 1:
        from multiprocessing import Pool

        with Pool(a.workers) as pool:
            results = pool.map(extract_one, jobs, chunksize=1)
    else:
        results = [extract_one(j) for j in jobs]
    with open(out / "nights.jsonl", "w") as nf, open(out / "meta.jsonl", "w") as mf:
        for night, meta in results:
            nf.write(rrm.dumps(night) + "\n")
            for m in meta:
                mf.write(rrm.dumps(m) + "\n")
    bad = [n["night"] for n, _ in results if n.get("sha256Listed") not in (None, n["sha256"])]
    if bad:
        raise SystemExit(f"sha256 differs from the download's SHA256SUMS: {bad}")
    provenance(out, "extract", {n["file"]: n["sha256"] for n, _ in results})
    ex = [n for n, _ in results if "excluded" in n]
    print(f"{len(results)} nights, {len(ex)} excluded, {sum(len(m) for _, m in results)} segments -> {out}")
    for n in ex:
        print(f"  excluded {n['night']}: {n['excluded']}")
    return 0


# ---------------------------------------------------------------- windows

def demographics(path):
    import openpyxl

    ws = openpyxl.load_workbook(path, read_only=True, data_only=True).worksheets[0]
    rows = list(ws.iter_rows(values_only=True))
    head = [str(h).strip() if h is not None else "" for h in rows[0]]
    col = {h: head.index(h) for h in ("Age", "AHI #/h(sleep) (TST)", "Severity")}
    out = {}
    for r in rows[1:]:
        if not r[0]:
            continue
        key = str(r[0]).strip().strip("'").replace("Syncronized_data__", "").replace(".mat", "")
        out[key] = {"age": r[col["Age"]], "ahi": r[col["AHI #/h(sleep) (TST)"]], "severity": r[col["Severity"]]}
    return out


def window_rows(night, recs, psg, extra, person):
    """One row per product estimate of the night: its window's references and labels."""
    tr, tp = psg["radar_t"], psg["psg_t"]
    abd_f = rrm.michler_filter(psg["abd"].astype(float), FS_PSG)
    rows, outside = [], 0
    for r in recs:
        e = int(round(r["t"] * FS_RADAR)) - 1
        s = e - WINDOW_FRAMES + 1
        if s < 0 or e >= len(tr):
            outside += 1
            continue
        t0, t1 = float(tr[s]), float(tr[e])
        i0, i1 = int(np.searchsorted(tp, t0)), int(np.searchsorted(tp, t1, side="right"))
        if i1 - i0 < 2:
            outside += 1
            continue
        st = Counter(int(v) for v in psg["stage"][i0:i1])
        br = psg["br"][i0:i1]
        row = {"recording": night, "subject": night, "t": r["t"], "product": r["rateBpm"], "quality": r["quality"],
               "windowS": t1 - t0, "stage": STAGES.get(st.most_common(1)[0][0], str(st.most_common(1)[0][0])), "stageMixed": len(st) > 1,
               "event": EVENTS.get(int(psg["events"][i0:i1].max()), "other"),
               "ref_abd_zc": rrm.zc_bpm(abd_f[i0:i1], FS_PSG), "ref_br": float(br.mean()) if np.all(br > 0) else None,
               "abdConstant": bool(np.ptp(psg["abd"][i0:i1]) == 0),
               "age": person.get("age"), "ahi": person.get("ahi"), "severity": person.get("severity")}
        for nm, by in extra.items():
            row["x_" + nm] = by.get((night, round(r["t"], 3)))
        rows.append(row)
    return rows, outside


def cmd_windows(a):
    out = Path(a.out)
    recs = {}
    for line in open(a.records):
        r = json.loads(line)
        recs.setdefault(r["recording"], []).append(r)
    extra = {}
    for spec in a.extra or []:
        nm, path = spec.split("=", 1)
        extra[nm] = {(r["recording"], round(r["t"], 3)): r["rateBpm"] for r in map(json.loads, open(path))}
    people = demographics(a.demographics)
    rows, outside, missing = [], 0, []
    for night in sorted(recs):
        if night not in people:
            missing.append(night)
        with np.load(out / "psg" / f"{night}.npz", allow_pickle=False) as z:
            psg = {k: z[k] for k in z.files}
        r, o = window_rows(night, recs[night], psg, extra, people.get(night, {}))
        rows += r
        outside += o
    with open(out / "windows.jsonl", "w") as f:
        for r in rows:
            f.write(rrm.dumps(r) + "\n")
    ins = [a.records, a.demographics] + [s.split("=", 1)[1] for s in a.extra or []] + [str(out / "psg" / f"{n}.npz") for n in sorted(recs)]
    provenance(out, "windows", {p: rrm.hashlib_sha256(p) for p in ins})
    print(f"{len(rows)} windows from {len(recs)} nights, {outside} outside the PSG; nights missing from the demographic table: {missing or 'none'} -> {out}")
    return 0


# ---------------------------------------------------------------- summary

def br_distribution(rows):
    v = np.array([r["ref_br"] for r in rows if r.get("ref_br")], float)
    if not len(v):
        return {"n": 0}
    return {"n": int(len(v)), "p1": float(np.percentile(v, 1)), "median": float(np.median(v)), "p99": float(np.percentile(v, 99)),
            "shareIn6to60": float(np.mean((v >= 6) & (v <= 60)))}


def refused(r, min_quality):
    """Whether the product's peak-quality gate refuses the estimate. A quality
    that is not finite (the records write it null) is not refused, as in the
    product, where `quality < min_quality` is false for NaN; such estimates are
    listed in the summary (qualityNotFinite)."""
    return r["quality"] is not None and r["quality"] < min_quality


def cmd_summary(a):
    rows = [json.loads(l) for l in open(a.windows)]
    nights = [json.loads(l) for l in open(a.nights)]
    scored = [r for r in rows if r["event"] == "none"]
    groups = {"all": lambda r: True}
    groups.update({f"stage {s}": (lambda s: lambda r: r["stage"] == s)(s) for s in STAGES.values()})
    groups.update({"age < 65": lambda r: r["age"] is not None and r["age"] < 65, "age >= 65": lambda r: r["age"] is not None and r["age"] >= 65})
    for sev in sorted({str(r["severity"]) for r in rows if r.get("severity")}):
        groups[f"severity {sev}"] = (lambda sev: lambda r: str(r.get("severity")) == sev)(sev)
    refs = ("ref_abd_zc", "ref_br")
    s = {"nights": len(nights), "excluded": [{"night": n["night"], "why": n["excluded"]} for n in nights if "excluded" in n],
         "windows": len(rows), "byEvent": dict(Counter(r["event"] for r in rows)), "abdConstantWindows": sum(r["abdConstant"] for r in scored),
         "brDistribution": br_distribution(scored), "minQuality": a.min_quality,
         "qualityNotFinite": [[r["recording"], r["t"], r["event"]] for r in rows if r["quality"] is None], "scored": {}, "events": {}}
    for g, w in groups.items():
        sel = [r for r in scored if w(r)]
        s["scored"][g] = {ref: rrm.adapter_stats(sel, ref) for ref in refs}
    for ev in ("hypopnea", "apnea"):
        sel = [r for r in rows if r["event"] == ev]
        s["events"][ev] = {"windows": len(sel), "refusedShare": float(np.mean([refused(r, a.min_quality) for r in sel])) if sel else None,
                           **{ref: rrm.adapter_stats(sel, ref) for ref in refs}}
    out = Path(a.out)
    with open(out / "summary.json", "w") as f:
        f.write(rrm.dumps(s, indent=1))
    lines = [f"Nights {s['nights']} ({len(s['excluded'])} excluded); windows {s['windows']} by event {s['byEvent']}; scored (no event) windows "
             f"with a constant ABD: {s['abdConstantWindows']}. Product = spectral peak (A), counting = B, on the same windows; against ABD's zero "
             f"crossings (ref_abd_zc, primary) and the PSG's BR trend (ref_br; its values over the scored windows: {s['brDistribution']}). "
             f"Per-night values are in summary.json (perSubject; one night per participant).", ""]
    table = [((g, ref), st) for g, by in s["scored"].items() for ref, st in by.items()]
    table += [((f"{ev} windows (refused {e['refusedShare']:.0%})" if e["refusedShare"] is not None else f"{ev} windows", ref), e[ref]) for ev, e in s["events"].items() for ref in refs]
    lines += rrm.adapter_table(("group", "reference"), table)
    (out / "report.md").write_text("\n".join(lines) + "\n")
    provenance(out, "summary", {p: rrm.hashlib_sha256(p) for p in (a.windows, a.nights)})
    print("\n".join(lines[:16]))
    return 0


# ---------------------------------------------------------------- self-test

def check():
    import tempfile

    assert night_key("/x/PolysomnographyDataset_912_d230303.mat") == "912_d230303"
    # Overlap: the radar frames nearest the PSG's ends.
    tp = 739000.0 + np.arange(100) * 0.1 / DAY_S
    tr = 739000.0 + (np.arange(130) * 0.1 - 1.03) / DAY_S
    assert overlap_indices(tp, tr) == (10, 109)
    # Bins: the authors' crop of a wide recording, none of a narrow one.
    assert analysed_bins(np.zeros((3, 452)))[0].shape == (3, 205) and analysed_bins(np.zeros((3, 452)))[1] == 91
    assert analysed_bins(np.zeros((3, 359)))[0].shape == (3, 205) and analysed_bins(np.zeros((3, 359)))[1] == 0
    # A synthetic X4 frame: a 7.29 GHz pulse at fast-time bin 60 whose delay follows a 2 mm, 15 /min chest.
    fc, n_frames, n_bins = 7.29e9, 3600, 205
    t_fast = np.arange(n_bins) / X4_FS_HZ
    slow = np.arange(n_frames) / FS_RADAR
    d_true = 0.002 * np.sin(2 * math.pi * 0.25 * slow)
    tau = 2 * (0.40 + d_true) / C
    tau0 = 60 / X4_FS_HZ - 2 * 0.40 / C
    env = np.exp(-(((t_fast[None, :] - tau0 - tau[:, None]) * 1.4e9) ** 2))
    x = env * np.cos(2 * math.pi * fc * (t_fast[None, :] - tau0 - tau[:, None])) + 0.002 * np.random.default_rng(1).standard_normal((n_frames, n_bins))
    got_fc = carrier_hz(x)
    assert abs(got_fc - fc) < 0.02e9, got_fc
    z = scipy.signal.hilbert(x, axis=1)
    kept, dropped = segments(z)
    assert [k for k, _, _ in kept] == [0, 3000] and dropped == [] and all(abs(b - 60) <= 3 for _, b, _ in kept), kept
    d = displacement(z[:3000, kept[0][1]], got_fc)
    # Phase follows the carrier's delay: the recovered displacement is the chest's, to the carrier estimate's precision.
    assert np.max(np.abs((d - d[0]) + (d_true[:3000] - d_true[0]))) < 2e-4 or np.max(np.abs((d - d[0]) - (d_true[:3000] - d_true[0]))) < 2e-4
    short, why = segments(z[:500])
    assert short == [] and why == [(0, "shorter than 60 s")]
    flat, why = segments(np.ones((700, 4), complex))
    assert flat == [] and why == [(0, "every bin constant")]
    # Windows: a 15 /min abdomen, its PSG on the radar's clock; the window's references and labels.
    with tempfile.TemporaryDirectory() as tmp:
        tp_s = np.arange(0, 400, 0.1)
        abd = (40 * np.sin(2 * math.pi * 0.25 * tp_s)).astype(np.int16)
        stage = np.full(len(tp_s), 3, np.uint8)
        stage[tp_s >= 120] = 1
        events = np.zeros(len(tp_s), np.uint8)
        events[(tp_s >= 200) & (tp_s < 215)] = 2
        br = np.full(len(tp_s), 15.0)
        psg = {"radar_t": np.arange(0, 400, 0.0997), "psg_t": tp_s, "abd": abd, "stage": stage, "events": events, "br": br}
        recs = [{"t": 60.0, "rateBpm": 15.2, "quality": 5.0}, {"t": 135.0, "rateBpm": 14.0, "quality": 3.0}, {"t": 210.0, "rateBpm": 9.0, "quality": 1.0}]
        rows, outside = window_rows("912_d230303", recs, psg, {"count": {("912_d230303", 60.0): 15.0}}, {"age": 70, "ahi": 20.0, "severity": "Moderate"})
        assert outside == 0 and len(rows) == 3
        assert abs(rows[0]["ref_abd_zc"] - 15.0) < 0.8 and rows[0]["ref_br"] == 15.0 and rows[0]["stage"] == "N2" and not rows[0]["stageMixed"], rows[0]
        assert rows[0]["x_count"] == 15.0 and rows[1]["x_count"] is None and abs(rows[0]["windowS"] - 199 * 0.0997) < 1e-9
        assert rows[1]["stage"] == "REM" and rows[1]["stageMixed"] and rows[2]["event"] == "apnea" and rows[0]["event"] == "none"
        # The summary over windows of two nights: scored, by stage, events apart, strict JSON out.
        many = []
        for n, night in enumerate(("912_d230303", "913_d230417")):
            for k in range(30):
                many.append({**rows[0], "recording": night, "subject": night, "t": 60.0 + k, "product": 15.0 + 0.1 * k, "x_count": 15.0 + 0.05 * k, "age": 50 + 20 * n})
        many += [{**rows[2], "x_count": 9.5}, {**rows[2], "t": 220.0, "quality": None}]
        (Path(tmp) / "windows.jsonl").write_text("".join(rrm.dumps(r) + "\n" for r in many))
        (Path(tmp) / "nights.jsonl").write_text(rrm.dumps({"night": "912_d230303"}) + "\n" + rrm.dumps({"night": "x", "excluded": "radar and PSG overlap 1.00 h, under 2 h"}) + "\n")
        cmd_summary(argparse.Namespace(windows=str(Path(tmp) / "windows.jsonl"), nights=str(Path(tmp) / "nights.jsonl"), min_quality=2.0, out=tmp))
        s = json.loads((Path(tmp) / "summary.json").read_text())
        assert s["excluded"] == [{"night": "x", "why": "radar and PSG overlap 1.00 h, under 2 h"}] and s["byEvent"] == {"none": 60, "apnea": 2}
        assert s["scored"]["all"]["ref_abd_zc"]["n"] == 60 and s["scored"]["all"]["ref_abd_zc"]["subjects"] == 2 and s["scored"]["stage N2"]["ref_abd_zc"]["n"] == 60
        assert s["scored"]["age >= 65"]["ref_abd_zc"]["subjects"] == 1 and s["events"]["apnea"]["refusedShare"] == 0.5 and s["qualityNotFinite"] == [["912_d230303", 220.0, "apnea"]]
        assert "| all | ref_abd_zc | 2 | 60 |" in (Path(tmp) / "report.md").read_text()
    print("check: OK")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    sub = ap.add_subparsers(dest="cmd")
    lay = sub.add_parser("layout")
    lay.add_argument("files", nargs="+")
    e = sub.add_parser("extract")
    e.add_argument("--data", required=True)
    e.add_argument("--out", required=True)
    e.add_argument("--workers", type=int, default=4)
    w = sub.add_parser("windows")
    w.add_argument("--out", required=True)
    w.add_argument("--records", required=True)
    w.add_argument("--extra", action="append")
    w.add_argument("--demographics", required=True)
    s = sub.add_parser("summary")
    s.add_argument("--windows", required=True)
    s.add_argument("--nights", required=True)
    s.add_argument("--min-quality", type=float, required=True)
    s.add_argument("--out", required=True)
    a = ap.parse_args()
    if a.check:
        return check()
    return {"layout": cmd_layout, "extract": cmd_extract, "windows": cmd_windows, "summary": cmd_summary}.get(a.cmd, lambda _: ap.print_help() or 2)(a)


if __name__ == "__main__":
    sys.exit(main())
