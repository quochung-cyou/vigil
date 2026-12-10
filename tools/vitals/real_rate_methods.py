#!/usr/bin/env python3
"""Established breathing-rate methods on the Schellenberger et al. 2020 radar
data, on exactly the windows the product's estimator scored
(vigil-vitals-lab vigil_breathing_real), for the diagnosis in
docs/results/vitals_real_preregistration.md.

  real_rate_methods.py windows --data EXTRACT --records records_real.jsonl \
      --displacement DISPDIR --split split.json --subjects development \
      --out OUT [--workers 8]
  real_rate_methods.py summary --windows OUT/windows.jsonl --fits OUT/ellipse_fits.jsonl --out OUT
  real_rate_methods.py report --summary OUT/summary.json > OUT/report.md
  real_rate_methods.py confirm --windows HELDOUT/windows.jsonl --extra count=COUNT/records_real.jsonl \
      --split split.json --candidate-code "PATCH sha256 …" --out OUT   # the pre-registered held-out test (CONFIRM_*)
  real_rate_methods.py same A/records_real.jsonl B/records_real.jsonl [--scenario Resting]   # the same estimates?
  real_rate_methods.py same --windows A/windows.jsonl B/windows.jsonl   # every field of every window
  real_rate_methods.py matcheck --rust-bin vigil_breathing_real FILE.mat...
  real_rate_methods.py --check

Every file it writes is strict JSON (`dumps`: a value a method could not give
is null, never NaN), as vigil-vitals-lab reads it.

Run with the pinned environment (tools/vitals/requirements.txt: `python3 -m venv
~/tools/venvs/vigil-vitals; ~/tools/venvs/vigil-vitals/bin/pip install -r
tools/vitals/requirements.txt`; NumPy is held at 2.4 because scikit-image
0.26's EllipseModel fails on NumPy 2.5's always-complex `linalg.eig`), `python -I`,
from outside the data directory; the .mat files are read as data only
(scipy.io.loadmat), nothing in them is executed.

Inputs
- EXTRACT: the dataset's GDN*/GDN*_*_<Scenario>.mat (tools/vitals/fetch_radar_dataset.py).
- records_real.jsonl: one line per product estimate (recording, t = the end of
  its window in s, rateBpm, quality, referenceBpm = vigil_vitals_lab::real::
  reference_breaths counted in the window, referenceDominantBpm).
- DISPDIR: the product adapter's chest displacement per recording at the
  product's 20 Hz (vigil_breathing_real --dump-displacement): <recording>.f64le,
  little-endian float64, metres; sample k is the mean of raw samples
  [100k, 100k+100) and the product's estimate at t ends at sample round(20 t) - 1.
- split.json: tools/vitals/subject_split.py; only --subjects are read.

What is computed for each product window [t - 20 s, t] (and, for the window
length diagnosis, [t - L, t] with L = 30 and 60 s):

Displacements
- prod: the product adapter's (Kåsa circle fit of the IQ per 30 s block, then
  the arctangent of the offset-removed IQ, unwrapped; vigil_vitals_lab::real).
- ell: ellipse-corrected arctangent demodulation, the dataset authors'
  published processing (Schellenberger 2020 Usage Notes; Michler et al.,
  Sensors 2019;19:2492 sec. 4.1: an ellipse fitted to the IQ samples
  normalises them to a unit circle, whose angle is the phase): the ellipse is
  fitted per 30 s block with scikit-image's EllipseModel (Halir & Flusser 1998
  direct least squares) on every 10th sample, the samples are mapped onto the
  unit circle, and the phase steps are accumulated (the first step of a block
  is taken under that block's own mapping, so no step appears at block edges).
  Both are reduced to 20 Hz by the product's block mean.

Rate methods (rate in breaths/min)
- product: the product's own estimate (records_real.jsonl).
- mimic_*: the product's stage re-expressed with SciPy (causal 2nd-order
  Butterworth high-pass and low-pass sections, 5 s settling, symmetric Hann
  periodogram zero-padded to 4096 bins at 20 Hz, maximum in the band with a
  parabolic refinement). mimic_prod must reproduce `product`; the variants
  change one factor each: lo3 (band from 3 /min, high-pass 0.05 Hz), w30 and
  w60 (window length).
- Michler et al. 2019 sec. 4.2 (the dataset authors' respiration analysis):
  4th-order Butterworth band-pass 0.05-0.5 Hz, applied zero-phase over the
  whole recording (offline), then on the window: fft (Hann periodogram peak in
  0.05-0.5 Hz), acf (largest autocorrelation peak at lags 2-20 s), zc (60 fs /
  (2 mean interval between zero crossings), NeuroKit2 signal_zerocrossings).
- nk: NeuroKit2 rsp_clean(method="khodadad2018") and
  rsp_findpeaks(method="khodadad2018") over the whole recording; the breaths
  (peaks) in the window give (n - 1) * 60 / (last - first), the formula of
  vigil_vitals_lab::real::reference_rate.

References (from the thoracic impedance tfm_z0, 100 Hz)
- ref_prod: the product lab's reference (records_real.jsonl referenceBpm).
- ref_nk: NeuroKit2 khodadad2018 cleaning and peaks, counted as above.
- ref_zc: Michler's zero-crossing rate on the 0.05-0.5 Hz band-passed impedance.
- ref_psd: the impedance window's dominant frequency (records referenceDominantBpm).
- ref_tfm: the Task Force Monitor's own breathing rate (tfm_param.BR, beat to
  beat; its algorithm is the maker's), averaged over the window, where the
  dataset has TFM parameters.

Window labels from the protocol and the intervention button (tfm_intervention:
about 3.45 V, pressed below 1.7 V [D, half the idle level]):
Resting -> rest; Valsalva -> manoeuvre when the window overlaps a manoeuvre
(between the release of a start press and the next press), else breathing;
Apnea -> hold when the window overlaps a pressed interval, else breathing;
TiltUp -> upright after the last press, else tilting; TiltDown -> flat after
the last press, else tilting.
"""

import argparse
import json
import math
import os
import sys
from pathlib import Path

import numpy as np
import scipy.io
import scipy.signal

FS_PRODUCT = 20.0
DECIM = 100  # 2000 Hz radar -> 20 Hz, the product adapter's block mean
CW_CARRIER_HZ = 24.0e9  # vigil_vitals_lab::real::CW_CARRIER_HZ
C = 299_792_458.0
BLOCK_S = 30.0  # the adapter's block, kept for the ellipse fit
PRESSED_V = 1.7
WINDOWS_S = (20.0, 30.0, 60.0)
MICHLER_BAND_HZ = (0.05, 0.5)
ACF_LAGS_S = (2.0, 20.0)


# ---------------------------------------------------------------- output: strict JSON

def finite_or_none(x):
    """The value as JSON can hold it: a number a method could not give (NaN,
    ±inf) is None (null); NumPy scalars and arrays become Python ones."""
    if isinstance(x, dict):
        return {k: finite_or_none(v) for k, v in x.items()}
    if isinstance(x, (list, tuple, np.ndarray)):
        return [finite_or_none(v) for v in x]
    if isinstance(x, (bool, np.bool_)):
        return bool(x)
    if isinstance(x, (int, np.integer)):
        return int(x)
    if isinstance(x, (float, np.floating)):
        return float(x) if math.isfinite(x) else None
    return x


def dumps(obj, **kw):
    """Every file and line this tool writes (and the adapters that import it):
    strict JSON (RFC 8259), which vigil-vitals-lab reads; json refuses any
    non-finite number that is left (allow_nan=False)."""
    return json.dumps(finite_or_none(obj), allow_nan=False, **kw)


def write_provenance(out, cmd, tool, tool_sha256, inputs):
    """OUT/provenance_<cmd>.json, for an adapter beside this tool (parralejo.py,
    leecho.py): the command, the adapter's sha256 as it read itself at start
    (tool_sha256) and this file's (SELF_SHA256), the library versions and every
    input's sha256."""
    p = {"command": sys.argv, "tool": {Path(tool).name: tool_sha256, Path(__file__).name: SELF_SHA256},
         "python": sys.version.split()[0], "numpy": np.__version__, "scipy": scipy.__version__, "inputs": inputs}
    (Path(out) / f"provenance_{cmd}.json").write_text(dumps(p, indent=1) + "\n")


def adapter_stats(rows, ref, a="product", b="x_count"):
    """For an adapter's windows: method a (the product) against b (the counting
    candidate) on the windows where both and `ref` have a value: the paired
    subject-cluster bootstrap of section 6 (paired_stats, CONFIRM_BOOT draws,
    CONFIRM_SEED) and each method's Bland-Altman agreement (bias, LoA, MAE, p95)."""
    trip = paired(rows, a, b, ref, lambda r: True)
    if not trip:
        return {"n": 0}
    st = paired_stats(trip, boot_indices(len({t[0] for t in trip})))
    v = np.array([t[1:] for t in trip], dtype=float)
    st["agreementA"], st["agreementB"] = agreement(v[:, 0], v[:, 2]), agreement(v[:, 1], v[:, 2])
    return st


ADAPTER_COLUMNS = ("subjects", "windows", "MAE A (95 % CI)", "MAE B (95 % CI)", "ΔMAE B − A (95 % CI)", "bias A → B", "95 % LoA A → B", "p95 A → B")


def adapter_table(label_names, rows):
    """A markdown table of adapter_stats results: rows are (label cells, stats); fewer than two windows are left out."""
    head = list(label_names) + list(ADAPTER_COLUMNS)
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    for labels, st in rows:
        if st.get("n", 0) < 2:
            continue
        p, ci, ga, gb = st["point"], st["ci95"], st["agreementA"], st["agreementB"]
        cells = list(labels) + [st["subjects"], st["n"], f"{p['maeA']:.2f} ({ci['maeA'][0]:.2f}–{ci['maeA'][1]:.2f})",
                                f"{p['maeB']:.2f} ({ci['maeB'][0]:.2f}–{ci['maeB'][1]:.2f})", f"{p['dMae']:+.2f} ({ci['dMae'][0]:+.2f} to {ci['dMae'][1]:+.2f})",
                                f"{p['biasA']:+.2f} → {p['biasB']:+.2f}", f"{ga['loaLow']:+.2f} to {ga['loaHigh']:+.2f} → {gb['loaLow']:+.2f} to {gb['loaHigh']:+.2f}",
                                f"{ga['p95Abs']:.2f} → {gb['p95Abs']:.2f}"]
        out.append("| " + " | ".join(str(c) for c in cells) + " |")
    return out


# ---------------------------------------------------------------- data

def load(path):
    m = scipy.io.loadmat(str(path), squeeze_me=True)
    return {
        "name": Path(path).stem,
        "fs_radar": float(m["fs_radar"]),
        "i": np.asarray(m["radar_i"], dtype=float),
        "q": np.asarray(m["radar_q"], dtype=float),
        "fs_z0": float(m["fs_z0"]),
        "z0": np.asarray(m["tfm_z0"], dtype=float),
        "fs_int": float(m["fs_intervention"]),
        "intervention": np.asarray(m["tfm_intervention"], dtype=float),
        "tfm_br": tfm_breathing_rate(m),
    }


def tfm_breathing_rate(m):
    """The Task Force Monitor's own beat-to-beat breathing rate (tfm_param.BR at
    tfm_param_time, s), or None where the dataset has no TFM parameters
    (additional_data.xlsx, 'Measurement info'). The sheet gives its unit as
    1/min, but its values are 0.1-0.5, i.e. breaths per second: read as Hz
    and converted to /min [D, checked against the impedance breath count in
    the diagnosis]."""
    p = m.get("tfm_param")
    if p is None or getattr(p, "dtype", None) is None or not p.dtype.names or "BR" not in p.dtype.names:
        return None
    br = np.asarray(p["BR"].item(), dtype=float).ravel()
    tt = np.asarray(m["tfm_param_time"], dtype=float).ravel()
    if len(br) != len(tt) or len(br) == 0:
        return None
    return tt, br * 60.0


def scenario_of(recording):
    return recording.rsplit("_", 1)[1]


def subject_of(recording):
    return recording.split("_", 1)[0]


# ---------------------------------------------------------------- demodulation

def ellipse_map(model):
    (cx, cy), (a, b), th = model.center, model.axis_lengths, model.theta
    c, s = math.cos(th), math.sin(th)

    def phase(x, y):
        dx, dy = x - cx, y - cy
        return np.arctan2((-dx * s + dy * c) / b, (dx * c + dy * s) / a)

    return phase


def ellipse_displacement(i, q, fs, block_s=BLOCK_S, fit_every=10):
    """Ellipse-corrected arctangent demodulation per block; metres at fs. Also
    returns per-block fit diagnostics (axis ratio, covered arc in rad)."""
    from skimage.measure import EllipseModel

    lam = C / CW_CARRIER_HZ
    n = min(len(i), len(q))
    block = int(round(block_s * fs))
    steps = np.zeros(n)
    diag = []
    for s0 in range(0, n, block):
        s1 = min(s0 + block, n)
        pts = np.column_stack([i[s0:s1:fit_every], q[s0:s1:fit_every]])
        model = EllipseModel.from_estimate(pts)
        if not model:
            raise RuntimeError(f"ellipse fit failed on block {s0}-{s1}")
        ph = ellipse_map(model)
        lo = max(s0 - 1, 0)
        p = ph(i[lo:s1], q[lo:s1])
        d = np.angle(np.exp(1j * np.diff(p)))
        if s0 == 0:
            steps[1:s1] = d
        else:
            steps[s0:s1] = d
        un = np.cumsum(d)
        a, b = model.axis_lengths
        diag.append({"start_s": s0 / fs, "axis_ratio": float(min(a, b) / max(a, b)), "arc_rad": float(un.max() - un.min()) if len(un) else 0.0})
    return np.cumsum(steps) * lam / (4 * math.pi), diag


def decimate_mean(x, factor=DECIM):
    m = len(x) // factor
    return x[: m * factor].reshape(m, factor).mean(axis=1)


# ---------------------------------------------------------------- the product stage, re-expressed

def product_sos(lo_hz, hi_hz, fs):
    """The product's BandPass: one 2nd-order Butterworth high-pass and one
    2nd-order low-pass section (Q = 1/sqrt 2), run causally."""
    hp = scipy.signal.butter(2, lo_hz, btype="highpass", fs=fs, output="sos")
    lp = scipy.signal.butter(2, hi_hz, btype="lowpass", fs=fs, output="sos")
    return np.vstack([hp, lp])


def psd_peak_bpm(w, fs, lo_bpm, hi_bpm, nfft):
    """Symmetric-Hann periodogram (mean removed, zero padded) maximum in the
    band, refined by a parabola through the peak and its neighbours, as
    vigil_dsp::spectrum::{periodogram, peak_in_band}."""
    win = scipy.signal.windows.hann(len(w), sym=True)
    _, p = scipy.signal.periodogram(w, fs=fs, window=win, nfft=nfft, detrend="constant", scaling="spectrum")
    lo = int(math.floor(lo_bpm / 60 * nfft / fs))
    hi = min(int(math.ceil(hi_bpm / 60 * nfft / fs)), len(p) - 1)
    k = lo + int(np.argmax(p[lo : hi + 1]))
    delta = 0.0
    if 0 < k < len(p) - 1:
        a, b, c = p[k - 1], p[k], p[k + 1]
        den = a - 2 * b + c
        if abs(den) > np.finfo(float).eps:
            delta = float(np.clip(0.5 * (a - c) / den, -0.5, 0.5))
    return (k + delta) * fs / nfft * 60.0


def mimic_series(x, fs=FS_PRODUCT, lo_bpm=6.0, hi_bpm=60.0, settle_s=5.0):
    y = scipy.signal.sosfilt(product_sos(lo_bpm / 60, hi_bpm / 60, fs), x)
    y[: int(round(settle_s * fs))] = np.nan
    return y


# ---------------------------------------------------------------- Michler et al. 2019

def michler_filter(x, fs):
    sos = scipy.signal.butter(4, MICHLER_BAND_HZ, btype="bandpass", fs=fs, output="sos")
    return scipy.signal.sosfiltfilt(sos, x)


def acf_bpm(w, fs, lags_s=ACF_LAGS_S):
    w = w - w.mean()
    r = scipy.signal.correlate(w, w, mode="full", method="fft")[len(w) - 1 :]
    lo, hi = int(round(lags_s[0] * fs)), min(int(round(lags_s[1] * fs)), len(r) - 2)
    if hi <= lo + 1:
        return float("nan")
    peaks, _ = scipy.signal.find_peaks(r[lo : hi + 1])
    if len(peaks) == 0:
        return float("nan")
    k = lo + int(peaks[np.argmax(r[lo + peaks])])
    a, b, c = r[k - 1], r[k], r[k + 1]
    den = a - 2 * b + c
    delta = float(np.clip(0.5 * (a - c) / den, -0.5, 0.5)) if abs(den) > 0 else 0.0
    return 60.0 * fs / (k + delta)


def zc_bpm(w, fs):
    import neurokit2 as nk

    zc = np.asarray(nk.signal_zerocrossings(w))
    if len(zc) < 3:
        return float("nan")
    return 60.0 * fs / (2.0 * float(np.mean(np.diff(zc))))


# ---------------------------------------------------------------- NeuroKit2 breath counting

def nk_breath_times(x, fs):
    import neurokit2 as nk

    clean = nk.rsp_clean(x, sampling_rate=fs, method="khodadad2018")
    info = nk.rsp_findpeaks(clean, sampling_rate=fs, method="khodadad2018")
    return np.asarray(info["RSP_Peaks"], dtype=float) / fs


def nk_peak_times(cleaned, fs):
    """NeuroKit2's khodadad2018 breath peaks on a signal already band-passed
    (here the impedance after Michler's 0.05-0.5 Hz band-pass: NeuroKit2's
    own khodadad2018 cleaning keeps 0.05-3 Hz, where the thoracic impedance
    still carries its cardiac component, and its zero-crossing peaks then
    count heartbeats; seen on the development subjects, section 3)."""
    import neurokit2 as nk

    info = nk.rsp_findpeaks(cleaned, sampling_rate=fs, method="khodadad2018")
    return np.asarray(info["RSP_Peaks"], dtype=float) / fs


def mean_of(rows, key, where):
    v = [r[key] for r in rows if where(r) and r.get(key) is not None and np.isfinite(r[key]) and r[key] > 0]
    return {"n": len(v), "mean": float(np.mean(v)) if v else None}


# Michler et al., Sensors 2019;19:2492 (CC BY 4.0), Table 1: the same study's 30
# subjects at rest, supine, 30 s windows; mean rate by zero crossings of the
# impedance (RRzc,TFM) and of the radar (RRzc,RAD), /min, and the RMSE of the
# radar's zero-crossing rate against the impedance's, /min. The paper numbers
# its subjects 1-30; that ID n is GDN00nn is assumed [D], not stated.
MICHLER_2019_TABLE1 = {
    1: (7.92, 8.28, 0.921), 2: (12.25, 12.38, 0.511), 3: (4.77, 4.62, 0.575), 4: (10.86, 10.86, 0.106), 5: (8.95, 8.99, 0.364),
    6: (11.54, 12.59, 2.591), 7: (6.01, 6.48, 1.245), 8: (13.08, 13.52, 1.169), 9: (8.83, 9.08, 1.075), 10: (11.99, 11.99, 0.100),
    11: (17.08, 17.26, 0.998), 12: (9.75, 9.65, 0.472), 13: (11.02, 11.03, 0.043), 14: (13.35, 13.38, 0.083), 15: (8.38, 8.45, 0.232),
    16: (15.27, 15.25, 0.160), 17: (13.81, 13.50, 1.026), 18: (12.88, 12.53, 2.114), 19: (13.25, 13.36, 0.853), 20: (10.52, 10.48, 0.139),
    21: (17.83, 17.91, 0.409), 22: (16.79, 13.84, 4.087), 23: (8.68, 8.67, 0.068), 24: (13.21, 13.10, 0.575), 25: (12.52, 12.43, 0.487),
    26: (12.48, 12.46, 0.085), 27: (10.63, 10.61, 0.053), 28: (6.32, 5.96, 0.874), 29: (10.37, 10.54, 1.005), 30: (11.04, 11.81, 2.429),
}

# The A121 phase method's step limit per frame: lambda/4 at 60.5 GHz times
# RADIAL_SPEED_MARGIN 0.8 (vigil_core::radar::radial_speed_limit_m_s), m.
PHASE_LIMIT_M = 299_792_458.0 / 60.5e9 / 4.0 * 0.8


def count_rate(times, t0, t1):
    """vigil_vitals_lab::real::reference_rate: (n - 1) per minute over the time
    from the first to the last breath inside [t0, t1]; 0 with fewer than two."""
    inside = times[(times >= t0) & (times <= t1)]
    if len(inside) < 2:
        return 0.0
    return (len(inside) - 1) * 60.0 / (inside[-1] - inside[0])


# ---------------------------------------------------------------- labels

def pressed_intervals(sig, fs):
    b = sig < PRESSED_V
    e = np.flatnonzero(np.diff(b.astype(np.int8)))
    starts = list((e[np.diff(b.astype(np.int8))[e] > 0] + 1) / fs)
    ends = list((e[np.diff(b.astype(np.int8))[e] < 0] + 1) / fs)
    if b[0]:
        starts.insert(0, 0.0)
    if b[-1]:
        ends.append(len(sig) / fs)
    return list(zip(starts, ends))


def label(scenario, presses, t0, t1):
    def overlaps(a, b):
        return a < t1 and b > t0

    if scenario == "Resting":
        return "rest"
    if scenario == "Apnea":
        return "hold" if any(overlaps(a, b) for a, b in presses) else "breathing"
    if scenario == "Valsalva":
        manoeuvres = [(presses[k][1], presses[k + 1][0]) for k in range(0, len(presses) - 1, 2)]
        return "manoeuvre" if any(overlaps(a, b) for a, b in manoeuvres) else "breathing"
    if scenario in ("TiltUp", "TiltDown"):
        last = presses[-1][1] if presses else float("inf")
        done = "upright" if scenario == "TiltUp" else "flat"
        return done if t0 >= last else "tilting"
    raise ValueError(scenario)


# ---------------------------------------------------------------- one recording

def window_slice(t, length_s, fs=FS_PRODUCT):
    last = int(round(t * fs)) - 1
    return last - int(round(length_s * fs)) + 1, last + 1


def process(job):
    path, recs, disp_path = job
    rec = load(path)
    name = rec["name"]
    scen = scenario_of(name)
    fsr = rec["fs_radar"]
    assert abs(fsr / DECIM - FS_PRODUCT) < 1e-9, fsr
    prod = np.fromfile(disp_path, dtype="<f8")
    ell_full, diag = ellipse_displacement(rec["i"], rec["q"], fsr)
    ell = decimate_mean(ell_full)
    n = min(len(prod), len(ell))
    disp = {"prod": prod[:n], "ell": ell[:n]}
    presses = pressed_intervals(rec["intervention"], rec["fs_int"])
    fz = rec["fs_z0"]
    z0 = np.where(np.isfinite(rec["z0"]), rec["z0"], np.nanmedian(rec["z0"]))
    ref_nk_times = nk_breath_times(z0, fz)
    z_mich = michler_filter(z0, fz)
    ref_nkm_times = nk_peak_times(z_mich, fz)
    series = {}
    for dn, x in disp.items():
        series[f"mimic_{dn}"] = (mimic_series(x), 6.0)
        series[f"mimic_{dn}_lo3"] = (mimic_series(x, lo_bpm=3.0), 3.0)
        series[f"mich_{dn}"] = michler_filter(x, FS_PRODUCT)
        series[f"nk_{dn}"] = nk_breath_times(x, FS_PRODUCT)
    out = []
    for r in recs:
        t = r["t"]
        row = {
            "recording": name, "subject": subject_of(name), "scenario": scen, "t": t,
            "label": label(scen, presses, t - 20.0, t),
            "product": r["rateBpm"], "quality": r["quality"],
            "ref_prod": r["referenceBpm"], "ref_psd": r.get("referenceDominantBpm"),
        }
        for L in WINDOWS_S:
            sfx = "" if L == 20.0 else f"_w{int(L)}"
            a, b = window_slice(t, L)
            if a < 0 or b > n:
                continue
            za, zb = int(round((t - L) * fz)), int(round(t * fz))
            row["ref_nk" + sfx] = count_rate(ref_nk_times, t - L, t)
            row["ref_nkm" + sfx] = count_rate(ref_nkm_times, t - L, t)
            if rec["tfm_br"] is not None:
                tt, br = rec["tfm_br"]
                sel = (tt >= t - L) & (tt <= t) & np.isfinite(br)
                row["ref_tfm" + sfx] = float(br[sel].mean()) if sel.any() else float("nan")
            zw = z_mich[max(za, 0) : zb]
            row["ref_zc" + sfx] = zc_bpm(zw, fz) if len(zw) > 10 else float("nan")
            for dn in disp:
                mim, lo = series[f"mimic_{dn}"]
                w = mim[a:b]
                if not np.isnan(w).any():
                    row[f"mimic_{dn}{sfx}"] = psd_peak_bpm(w, FS_PRODUCT, 6.0, 60.0, 4096)
                if L == 20.0:
                    w3 = series[f"mimic_{dn}_lo3"][0][a:b]
                    if not np.isnan(w3).any():
                        row[f"mimic_{dn}_lo3"] = psd_peak_bpm(w3, FS_PRODUCT, 3.0, 60.0, 4096)
                mw = series[f"mich_{dn}"][a:b]
                row[f"fft_{dn}{sfx}"] = psd_peak_bpm(mw, FS_PRODUCT, 3.0, 30.0, 4096)
                row[f"acf_{dn}{sfx}"] = acf_bpm(mw, FS_PRODUCT)
                row[f"zc_{dn}{sfx}"] = zc_bpm(mw, FS_PRODUCT)
                row[f"nk_{dn}{sfx}"] = count_rate(series[f"nk_{dn}"], t - L, t)
        out.append(row)
    fitd = {"recording": name, "blocks": len(diag), "axis_ratio_median": float(np.median([d["axis_ratio"] for d in diag])),
            "arc_rad_median": float(np.median([d["arc_rad"] for d in diag])), "arc_below_2pi_share": float(np.mean([d["arc_rad"] < 2 * math.pi for d in diag])),
            "steps": frame_steps(ell_full, fsr)}
    return out, fitd


STEP_RATES_HZ = (10.0, 20.0, 40.0, 60.0, 80.0)


def frame_steps(d, fs, rates=STEP_RATES_HZ):
    """The chest's radial step from one radar frame to the next at each frame
    rate, from the radar's own 2 kHz displacement (ellipse demodulation), m:
    |d(t + 1/f) - d(t)| at every sample, as percentiles. Against a 60.5 GHz
    phase method's limit of lambda/4 per frame (vigil_core::radar::
    radial_speed_limit_m_s). Includes heart motion, noise and any body
    movement in the recording."""
    out = {}
    for f in rates:
        k = int(round(fs / f))
        s = np.abs(d[k:] - d[:-k])
        out[str(int(f))] = {"p50": float(np.percentile(s, 50)), "p99": float(np.percentile(s, 99)), "p999": float(np.percentile(s, 99.9)), "max": float(s.max()), "n": int(len(s)), "aboveLimit": float(np.mean(s > PHASE_LIMIT_M))}
    return out


def cmd_windows(a):
    split = json.load(open(a.split))
    subjects = {"development": split["development"], "heldout": split["heldOut"], "all": split["development"] + split["heldOut"]}[a.subjects]
    by_rec = {}
    for line in open(a.records):
        r = json.loads(line)
        if subject_of(r["recording"]) in subjects:
            by_rec.setdefault(r["recording"], []).append(r)
    jobs = []
    for name in sorted(by_rec):
        subj = subject_of(name)
        path = Path(a.data) / subj / f"{name}.mat"
        disp = Path(a.displacement) / f"{name}.f64le"
        if not path.exists() or not disp.exists():
            raise SystemExit(f"missing {path} or {disp}")
        jobs.append((path, by_rec[name], disp))
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    import multiprocessing as mp

    with mp.get_context("fork").Pool(a.workers) as pool:
        results = pool.map(process, jobs, chunksize=1)
    with open(out / "windows.jsonl", "w") as f:
        for rows, _ in results:
            for r in rows:
                f.write(dumps(r) + "\n")
    with open(out / "ellipse_fits.jsonl", "w") as f:
        for _, d in results:
            f.write(dumps(d) + "\n")
    print(f"{sum(len(r) for r, _ in results)} windows from {len(jobs)} recordings ({a.subjects}) -> {out}")
    return 0


# ---------------------------------------------------------------- agreement

def agreement(m, r):
    """Bland & Altman 1986 as vigil_vitals_lab::bland_altman::agreement."""
    m, r = np.asarray(m, float), np.asarray(r, float)
    d = m - r
    n = len(d)
    if n < 2:
        return {"n": n}
    bias = float(d.mean())
    sd = float(d.std(ddof=1))
    ab = np.sort(np.abs(d))
    p95 = float(ab[min(int(round(0.95 * (n - 1))), n - 1)])
    return {"n": n, "bias": bias, "sd": sd, "loaLow": bias - 1.96 * sd, "loaHigh": bias + 1.96 * sd,
            "loaCiHalf": 1.96 * math.sqrt(3 * sd * sd / n), "mae": float(ab.mean()), "p95Abs": p95}


def pairs(rows, method, ref, where=lambda r: True):
    ms, rs = [], []
    for r in rows:
        mv, rv = r.get(method), r.get(ref)
        if mv is None or rv is None or not where(r):
            continue
        if not (np.isfinite(mv) and np.isfinite(rv)) or rv <= 0 or mv <= 0:
            continue
        ms.append(mv)
        rs.append(rv)
    return ms, rs


RATE_BINS = ((0, 8), (8, 12), (12, 16), (16, 20), (20, 100))
BIN_REF = "ref_zc"


def error_kinds(ms, rs, band_lo=6.0):
    ms, rs = np.asarray(ms), np.asarray(rs)
    if len(ms) == 0:
        return {}
    ratio = ms / rs
    return {"n": int(len(ms)), "atBandFloor": float(np.mean(ms < band_lo + 0.5)),
            "nearHalf": float(np.mean((ratio > 0.4) & (ratio < 0.6))), "nearDouble": float(np.mean((ratio > 1.8) & (ratio < 2.2))),
            "within1": float(np.mean(np.abs(ms - rs) <= 1.0)), "within2": float(np.mean(np.abs(ms - rs) <= 2.0)),
            "under2": float(np.mean(ms - rs < -2.0)), "over2": float(np.mean(ms - rs > 2.0))}


def merge_extra(rows, name, path):
    """Another estimator's records_real.jsonl (vigil_breathing_real's format) as
    method `x_<name>`, joined on (recording, t); its windows must be the
    product's (same t), or the join reports how many did not match."""
    by = {}
    for line in open(path):
        r = json.loads(line)
        by[(r["recording"], round(r["t"], 3))] = r["rateBpm"]
    hit = 0
    for r in rows:
        v = by.get((r["recording"], round(r["t"], 3)))
        if v is not None:
            r["x_" + name] = v
            hit += 1
    return hit


def cmd_summary(a):
    rows = [json.loads(l) for l in open(a.windows)]
    extras = {}
    for spec in getattr(a, "extra", None) or []:
        name, path = spec.split("=", 1)
        extras[name] = {"path": path, "windowsMatched": merge_extra(rows, name, path)}
    methods = sorted({k for r in rows for k in r if k.split("_")[0] in ("product", "mimic", "fft", "acf", "zc", "nk", "x")} - {"zc"})
    refs = ["ref_prod", "ref_nk", "ref_nkm", "ref_zc", "ref_psd", "ref_tfm"]
    rest = lambda r: r["scenario"] == "Resting"
    s = {"windows": len(rows), "recordings": len({r["recording"] for r in rows}), "subjects": sorted({r["subject"] for r in rows}), "extras": extras}
    # Mimic fidelity: the re-expressed product stage against the product's own output.
    pm, pp = pairs(rows, "mimic_prod", "product")
    s["mimicFidelity"] = {"n": len(pm), "medianAbs": float(np.median(np.abs(np.subtract(pm, pp)))) if pm else None,
                           "p99Abs": float(np.percentile(np.abs(np.subtract(pm, pp)), 99)) if pm else None}
    # References against each other (Resting).
    s["referenceAgreement"] = {f"{x} vs {y}": agreement(*pairs(rows, x, y, rest)) for i, x in enumerate(refs) for y in refs[i + 1 :]}
    # Every method against every reference, Resting, 20 s windows.
    s["resting"] = {}
    for m in methods:
        if "_w" in m:
            continue
        s["resting"][m] = {ref: agreement(*pairs(rows, m, ref, rest)) for ref in refs}
        for kref in ("ref_prod", "ref_zc"):
            s["resting"][m]["kinds_vs_" + kref] = error_kinds(*pairs(rows, m, kref, rest), band_lo=6.0 if m.startswith(("product", "mimic")) and "lo3" not in m else 3.0)
    # Window length (references over the same span).
    s["windowLength"] = {}
    for base in ("mimic_prod", "mimic_ell", "fft_ell", "nk_ell", "zc_ell", "acf_ell"):
        s["windowLength"][base] = {}
        for L, sfx in ((20, ""), (30, "_w30"), (60, "_w60")):
            s["windowLength"][base][str(L)] = {ref: agreement(*pairs(rows, base + sfx, ref + sfx, rest)) for ref in ("ref_nk", "ref_nkm", "ref_zc", "ref_tfm")}
    # Per subject, per scenario label, per reference-rate bin: the product and the best-known baselines.
    focus = [m for m in ("product", "mimic_ell", "mimic_prod_lo3", "mimic_ell_lo3", "fft_ell", "acf_ell", "zc_ell", "zc_prod", "nk_ell", "nk_prod", "fft_prod") if m in methods] + sorted(m for m in methods if m.startswith("x_"))
    s["bySubject"] = {}
    for subj in s["subjects"]:
        w = lambda r, subj=subj: rest(r) and r["subject"] == subj
        s["bySubject"][subj] = {m: {ref: agreement(*pairs(rows, m, ref, w)) for ref in ("ref_prod", "ref_nkm", "ref_zc", "ref_tfm")} for m in focus}
        s["bySubject"][subj]["refs"] = {f"{x} vs {y}": agreement(*pairs(rows, x, y, w)) for x, y in (("ref_prod", "ref_zc"), ("ref_prod", "ref_psd"), ("ref_nkm", "ref_zc"), ("ref_zc", "ref_psd"), ("ref_zc", "ref_tfm"), ("ref_prod", "ref_tfm"))}
        s["bySubject"][subj]["means"] = {k: mean_of(rows, k, w) for k in ("product", "zc_prod", "nk_prod", "ref_prod", "ref_zc", "ref_nkm", "ref_psd", "ref_tfm")}
        s["bySubject"][subj]["michler2019"] = MICHLER_2019_TABLE1.get(int(subj[3:]))
    labels = sorted({(r["scenario"], r["label"]) for r in rows})
    s["byLabel"] = {}
    for sc, lb in labels:
        w = lambda r, sc=sc, lb=lb: r["scenario"] == sc and r["label"] == lb
        s["byLabel"][f"{sc}/{lb}"] = {"windows": sum(1 for r in rows if w(r)),
                                      "refZeroShare_ref_prod": float(np.mean([r["ref_prod"] == 0 for r in rows if w(r)])) if any(w(r) for r in rows) else None}
        s["byLabel"][f"{sc}/{lb}"].update({m: {ref: agreement(*pairs(rows, m, ref, w)) for ref in ("ref_prod", "ref_zc")} for m in focus})
    s["byReferenceRate"] = {}
    for lo, hi in RATE_BINS:
        w = lambda r, lo=lo, hi=hi: rest(r) and r.get(BIN_REF) is not None and np.isfinite(r[BIN_REF]) and lo <= r[BIN_REF] < hi
        s["byReferenceRate"][f"{lo}-{hi}"] = {m: {ref: agreement(*pairs(rows, m, ref, w)) for ref in ("ref_prod", "ref_zc")} for m in focus}
    fits_path = getattr(a, "fits", None)
    if fits_path:
        fits = [json.loads(l) for l in open(fits_path)]
        s["ellipseFits"] = {sc: {"recordings": len(fs), "axisRatioMedian": float(np.median([f["axis_ratio_median"] for f in fs])),
                                 "arcRadMedian": float(np.median([f["arc_rad_median"] for f in fs])),
                                 "blocksBelow2piShare": float(np.mean([f["arc_below_2pi_share"] for f in fs]))}
                            for sc in sorted({scenario_of(f["recording"]) for f in fits}) for fs in [[f for f in fits if scenario_of(f["recording"]) == sc]]}
        rest_fits = [f for f in fits if scenario_of(f["recording"]) == "Resting"]
        s["frameStepsResting"] = {L: {"recordings": len(rest_fits), "p99Median": float(np.median([f["steps"][L]["p99"] for f in rest_fits])),
                                      "p99Max": float(max(f["steps"][L]["p99"] for f in rest_fits)), "p999Max": float(max(f["steps"][L]["p999"] for f in rest_fits)),
                                      "max": float(max(f["steps"][L]["max"] for f in rest_fits)), "aboveLimitMax": float(max(f["steps"][L].get("aboveLimit", float("nan")) for f in rest_fits)), "aboveLimitMedian": float(np.median([f["steps"][L].get("aboveLimit", float("nan")) for f in rest_fits]))} for L in rest_fits[0]["steps"]} if rest_fits else {}
    Path(a.out).mkdir(parents=True, exist_ok=True)
    with open(Path(a.out) / "summary.json", "w") as f:
        f.write(dumps(s, indent=1))
    print(dumps({"mimicFidelity": s["mimicFidelity"], "windows": s["windows"]}))
    return 0


# ---------------------------------------------------------------- markdown tables from summary.json

def _cell(g, key="mae", fmt="{:.2f}"):
    if not g or g.get("n", 0) < 2:
        return "–"
    return fmt.format(g[key])


def _row(name, g):
    if not g or g.get("n", 0) < 2:
        return f"| {name} | {g.get('n', 0) if g else 0} | – | – | – | – | – |"
    return f"| {name} | {g['n']} | {g['bias']:+.2f} | {g['sd']:.2f} | {g['loaLow']:+.2f} to {g['loaHigh']:+.2f} (±{g['loaCiHalf']:.2f}) | {g['mae']:.2f} | {g['p95Abs']:.2f} |"


HEAD = "| | n | bias | SD | 95 % LoA (CI) | MAE | p95 |\n|---|---|---|---|---|---|---|"


def report(s):
    out = [f"Windows {s['windows']}, recordings {s['recordings']}, subjects {', '.join(s['subjects'])}.", ""]
    for name, e in (s.get('extras') or {}).items():
        out += [f"Extra estimator x_{name}: {e['path']} ({e['windowsMatched']} windows matched).", ""]
    mf = s["mimicFidelity"]
    out.append(f"Mimic fidelity (SciPy re-expression against the product's own estimate): n {mf['n']}, median |Δ| {mf['medianAbs']:.4f} /min, 99th percentile {mf['p99Abs']:.4f} /min.")
    out += ["", "References against each other (Resting; first minus second):", "", HEAD]
    for k, g in s["referenceAgreement"].items():
        out.append(_row(k, g))
    for ref in ("ref_prod", "ref_zc", "ref_nkm", "ref_tfm", "ref_psd", "ref_nk"):
        out += ["", f"Every method against {ref} (Resting, the product's 20 s windows):", "", HEAD]
        for m, d in s["resting"].items():
            out.append(_row(m, d.get(ref)))
    for kref in ("ref_prod", "ref_zc"):
        out += ["", f"Error kinds against {kref} (Resting): share at the band floor, near half, near double, within 1 and 2 /min, more than 2 under, more than 2 over:", "",
                "| method | n | at floor | ~½ | ~2× | ≤1 | ≤2 | < −2 | > +2 |", "|---|---|---|---|---|---|---|---|---|"]
        for m, d in s["resting"].items():
            k = d.get("kinds_vs_" + kref) or {}
            if k:
                out.append(f"| {m} | {k['n']} | {k['atBandFloor']:.2f} | {k['nearHalf']:.2f} | {k['nearDouble']:.2f} | {k['within1']:.2f} | {k['within2']:.2f} | {k['under2']:.2f} | {k['over2']:.2f} |")
    out += ["", "Window length (references over the same span; MAE against ref_zc / ref_nkm / ref_tfm):", "", "| method | 20 s | 30 s | 60 s |", "|---|---|---|---|"]
    for m, d in s["windowLength"].items():
        cells = [" / ".join(_cell(d[L].get(r)) for r in ("ref_zc", "ref_nkm", "ref_tfm")) for L in ("20", "30", "60")]
        out.append(f"| {m} | " + " | ".join(cells) + " |")
    first = next(iter(s["bySubject"].values()))
    focus = [f for f in first if f not in ("refs", "means", "michler2019")]
    mk = list(first["means"].keys())
    out += ["", "By subject, Resting: mean rate, /min (n windows of the first), beside Michler et al. 2019 Table 1 (impedance and radar zero-crossing means, radar RMSE; ID n taken as GDN00nn):", "",
            "| subject | " + " | ".join(mk) + " | Michler TFM zc | Michler radar zc | Michler RMSE |", "|---" * (len(mk) + 4) + "|"]
    for subj, d in s["bySubject"].items():
        mm = d["means"]
        cells = [("–" if mm[k]["mean"] is None else f"{mm[k]['mean']:.2f}") for k in mk]
        cells[0] += f" ({mm[mk[0]]['n']})"
        mi = d.get("michler2019") or ("–", "–", "–")
        out.append(f"| {subj} | " + " | ".join(cells) + " | " + " | ".join(str(x) for x in mi) + " |")
    for ref in ("ref_prod", "ref_zc", "ref_nkm", "ref_tfm"):
        out += ["", f"By subject, Resting: bias / MAE against {ref}:", "", "| subject | " + " | ".join(focus) + " |", "|---" * (len(focus) + 1) + "|"]
        for subj, d in s["bySubject"].items():
            out.append(f"| {subj} | " + " | ".join(f"{_cell(d[m].get(ref), 'bias', '{:+.2f}')} / {_cell(d[m].get(ref))}" for m in focus) + " |")
    out += ["", "By subject, Resting: the references against each other (bias / MAE):", "", "| subject | " + " | ".join(next(iter(s["bySubject"].values()))["refs"].keys()) + " |",
            "|---" * (1 + len(next(iter(s["bySubject"].values()))["refs"])) + "|"]
    for subj, d in s["bySubject"].items():
        out.append(f"| {subj} | " + " | ".join(f"{_cell(g, 'bias', '{:+.2f}')} / {_cell(g)}" for g in d["refs"].values()) + " |")
    for ref in ("ref_prod", "ref_zc"):
        out += ["", f"By scenario and window label: windows, share with no reference breath (ref_prod), and bias / MAE against {ref}:", "",
                "| scenario/label | windows | ref 0 | " + " | ".join(focus) + " |", "|---" * (len(focus) + 3) + "|"]
        for lb, d in s["byLabel"].items():
            z = d.get("refZeroShare_ref_prod")
            out.append(f"| {lb} | {d['windows']} | {'–' if z is None else f'{z:.2f}'} | " + " | ".join(f"{_cell(d[m].get(ref), 'bias', '{:+.2f}')} / {_cell(d[m].get(ref))}" for m in focus) + " |")
    for ref in ("ref_prod", "ref_zc"):
        out += ["", f"By reference rate (ref_zc bins, /min), Resting: n, bias / MAE against {ref}:", "", "| ref_zc bin | " + " | ".join(focus) + " |", "|---" * (len(focus) + 1) + "|"]
        for b, d in s["byReferenceRate"].items():
            out.append(f"| {b} | " + " | ".join(f"{d[m].get(ref, {}).get('n', 0)}: {_cell(d[m].get(ref), 'bias', '{:+.2f}')} / {_cell(d[m].get(ref))}" for m in focus) + " |")
    if s.get("ellipseFits"):
        out += ["", "Ellipse fits per 30 s block (median over recordings): minor/major axis ratio, covered arc, share of blocks covering less than a full turn:", "",
                "| scenario | recordings | axis ratio | arc, rad | blocks < 2π |", "|---|---|---|---|---|"]
        for sc, g in s["ellipseFits"].items():
            out.append(f"| {sc} | {g['recordings']} | {g['axisRatioMedian']:.3f} | {g['arcRadMedian']:.1f} | {g['blocksBelow2piShare']:.2f} |")
    if s.get("frameStepsResting"):
        out += ["", "Chest radial step per frame on Resting recordings (radar's own 2 kHz displacement), mm; the A121 phase method follows λ/4 = 1.239 mm per frame (0.991 mm with RADIAL_SPEED_MARGIN 0.8):", "",
                "| frame rate, Hz | recordings | p99 (median over recordings) | p99 (worst recording) | p99.9 (worst) | max (worst) | share above 0.991 mm (median / worst) |", "|---|---|---|---|---|---|---|"]
        for L, g in s["frameStepsResting"].items():
            out.append(f"| {L} | {g['recordings']} | {1e3 * g['p99Median']:.3f} | {1e3 * g['p99Max']:.3f} | {1e3 * g['p999Max']:.3f} | {1e3 * g['max']:.3f} | {g['aboveLimitMedian']:.5f} / {g['aboveLimitMax']:.5f} |")
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------- the pre-registered held-out test

# docs/results/vitals_real_preregistration.md, fixed before the held-out run.
CONFIRM_CURRENT = "product"
CONFIRM_CANDIDATE = "x_count"
CONFIRM_PRIMARY = "ref_zc"
CONFIRM_GUARD = "ref_tfm"
CONFIRM_GUARD_MARGIN = 0.10
CONFIRM_BOOT = 10_000
CONFIRM_SEED = 20261114
CONFIRM_REFS = ("ref_zc", "ref_prod", "ref_nkm", "ref_psd", "ref_tfm")


def paired(rows, a, b, ref, where):
    """(subject, a, b, reference) where all three are finite and above zero."""
    out = []
    for r in rows:
        if not where(r):
            continue
        v = (r.get(a), r.get(b), r.get(ref))
        if any(x is None or not np.isfinite(x) or x <= 0 for x in v):
            continue
        out.append((r["subject"], *v))
    return out


def _mae(e):
    return float(np.mean(np.abs(e)))


def _width(e):
    return float(2 * 1.96 * np.std(e, ddof=1)) if len(e) > 1 else float("nan")


def boot_indices(n_subjects, boot=CONFIRM_BOOT, seed=CONFIRM_SEED):
    """The subject-cluster resamples: boot draws of n_subjects subjects with replacement."""
    rng = np.random.default_rng(seed)
    return rng.integers(0, n_subjects, size=(boot, n_subjects))


def paired_stats(trip, draws):
    """Point estimates and percentile 95 % intervals over the subject-cluster
    draws of: each method's MAE, bias and LoA width, and the candidate minus
    the current (b - a) for MAE and LoA width; per subject, bias and MAE."""
    subjects = sorted({t[0] for t in trip})
    by = {s: np.array([t[1:] for t in trip if t[0] == s], dtype=float) for s in subjects}

    def stats(arr):
        ea, eb = arr[:, 0] - arr[:, 2], arr[:, 1] - arr[:, 2]
        return {"maeA": _mae(ea), "maeB": _mae(eb), "biasA": float(ea.mean()), "biasB": float(eb.mean()),
                "widthA": _width(ea), "widthB": _width(eb), "dMae": _mae(eb) - _mae(ea), "dWidth": _width(eb) - _width(ea)}

    point = stats(np.concatenate([by[s] for s in subjects]))
    boots = [stats(np.concatenate([by[subjects[k]] for k in d])) for d in draws] if len(subjects) else []
    ci = {k: [float(np.percentile([b[k] for b in boots], 2.5)), float(np.percentile([b[k] for b in boots], 97.5))] for k in point} if boots else {}
    per = {s: {"n": int(len(by[s])), "biasA": float((by[s][:, 0] - by[s][:, 2]).mean()), "biasB": float((by[s][:, 1] - by[s][:, 2]).mean()),
               "maeA": _mae(by[s][:, 0] - by[s][:, 2]), "maeB": _mae(by[s][:, 1] - by[s][:, 2])} for s in subjects}
    mean_over_subjects = {k: float(np.mean([p[k] for p in per.values()])) for k in ("biasA", "biasB", "maeA", "maeB")} if per else {}
    return {"n": len(trip), "subjects": len(subjects), "point": point, "ci95": ci, "perSubject": per, "meanOverSubjects": mean_over_subjects}


def confirm_verdict(primary, guard):
    r1 = bool(primary["point"]["dMae"] < 0 and primary["ci95"] and primary["ci95"]["dMae"][1] < 0)
    r2 = bool(primary["point"]["dWidth"] <= 0)
    r3 = bool(guard["n"] > 0 and guard["point"]["dMae"] <= CONFIRM_GUARD_MARGIN)
    return {"rule1_dMaeBelow0WithCi": r1, "rule2_widthNotLarger": r2, "rule3_guardWithin0.10": r3, "supported": r1 and r2 and r3}


def cmd_confirm(a):
    split = json.load(open(a.split))
    held = set(split["heldOut"])
    rows = [json.loads(l) for l in open(a.windows)]
    if not rows or any(r["subject"] not in held for r in rows):
        raise SystemExit("confirm takes the held-out subjects' windows only")
    extras = {}
    for spec in a.extra:
        name, path = spec.split("=", 1)
        extras[name] = {"path": path, "sha256": hashlib_sha256(path), "windowsMatched": merge_extra(rows, name, path)}
    if CONFIRM_CANDIDATE not in {"x_" + n for n in extras}:
        raise SystemExit(f"the candidate {CONFIRM_CANDIDATE} is required (--extra count=...)")
    rest = lambda r: r["scenario"] == "Resting"
    subjects = sorted({r["subject"] for r in rows if rest(r)})
    draws_all = boot_indices(len(subjects))
    out = {"candidateCode": a.candidate_code, "rule": {"current": CONFIRM_CURRENT, "candidate": CONFIRM_CANDIDATE, "primary": CONFIRM_PRIMARY, "guard": CONFIRM_GUARD,
                    "guardMargin": CONFIRM_GUARD_MARGIN, "boot": CONFIRM_BOOT, "seed": CONFIRM_SEED, "numpy": np.__version__},
           "tool": {"path": str(Path(__file__).resolve()), "sha256": SELF_SHA256}, "windowsFile": {"path": a.windows, "sha256": hashlib_sha256(a.windows)}, "extras": extras, "subjects": subjects, "byReference": {}}
    for ref in CONFIRM_REFS:
        trip = paired(rows, CONFIRM_CURRENT, CONFIRM_CANDIDATE, ref, rest)
        subs = sorted({t[0] for t in trip})
        # Resample the subjects this reference has (ref_tfm lacks some), with the registered seed.
        draws = draws_all if subs == subjects else boot_indices(len(subs))
        st = paired_stats(trip, draws)
        st["windowsDropped"] = sum(1 for r in rows if rest(r)) - st["n"]
        out["byReference"][ref] = st
    out["verdict"] = confirm_verdict(out["byReference"][CONFIRM_PRIMARY], out["byReference"][CONFIRM_GUARD])
    Path(a.out).mkdir(parents=True, exist_ok=True)
    with open(Path(a.out) / "confirm.json", "w") as f:
        f.write(dumps(out, indent=1))
    p = out["byReference"][CONFIRM_PRIMARY]
    print(dumps({"verdict": out["verdict"], "primary": {"n": p["n"], "subjects": p["subjects"], "point": p["point"], "ci95dMae": p["ci95"].get("dMae")}}, indent=1))
    return 0


def hashlib_sha256(path):
    import hashlib

    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


# This file as it was when the run started (read at import): an output names
# the code that ran, even if the file is edited during a long run.
SELF_SHA256 = hashlib_sha256(__file__)


# ---------------------------------------------------------------- two runs of records, compared

def records_by_window(path, scenario=None):
    out = {}
    for line in open(path):
        r = json.loads(line)
        if scenario is None or r["recording"].endswith("_" + scenario):
            out[(r["recording"], round(r["t"], 3))] = r
    return out


def compare_records(a, b, tol=1e-9):
    """Windows only in one file, and windows whose rateBpm or quality differ by more than tol."""
    keys_a, keys_b = set(a), set(b)
    common = sorted(keys_a & keys_b)
    rate = [abs(a[k]["rateBpm"] - b[k]["rateBpm"]) for k in common]
    qual = [abs(a[k]["quality"] - b[k]["quality"]) for k in common]
    return {"onlyA": len(keys_a - keys_b), "onlyB": len(keys_b - keys_a), "common": len(common),
            "rateDiffers": sum(d > tol for d in rate), "maxRateDiff": max(rate, default=0.0),
            "qualityDiffers": sum(d > tol for d in qual), "maxQualityDiff": max(qual, default=0.0)}


def no_value(v):
    return v is None or (isinstance(v, float) and not math.isfinite(v))


def compare_windows(a, b, tol=1e-9):
    """Two windows files, every field of every window: windows only in one
    file, and fields whose values differ (a number by more than tol; a field
    present in one only). A field one file wrote as NaN and the other as null
    is no value in both: not a difference, counted as nanVsNull."""
    keys_a, keys_b = set(a), set(b)
    common = sorted(keys_a & keys_b)
    fields = differ = nan_null = 0
    examples = []
    for k in common:
        for f in sorted(set(a[k]) | set(b[k])):
            fields += 1
            va, vb = a[k].get(f, "<absent>"), b[k].get(f, "<absent>")
            if no_value(va) and no_value(vb):
                nan_null += (va is None) != (vb is None)
                continue
            numbers = all(isinstance(v, (int, float)) and not isinstance(v, bool) and not no_value(v) for v in (va, vb))
            if not (abs(va - vb) <= tol if numbers else va == vb):
                differ += 1
                if len(examples) < 5:
                    examples.append({"window": list(k), "field": f, "a": va, "b": vb})
    return {"onlyA": len(keys_a - keys_b), "onlyB": len(keys_b - keys_a), "common": len(common), "fields": fields,
            "differ": differ, "nanVsNull": nan_null, "examples": examples}


def cmd_same(a):
    if a.windows:
        r = compare_windows(records_by_window(a.a, a.scenario), records_by_window(a.b, a.scenario), a.tol)
        print(dumps(r))
        return 0 if r["onlyA"] == r["onlyB"] == r["differ"] == 0 else 1
    r = compare_records(records_by_window(a.a, a.scenario), records_by_window(a.b, a.scenario), a.tol)
    print(dumps(r))
    return 0 if r["onlyA"] == r["onlyB"] == r["rateDiffers"] == 0 else 1


# ---------------------------------------------------------------- the lab's MAT reader against SciPy's

def scipy_var_digests(path):
    """sha256 of every real numeric array SciPy reads, as float64 little-endian, column-major."""
    import hashlib

    m = scipy.io.loadmat(str(path), squeeze_me=False)
    out = {}
    for k, v in m.items():
        if k.startswith("__") or not isinstance(v, np.ndarray) or v.dtype.kind not in "biuf":
            continue
        b = np.asarray(v, dtype="<f8").ravel(order="F").tobytes()
        out[k] = {"n": int(v.size), "sha256": hashlib.sha256(b).hexdigest()}
    return out


def matcheck_one(rust_json, scipy_digests):
    """Every array the lab reads must equal SciPy's, bit for bit."""
    bad = []
    for k, d in rust_json["variables"].items():
        s = scipy_digests.get(k)
        if s is None or s["n"] != d["n"] or s["sha256"] != d["sha256"]:
            bad.append(k)
    return bad


def cmd_matcheck(a):
    import subprocess

    fails = 0
    for mat in a.mats:
        r = json.loads(subprocess.run([a.rust_bin, "--var-digests", mat], check=True, capture_output=True, text=True).stdout)
        bad = matcheck_one(r, scipy_var_digests(mat))
        fails += bool(bad)
        print(f"{'OK  ' if not bad else 'DIFF'} {mat}: {len(r['variables'])} arrays, notes {r['notes']}" + (f", differ: {bad}" if bad else ""))
    return 1 if fails else 0


# ---------------------------------------------------------------- self-test

def synthetic_iq(rate_bpm, seconds, fs=2000.0, amp_m=0.004, gain=(1.0, 0.6), phase_err=0.4, offset=(0.8, -0.5), seed=1):
    rng = np.random.default_rng(seed)
    t = np.arange(int(seconds * fs)) / fs
    d = 0.5 * amp_m * (1 - np.cos(2 * math.pi * rate_bpm / 60 * t))
    ph = 4 * math.pi * d / (C / CW_CARRIER_HZ)
    i = offset[0] + gain[0] * np.cos(ph) + 1e-4 * rng.standard_normal(len(t))
    q = offset[1] + gain[1] * np.sin(ph + phase_err) + 1e-4 * rng.standard_normal(len(t))
    return t, d, i, q


def check():
    fs = 2000.0
    # Ellipse demodulation recovers the displacement of an imbalanced, offset IQ arc.
    t, d, i, q = synthetic_iq(14.0, 120.0)
    x, diag = ellipse_displacement(i, q, fs)
    x = x - x.mean()
    dd = d - d.mean()
    assert abs(abs(np.corrcoef(x, dd)[0, 1]) - 1) < 1e-4, np.corrcoef(x, dd)
    assert len(diag) == 4 and diag[0]["axis_ratio"] < 0.9
    # Each rate method on a clean 14 /min displacement at 20 Hz.
    x20 = decimate_mean(x)
    y = mimic_series(x20)
    a, b = window_slice(60.0, 20.0)
    assert (a, b) == (800, 1200)
    assert abs(psd_peak_bpm(y[a:b], FS_PRODUCT, 6, 60, 4096) - 14.0) < 0.3
    m = michler_filter(x20, FS_PRODUCT)
    for f in (lambda w: psd_peak_bpm(w, FS_PRODUCT, 3, 30, 4096), lambda w: acf_bpm(w, FS_PRODUCT), lambda w: zc_bpm(w, FS_PRODUCT)):
        assert abs(f(m[a:b]) - 14.0) < 0.5, f(m[a:b])
    bt = nk_breath_times(x20, FS_PRODUCT)
    assert abs(count_rate(bt, 40.0, 60.0) - 14.0) < 0.5, count_rate(bt, 40.0, 60.0)
    assert count_rate(np.array([1.0, 5.0, 9.0]), 0, 10) == 15.0 and count_rate(np.array([1.0]), 0, 10) == 0.0
    # Frame-to-frame steps: a 1 mm/s ramp moves 50 µm per 20 Hz frame.
    st = frame_steps(np.arange(20000) / 2000.0 * 1e-3, 2000.0)
    assert abs(st["20"]["p99"] - 50e-6) < 1e-12 and abs(st["80"]["max"] - 12.5e-6) < 1e-12, st
    # Labels from the intervention button.
    sig = np.full(2000 * 100, 3.45)
    sig[2000 * 10 : 2000 * 11] = 0.0
    sig[2000 * 31 : 2000 * 32] = 0.0
    pr = pressed_intervals(sig, 2000.0)
    assert [(round(a_), round(b_)) for a_, b_ in pr] == [(10, 11), (31, 32)], pr
    assert label("Valsalva", pr, 0, 20) == "manoeuvre" and label("Valsalva", pr, 40, 60) == "breathing"
    assert label("Apnea", pr, 0, 20) == "hold" and label("Apnea", pr, 12, 30) == "breathing"
    assert label("TiltUp", pr, 33, 53) == "upright" and label("TiltUp", pr, 20, 40) == "tilting"
    assert label("TiltDown", pr, 40, 60) == "flat" and label("Resting", [], 0, 20) == "rest"
    # Agreement as vigil_vitals_lab::bland_altman.
    g = agreement([2.0, 3.0, 4.0], [1.0, 2.0, 3.0])
    assert abs(g["bias"] - 1.0) < 1e-12 and g["sd"] == 0.0 and g["mae"] == 1.0
    k = error_kinds([6.1, 7.0, 20.0], [12.0, 7.0, 10.0])
    assert k["atBandFloor"] == 1 / 3 and k["nearHalf"] == 1 / 3 and k["nearDouble"] == 1 / 3
    # The summary and its tables on synthetic windows: every key the report reads exists.
    import tempfile

    rng = np.random.default_rng(3)
    rows = []
    for subj in ("GDN0002", "GDN0003"):
        for sc, lb in (("Resting", "rest"), ("Apnea", "hold")):
            for j in range(12):
                ref = 10.0 + j % 5
                row = {"recording": f"{subj}_1_{sc}", "subject": subj, "scenario": sc, "t": 25.0 + 10 * j, "label": lb,
                       "product": ref + rng.normal(0, 0.5), "quality": 3.0, "ref_prod": ref + 0.2, "ref_psd": ref, "ref_nk": ref, "ref_nkm": ref, "ref_zc": ref - 0.1, "ref_tfm": ref}
                for m in ("mimic_prod", "mimic_ell", "mimic_prod_lo3", "mimic_ell_lo3", "fft_ell", "acf_ell", "zc_ell", "zc_prod", "nk_ell", "nk_prod", "fft_prod"):
                    row[m] = ref + rng.normal(0, 0.3)
                for L in ("_w30", "_w60"):
                    for m in ("mimic_prod", "mimic_ell", "fft_ell", "nk_ell", "zc_ell", "acf_ell", "ref_nk", "ref_nkm", "ref_zc", "ref_tfm"):
                        row[m + L] = ref
                rows.append(row)
    # A method with no value for a window (as zc_bpm gives with fewer than three crossings).
    rows[0]["zc_prod"], rows[1]["acf_ell"] = float("nan"), float("inf")
    with tempfile.TemporaryDirectory() as d:
        wpath = Path(d) / "windows.jsonl"
        wpath.write_text("".join(dumps(r) + "\n" for r in rows))
        # The tool never emits NaN: what it writes is strict JSON, and no value is null.
        def refuse(token):
            raise AssertionError(f"non-JSON token {token} in the windows file")

        strict = [json.loads(line, parse_constant=refuse) for line in wpath.read_text().splitlines()]
        assert strict[0]["zc_prod"] is None and strict[1]["acf_ell"] is None and strict[0]["ref_zc"] == rows[0]["ref_zc"]
        xpath = Path(d) / "extra.jsonl"
        xpath.write_text("".join(dumps({"recording": r["recording"], "t": r["t"], "rateBpm": r["ref_zc"]}) + "\n" for r in rows[:30]))
        cmd_summary(argparse.Namespace(windows=str(wpath), out=d, extra=[f"same={xpath}"]))
        s = json.load(open(Path(d) / "summary.json"))
    assert s["windows"] == 48 and s["subjects"] == ["GDN0002", "GDN0003"], s["subjects"]
    assert s["resting"]["product"]["ref_nk"]["n"] == 24 and s["byLabel"]["Apnea/hold"]["windows"] == 24
    assert s["extras"]["same"]["windowsMatched"] == 30 and s["resting"]["x_same"]["ref_zc"]["mae"] == 0.0, s["extras"]
    md = report(s)
    assert "| GDN0003 |" in md and "Apnea/hold" in md and "Mimic fidelity" in md, md[:400]
    # The held-out test: a candidate clearly better on every subject is supported;
    # a worse one fails rule 1; one better only against the primary fails the guard.
    rng = np.random.default_rng(5)
    trip_good, trip_bad = [], []
    for s in range(6):
        for j in range(30):
            ref = 12.0 + rng.normal(0, 2)
            cur, cand = ref + rng.normal(0, 2.0), ref + rng.normal(0, 0.5)
            trip_good.append((f"S{s}", cur, cand, ref))
            trip_bad.append((f"S{s}", cand, cur, ref))
    draws = boot_indices(6, boot=500)
    good, bad = paired_stats(trip_good, draws), paired_stats(trip_bad, draws)
    assert good["point"]["dMae"] < 0 and good["ci95"]["dMae"][1] < 0 and good["point"]["dWidth"] < 0, good["point"]
    assert confirm_verdict(good, good)["supported"] and not confirm_verdict(bad, good)["supported"]
    assert not confirm_verdict(good, bad)["supported"] and confirm_verdict(good, bad)["rule1_dMaeBelow0WithCi"]
    assert paired([{"subject": "S", "scenario": "Resting", "a": 1.0, "b": float("nan"), "r": 2.0}], "a", "b", "r", lambda r: True) == []
    assert boot_indices(15).shape == (CONFIRM_BOOT, 15) and (boot_indices(15) == boot_indices(15)).all()
    # Two runs' records compared window by window.
    ra = {("R_1_Resting", 25.0): {"rateBpm": 10.0, "quality": 3.0}, ("R_1_Resting", 35.0): {"rateBpm": 11.0, "quality": 3.0}}
    rb = {("R_1_Resting", 25.0): {"rateBpm": 10.0, "quality": 2.0}, ("R_1_Resting", 45.0): {"rateBpm": 11.0, "quality": 3.0}}
    cr = compare_records(ra, rb)
    assert (cr["onlyA"], cr["onlyB"], cr["common"], cr["rateDiffers"], cr["qualityDiffers"]) == (1, 1, 1, 0, 1), cr
    # Strict JSON out: non-finite numbers are null, NumPy values plain; json itself refuses a NaN left over.
    assert dumps({"a": float("nan"), "b": [np.float64("inf"), 1.5], "c": np.int64(3), "d": np.bool_(True), "e": np.array([0.5, np.nan])}) == \
        '{"a": null, "b": [null, 1.5], "c": 3, "d": true, "e": [0.5, null]}'
    try:
        json.dumps(float("nan"), allow_nan=False)
        raise AssertionError("json wrote NaN with allow_nan=False")
    except ValueError:
        pass
    # Two windows files compared field by field: NaN in one and null in the other is no value in both.
    wa = {("R_1_Resting", 25.0): {"product": 10.0, "zc_prod": float("nan"), "ref_zc": 9.5}, ("R_1_Resting", 35.0): {"product": 11.0, "ref_zc": 10.0}}
    wb = {("R_1_Resting", 25.0): {"product": 10.0, "zc_prod": None, "ref_zc": 9.5}, ("R_1_Resting", 35.0): {"product": 11.0, "ref_zc": 10.5}}
    cw = compare_windows(wa, wb)
    assert (cw["common"], cw["fields"], cw["differ"], cw["nanVsNull"]) == (2, 5, 1, 1) and cw["examples"][0]["field"] == "ref_zc", cw
    assert compare_windows(wa, {k: dict(v) for k, v in wa.items()})["differ"] == 0
    # An adapter's paired statistics and table: the same windows for both methods, a window without a reference left out.
    arows = [{"subject": f"P{k % 4}", "product": 12.0 + (k % 3), "x_count": 12.0 + 0.5 * (k % 3), "ref": 12.0} for k in range(40)] + [{"subject": "P0", "product": 9.0, "x_count": 9.0, "ref": None}]
    ast = adapter_stats(arows, "ref")
    assert ast["n"] == 40 and ast["subjects"] == 4 and ast["point"]["maeB"] < ast["point"]["maeA"] and ast["agreementA"]["n"] == 40, ast["point"]
    tab = adapter_table(("group",), [(("all",), ast), (("none",), adapter_stats([], "ref"))])
    assert len(tab) == 3 and tab[2].startswith("| all | 4 | 40 | ") and tab[0].count("|") == tab[2].count("|"), tab
    # The MAT cross-check flags a missing or different array.
    rust = {"variables": {"radar_i": {"n": 3, "sha256": "aa"}, "tfm_z0": {"n": 2, "sha256": "bb"}}, "notes": []}
    assert matcheck_one(rust, {"radar_i": {"n": 3, "sha256": "aa"}, "tfm_z0": {"n": 2, "sha256": "bb"}}) == []
    assert matcheck_one(rust, {"radar_i": {"n": 3, "sha256": "ab"}}) == ["radar_i", "tfm_z0"]
    print("check: OK")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    sub = ap.add_subparsers(dest="cmd")
    w = sub.add_parser("windows")
    w.add_argument("--data", required=True)
    w.add_argument("--records", required=True)
    w.add_argument("--displacement", required=True)
    w.add_argument("--split", required=True)
    w.add_argument("--subjects", choices=["development", "heldout", "all"], required=True)
    w.add_argument("--out", required=True)
    w.add_argument("--workers", type=int, default=8)
    s = sub.add_parser("summary")
    s.add_argument("--windows", required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--fits", help="ellipse_fits.jsonl of the same run (fit diagnostics and frame steps)")
    s.add_argument("--extra", action="append", help="NAME=records_real.jsonl of another estimator on the same windows (method x_NAME)")
    rp = sub.add_parser("report")
    rp.add_argument("--summary", required=True)
    cf = sub.add_parser("confirm", help="the pre-registered held-out test (docs/results/vitals_real_preregistration.md sections 6-8)")
    cf.add_argument("--windows", required=True, help="windows.jsonl of the held-out subjects")
    cf.add_argument("--extra", action="append", required=True, help="NAME=records_real.jsonl; the candidate is x_count")
    cf.add_argument("--split", required=True)
    cf.add_argument("--out", required=True)
    cf.add_argument("--candidate-code", required=True, help="what code produced the candidate's records (frozen patch or commit, and its sha256)")
    sm = sub.add_parser("same", help="are two estimators' records the same estimates on the same windows?")
    sm.add_argument("a")
    sm.add_argument("b")
    sm.add_argument("--tol", type=float, default=1e-9)
    sm.add_argument("--scenario", help="only this scenario's recordings (e.g. Resting)")
    sm.add_argument("--windows", action="store_true", help="a and b are windows files: compare every field of every window")
    mc = sub.add_parser("matcheck", help="compare the lab's MAT reader with SciPy's on the same files")
    mc.add_argument("--rust-bin", required=True, help="vigil_breathing_real (its --var-digests mode)")
    mc.add_argument("mats", nargs="+")
    a = ap.parse_args()
    if a.cmd == "report":
        sys.stdout.write(report(json.load(open(a.summary))))
        return 0
    if a.cmd == "confirm":
        return cmd_confirm(a)
    if a.cmd == "same":
        return cmd_same(a)
    if a.cmd == "matcheck":
        return cmd_matcheck(a)
    if a.check:
        return check()
    if a.cmd == "windows":
        return cmd_windows(a)
    if a.cmd == "summary":
        return cmd_summary(a)
    ap.print_help()
    return 2


if __name__ == "__main__":
    sys.exit(main())
