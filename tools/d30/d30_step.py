#!/usr/bin/env python3
"""D-30's data step (code/target-d30/out/decision/D30-data-step-rule.txt): the runs, the scores,
the tables and the bars, all from one place.

  d30_step.py jobs full|replay NIGHT CONFIG [--tag TAG] [--save]
      vigil_reperceive argument lines, one per apartment (NIGHT: phasec, home, wing-r19b,
      wing-s20011, wing-s30011, or probes: s20011's 18 probe windows, replay only). full renders;
      --save keeps the network outputs (ds2/net); replay feeds the saved or cached outputs.
      Product configurations write to ds2/runs/TAG (TAG defaults to CONFIG), centroid ones to
      ds2/ca/reperceive/CONFIG (what the table command reads).
  d30_step.py score TAG --bin ROBOT_STREAM
      vigil_robot_stream on ds2/runs/TAG: per night, the decisions at real sit-ups (--at-bed-edge),
      every 1 s (--every 1 --settle 10) and the walker track by true place; each probe window's
      decisions (--walker-offset); the frames with no walker estimate. To ds2/runs/TAG/score.
  d30_step.py table NAME CENTROID --bin ROBOT_STREAM [--gate MIN_CELLS GAP_PX] [--fit-only]
      D30-H1 section 1's TABLE command (--place-bounds --correct parking bedside), fit on
      wing-r19b and home, same scenes wing-s20011 and wing-s30011, no held-out night, run from
      ds2 with relative paths, writing ds2/ca-fit-NAME/walker_place_bounds.json; then the same
      command once per same-scene night (its coverage alone, written to ds2/tables/NAME_NIGHT.json).
      --fit-only: the fit nights alone (no same-scene night), the rows only.
  d30_step.py bars BASE CAND [--table NAME]
      The rule's bars R1-R4 for CAND against BASE (each night on its own; R4 from the per-night
      tables of NAME), and the decision tables per apartment. R5 is perc_diff.py's.
  d30_step.py manifest TAG
      ds2/runs/TAG/MANIFEST.txt: the sha256 of every perception file of the run.
  score, bars and manifest take --cite TEXT: every file they write (and bars' output) starts
  with "# TEXT" (D-30's ruling 1: B's outputs cite the ruling's sha256).
  d30_step.py --self-test

D-30's rule 2 (D30-data-step-rule-2.txt, sha256 423613b9..., read under its readings
D30-rule-2-readings.txt, sha256 16bcf11c...) adds:
  --ds DIR (any command): the data step's folder, ds2 by default. Rule 2's is ds4. It has the same
      layout: ca/NIGHT linked to the approved folders, net linked to ds2/net, tree the checkout at
      the commit the binaries are built at.
  the configurations K2 (K2's table, `--place-rows-at-rest`) and K1 (the deployed table,
      `--place-rows-at-rest`), both with the join, the gate and the seated hold off;
  table ... [--standing-row] [--rows-at-rest] [--rows-as TABLE]
      --standing-row: K2's table, with the standing point's row, fitted with `--correct parking
      bedside standing` (readings K2.3). --rows-at-rest: the TABLE command's `--place-rows-at-rest`,
      every coverage counted per row the room node gives under K1 (readings K2.4). --rows-as: stop
      unless the fitted rows (name, at, correctionM, boundM, fitFrames, fitP99M) are TABLE's (K1's
      count is of the deployed table's rows).
  score TAG --bin ROBOT_STREAM also writes NIGHT_inbed.txt per scored night: aid_diag.py inbed on
      the every-1-s decisions (rule 2's R3), at night by each apartment's commissioned night window
      in the tree's home file (ds/tree/code/crates/vigil-world/demo_home.json; the ruling
      D30-rule-2-data-step-ruling.txt, sha256 a89e1714..., point 1).
  bars BASE CAND --rule 2 [--table NAME]: R3 is rule 2's (every 1 s, the decisions where her true
      state is in bed at night, from NIGHT_inbed.txt). Rule 1's R3 (every 1 s, all decisions) is
      reported with no bar.
  d30_step.py r5 BASE CAND [--cite TEXT] [--out FILE]: rule 2's R5 on the phase C night, aid_diag.py
      r5 on the 8 apartments, to ds/runs/CAND/score/R5-BASE.txt (or FILE); exit 0 when it passes.
      It names the files it compares relative to ROOT.
  d30_step.py jobfile OUT --bin REPERCEIVE MODE:NIGHT:CONFIG[:TAG] ...: the job lines of each spec
      (`jobs`), each behind the binary, written to OUT; prints OUT's sha256 and line count.
  d30_step.py rows TABLE ...: each row's name, at, correction, bound, fit frames and fit p99 (the
      result note's fit frame counts, readings K2.2).

ROOT is the root of the checkout whose code/target-d30 holds the data step's folders: $VIGIL_ROOT
if set, else the working folder. Rule 2's runs used a copy that named ROOT by its absolute path
(c9060f55...); this one takes it from the environment, and R5's report names its files relative to
ROOT. The other outputs are the same.
"""
import glob
import json
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.environ.get("VIGIL_ROOT") or os.getcwd())
D30 = f"{ROOT}/code/target-d30"
DS = f"{D30}/ds2"
APTS = range(1, 9)
# The nights: ds2/ca/NIGHT is a symlink to the approved, read-only folder.
NIGHTS = ["phasec", "home", "wing-r19b", "wing-s20011", "wing-s30011"]
SCORED = ["wing-s20011", "wing-s30011", "phasec"]  # the nights the bars hold on
FIT = ["wing-r19b", "home"]
SAME = ["wing-s20011", "wing-s30011"]
# s20011's 18 probe windows (ROBOT_SENSORS.md, D-30's dev rows; out/probes/jobs-dev-probes2.txt).
BED = [("bed+0.3", 0.299, -0.027), ("bed+0.6", 0.598, -0.054), ("bed+1.0", 0.996, -0.091)]
PARK = [("park+0.3", -0.270, 0.131), ("park+0.6", -0.540, 0.262), ("park+1.0", -0.900, 0.436)]
PROBES = [(apt, f, t, lab, dx, dy) for apt, f, t, moves in [(4, 80, 130, BED), (6, 280, 330, BED), (2, 100, 150, BED), (8, 100, 150, BED), (3, 190, 240, PARK), (1, 40, 90, PARK)] for lab, dx, dy in moves]
GROUPS = [m[0] for m in BED + PARK]
# Every simulated room node's commissioned care plan (vigil-world demo_home.json), in the tree.
HOME_FILE = "tree/code/crates/vigil-world/demo_home.json"


def configs(ds):
    return {
        "base": ["--place-bounds", f"{ds}/tree/perception/walker_place_bounds.json"],
        "A": ["--place-bounds", f"{ds}/ca-fit-A/walker_place_bounds.json", "--hold-seated", "0.2", "--join-by-fit"],
        "B": ["--place-bounds", f"{ds}/ca-fit-B/walker_place_bounds.json", "--join-by-fit"],
        "centroid0": ["--walker-estimator", "centroid"],
        "centroidJ": ["--walker-estimator", "centroid", "--join-by-fit"],
        "centroidJA": ["--walker-estimator", "centroid", "--join-by-fit", "--hold-seated", "0.2"],
        # Rule 2: the join, the gate and the seated hold off, as deployed.
        "K2": ["--place-bounds", f"{ds}/ca-fit-K2/walker_place_bounds.json", "--place-rows-at-rest"],
        "K1": ["--place-bounds", f"{ds}/tree/perception/walker_place_bounds.json", "--place-rows-at-rest"],
    }


def rec_path(ds, night, apt):
    return f"{ds}/ca/{night}/wing_night_apt-{apt}.json"


def netout(ds, night, apt):
    if night in SAME:
        return f"{os.path.dirname(ds)}/out/cache/{night}_apt-{apt}.netout"
    return f"{ds}/net/{night}_apt-{apt}.netout"


def out_dir(ds, config, tag):
    return f"{ds}/ca/reperceive/{tag or config}" if config.startswith("centroid") else f"{ds}/runs/{tag or config}"


def jobs(ds, mode, night, config, tag=None, save=False):
    cfg = configs(ds)
    if config not in cfg or mode not in ("full", "replay") or night not in NIGHTS + ["probes"]:
        raise SystemExit(f"d30_step jobs: {mode} {night} {config}: unknown")
    model = f"{ds}/tree/perception/models/vigilnet_int8.onnx"
    od = out_dir(ds, config, tag)
    lines = []
    if night == "probes":
        if mode != "replay":
            raise SystemExit("d30_step jobs: the probes are replayed from their saved outputs")
        for apt, f, t, lab, _, _ in PROBES:
            name = f"s20011_apt-{apt}_{lab}"
            lines.append(["--recording", rec_path(ds, "wing-s20011", apt), "--from", str(f), "--to", str(t), "--out", f"{od}/probes/{name}.json",
                          "--outputs", f"{os.path.dirname(ds)}/out/probes/{name}.netout", "--model", model] + cfg[config])
        return lines
    for apt in APTS:
        a = ["--recording", rec_path(ds, night, apt), "--out", f"{od}/{night}_apt-{apt}.json", "--model", model] + cfg[config]
        if mode == "replay":
            a += ["--outputs", netout(ds, night, apt)]
        elif save:
            a += ["--save-outputs", netout(ds, night, apt)]
        lines.append(a)
    return lines


# `--cite TEXT` (score, bars, manifest): every file the step writes starts with "# TEXT".
CITE = None


def head():
    return f"# {CITE}\n" if CITE else ""


def run(cmd, out, cwd=None):
    with open(out, "w") as f:
        f.write(head())
        f.flush()
        r = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, cwd=cwd)
    if r.returncode != 0:
        raise SystemExit(f"d30_step: {' '.join(cmd[:3])} ... exit {r.returncode} (see {out})")


def no_walker(perc):
    """(frames, frames with no walker estimate) of a perception file."""
    with open(perc) as f:
        fr = json.load(f)["frames"]
    return len(fr), sum(1 for x in fr if not x.get("walker") or x["walker"].get("position") is None)


def score(ds, tag, rs):
    d = f"{ds}/runs/{tag}"
    os.makedirs(f"{d}/score", exist_ok=True)
    nw = []
    for night in SCORED:
        pairs = []
        for apt in APTS:
            p = f"{d}/{night}_apt-{apt}.json"
            if os.path.exists(p):
                pairs += [rec_path(ds, night, apt), p]
                nw.append(f"{night} apt-{apt}: " + "{} frames, {} with no walker estimate".format(*no_walker(p)))
        if not pairs:
            continue
        run([rs, "--aid-decisions", "--at-bed-edge"] + pairs, f"{d}/score/{night}_edge.txt")
        run([rs, "--aid-decisions", "--every", "1", "--settle", "10"] + pairs, f"{d}/score/{night}_dec.txt")
        run([rs, "--walker-track", "--by-place"] + pairs, f"{d}/score/{night}_track.txt")
        # Rule 2's R3: the every-1-s decisions where her true state is in bed at night.
        # "At night" is each apartment's commissioned night window, from the tree's home file (the
        # ruling a89e1714, point 1: the decision log records none).
        if not os.path.exists(f"{ds}/{HOME_FILE}"):
            raise SystemExit(f"d30_step score: no {ds}/{HOME_FILE}")
        inbed = [sys.executable, "-I", f"{os.path.dirname(os.path.abspath(__file__))}/aid_diag.py", "inbed", "--dec", f"{d}/score/{night}_dec.txt",
                 "--home", f"{ds}/{HOME_FILE}"]
        for k in range(0, len(pairs), 2):
            inbed += ["--pair", pairs[k + 1], pairs[k]]
        run(inbed, f"{d}/score/{night}_inbed.txt")
    lines = []
    for apt, _, _, lab, dx, dy in PROBES:
        p = f"{d}/probes/s20011_apt-{apt}_{lab}.json"
        if not os.path.exists(p):
            continue
        tmp = f"{d}/score/probe_s20011_apt-{apt}_{lab}.txt"
        run([rs, "--aid-decisions", "--every", "1", "--settle", "10", "--walker-offset", str(dx), str(dy), rec_path(ds, "wing-s20011", apt), p], tmp)
        with open(tmp) as f:
            pooled = [x for x in f.read().splitlines() if x.startswith("pooled:")]
        lines.append(f"s20011_apt-{apt}_{lab} {pooled[0]}")
        nw.append(f"probe s20011_apt-{apt}_{lab}: " + "{} frames, {} with no walker estimate".format(*no_walker(p)))
    if lines:
        with open(f"{d}/score/probes.txt", "w") as f:
            f.write(head() + "\n".join(lines) + "\n")
    with open(f"{d}/score/no_walker.txt", "w") as f:
        f.write(head() + "\n".join(nw) + "\n")
    print(f"scored {d}")


def manifest(ds, tag):
    """ds2/runs/TAG/MANIFEST.txt: the sha256 of every perception file of the run (they have no header
    of their own to cite a ruling in), headed by the --cite line."""
    import hashlib
    d = f"{ds}/runs/{tag}"
    files = sorted(glob.glob(f"{d}/*.json") + glob.glob(f"{d}/probes/*.json"))
    out = []
    for p in files:
        with open(p, "rb") as f:
            out.append(f"{hashlib.sha256(f.read()).hexdigest()}  {os.path.relpath(p, d)}")
    with open(f"{d}/MANIFEST.txt", "w") as f:
        f.write(head() + "\n".join(out) + "\n")
    print(f"wrote {d}/MANIFEST.txt ({len(out)} files)")


def table_args(centroid, gate, same, write, standing=False, rest=False):
    """Rule 1's form when neither `standing` nor `rest`; rule 2's adds `--standing-row` (with
    `--correct ... standing`, readings K2.3) and `--place-rows-at-rest` (readings K2.4)."""
    a = (["--place-bounds"] + (["--standing-row"] if standing else []) + (["--place-rows-at-rest"] if rest else [])
         + ["--correct", "parking", "bedside"] + (["standing"] if standing else []) + (["--gate"] + list(gate) if gate else []) + ["--fit"])
    for night in FIT:
        for apt in APTS:
            a += [f"ca/{night}/wing_night_apt-{apt}.json", f"ca/reperceive/{centroid}/{night}_apt-{apt}.json"]
    a += ["--held-out", "--same-scenes"]
    for night in same:
        for apt in APTS:
            a += [f"ca/{night}/wing_night_apt-{apt}.json", f"ca/reperceive/{centroid}/{night}_apt-{apt}.json"]
    return a + ["--write", write]


def rows(table):
    with open(table) as f:
        t = json.load(f)
    return t["places"] + [t["elsewhere"]], t


FIT_KEYS = ("name", "at", "correctionM", "boundM", "fitFrames", "fitP99M")


def same_rows(a, b):
    """None when tables a and b have the same rows by FIT_KEYS, else the first difference."""
    ra, rb = rows(a)[0], rows(b)[0]
    if len(ra) != len(rb):
        return f"{len(ra)} rows against {len(rb)}"
    for x, y in zip(ra, rb):
        for k in FIT_KEYS:
            if x.get(k) != y.get(k):
                return f"{x.get('name')}: {k} {x.get(k)} against {y.get(k)}"
    return None


def table(ds, name, centroid, rs, gate, fit_only=False, standing=False, rest=False, rows_as=None):
    os.makedirs(f"{ds}/ca-fit-{name}", exist_ok=True)
    os.makedirs(f"{ds}/tables", exist_ok=True)
    w = f"ca-fit-{name}/walker_place_bounds.json"
    run([rs] + table_args(centroid, gate, [] if fit_only else SAME, w, standing, rest), f"{ds}/tables/{name}.txt", cwd=ds)
    if rows_as:
        diff = same_rows(f"{ds}/{w}", rows_as)
        if diff:
            raise SystemExit(f"d30_step table: {w}'s rows are not {rows_as}'s: {diff}")
        print(f"{w}'s rows are {rows_as}'s ({', '.join(FIT_KEYS)})")
    if fit_only:
        print(f"wrote {ds}/{w} (fit nights only, no same-scene night)")
        return
    pooled, _ = rows(f"{ds}/{w}")
    key = lambda r: (r["name"], r.get("correctionM"), r["boundM"], r["fitFrames"])
    for night in SAME:
        wn = f"tables/{name}_{night}.json"
        run([rs] + table_args(centroid, gate, [night], wn, standing, rest), f"{ds}/tables/{name}_{night}.txt", cwd=ds)
        per, _ = rows(f"{ds}/{wn}")
        if [key(r) for r in per] != [key(r) for r in pooled]:
            raise SystemExit(f"d30_step table: {wn}'s rows differ from {w}'s")
    print(f"wrote {ds}/{w} and its per-night coverage")


DEC = re.compile(r"^(\S+?):? no bound: within reach (\d+) \(false alerts (\d+)\), out of reach (\d+) \(misses (\d+)\); stated bound: within reach (\d+) \(false alerts (\d+)\), out of reach (\d+) \(misses (\d+)\)$")


def decisions(path):
    """{name: (in reach, false alerts, out of reach, misses)} with the stated bound; 'pooled' too."""
    out = {}
    with open(path) as f:
        for line in f:
            m = DEC.match(line.strip())
            if m:
                key = os.path.basename(m.group(1)).replace(".json", "") if m.group(1) != "pooled" else "pooled"
                out[key] = tuple(int(m.group(k)) for k in (6, 7, 8, 9))
    return out


PROBE_LINE = re.compile(r"^(s20011_apt-\d_(\S+)) pooled: (.*)$")


def probe_groups(path):
    """{group: (in reach, false alerts, out of reach, misses)} summed over its windows; and per window."""
    groups, windows = {}, {}
    with open(path) as f:
        for line in f:
            m = PROBE_LINE.match(line.strip())
            if not m:
                continue
            d = DEC.match("pooled: " + m.group(3))
            v = tuple(int(d.group(k)) for k in (6, 7, 8, 9))
            windows[m.group(1)] = v
            g = groups.get(m.group(2), (0, 0, 0, 0))
            groups[m.group(2)] = tuple(a + b for a, b in zip(g, v))
    return groups, windows


INBED = re.compile(r"^pooled: in bed at night: within reach (\d+) \(false alerts (\d+)\), out of reach (\d+) \(misses (\d+)\)$")


def inbed_pooled(path):
    """aid_diag.py inbed's pooled counts (in reach, false alerts, out of reach, misses), or None."""
    if not os.path.exists(path):
        return None
    for line in open(path):
        m = INBED.match(line.strip())
        if m:
            return tuple(int(m.group(k)) for k in (1, 2, 3, 4))
    return None


def bars(ds, base, cand, name, rule=1):
    """(passed, report lines): R1-R4 of the rule for CAND against BASE. rule 2: R3 is rule 2's."""
    rb, rc = f"{ds}/runs/{base}/score", f"{ds}/runs/{cand}/score"
    lines, ok = [], {"R1": True, "R2": True, "R3": True, "R4": True}

    def bar(r, what, c, b):
        good = c <= b
        ok[r] &= good
        lines.append(f"  {r} {what}: {c} against BASELINE's {b}: {'holds' if good else 'FAILS'}")

    pooled3 = {"b": [0, 0], "c": [0, 0], "nights": 0}
    for night in SCORED:
        if not os.path.exists(f"{rc}/{night}_edge.txt"):
            lines.append(f"{night}: not run")
            ok["R1"] = ok["R2"] = ok["R3"] = False
            continue
        e_b, e_c = decisions(f"{rb}/{night}_edge.txt"), decisions(f"{rc}/{night}_edge.txt")
        d_b, d_c = decisions(f"{rb}/{night}_dec.txt"), decisions(f"{rc}/{night}_dec.txt")
        lines.append(f"{night} (stated bound; in reach: false alerts; out of reach: misses):")
        bar("R1", "misses at real sit-ups", e_c["pooled"][3], e_b["pooled"][3])
        bar("R1", "misses every 1 s", d_c["pooled"][3], d_b["pooled"][3])
        bar("R2", "false alerts at real sit-ups", e_c["pooled"][1], e_b["pooled"][1])
        if rule == 2:
            i_b, i_c = inbed_pooled(f"{rb}/{night}_inbed.txt"), inbed_pooled(f"{rc}/{night}_inbed.txt")
            if i_b is None or i_c is None:
                ok["R3"] = False
                lines.append(f"  R3 false alerts every 1 s, her true state in bed at night: no count ({'BASELINE' if i_b is None else cand}): FAILS")
            else:
                bar("R3", f"false alerts every 1 s, her true state in bed at night (of {i_c[0]} in-reach decisions; BASELINE {i_b[0]})", i_c[1], i_b[1])
                pooled3["b"] = [pooled3["b"][0] + i_b[0], pooled3["b"][1] + i_b[1]]
                pooled3["c"] = [pooled3["c"][0] + i_c[0], pooled3["c"][1] + i_c[1]]
                pooled3["nights"] += 1
            lines.append(f"  rule 1's R3, no bar: false alerts every 1 s, all decisions: {d_c['pooled'][1]} against BASELINE's {d_b['pooled'][1]}")
        else:
            bar("R3", "false alerts every 1 s", d_c["pooled"][1], d_b["pooled"][1])
        for what, tb, tc in (("at real sit-ups", e_b, e_c), ("every 1 s", d_b, d_c)):
            lines.append(f"  decisions {what}, per apartment: in reach (false alerts), out of reach (misses), BASELINE | {cand}")
            for k in sorted(tb, key=lambda s: (s == "pooled", s)):
                b, c = tb[k], tc.get(k.replace(base, cand), tc.get(k))
                lines.append(f"    {k}: {b[0]} ({b[1]}), {b[2]} ({b[3]}) | " + (f"{c[0]} ({c[1]}), {c[2]} ({c[3]})" if c else "none"))
    if rule == 2:
        lines.append(f"R3 pooled over the {pooled3['nights']} nights counted, no bar (the bar holds per night): false alerts every 1 s, her true "
                     f"state in bed at night: {pooled3['c'][1]} of {pooled3['c'][0]} in-reach decisions, BASELINE {pooled3['b'][1]} of {pooled3['b'][0]}")
    if os.path.exists(f"{rb}/probes.txt"):
        gb, wb = probe_groups(f"{rb}/probes.txt")
        gc, wc = probe_groups(f"{rc}/probes.txt") if os.path.exists(f"{rc}/probes.txt") else ({}, {})
        lines.append("probes (wing-s20011, every 1 s, stated bound):")
        for g in GROUPS:
            if g not in gc:
                lines.append(f"  {g}: not run")
                ok["R1"] = False
                continue
            bar("R1", f"misses in probe group {g}", gc[g][3], gb[g][3])
            lines.append(f"    {g}: BASELINE {gb[g][0]} in reach ({gb[g][1]} false alerts), {gb[g][2]} out ({gb[g][3]} misses) | {cand} {gc[g][0]} ({gc[g][1]}), {gc[g][2]} ({gc[g][3]})")
        lines.append("  per window: in reach (false alerts), out of reach (misses), BASELINE | " + cand)
        for w in sorted(wb):
            b, c = wb[w], wc.get(w)
            lines.append(f"    {w}: {b[0]} ({b[1]}), {b[2]} ({b[3]}) | " + (f"{c[0]} ({c[1]}), {c[2]} ({c[3]})" if c else "none"))
    if name:
        for night in SAME:
            p = f"{ds}/tables/{name}_{night}.json"
            if not os.path.exists(p):
                lines.append(f"  R4 {night}: no table")
                ok["R4"] = False
                continue
            rr, _ = rows(p)
            for r in rr:
                s = r["sameScenes"]
                n, c = s["frames"], s["covered"]
                if n >= 50:
                    good = c is not None and c >= 0.99
                    ok["R4"] &= good
                    lines.append(f"  R4 {night}, {r['name']} (bound {r['boundM']:.3f} m): {100 * c:.2f} % of {n} frames at rest: {'holds' if good else 'FAILS'}")
                else:
                    lines.append(f"  R4 {night}, {r['name']} (bound {r['boundM']:.3f} m): {n} frames at rest, under 50: no bar" + (f" ({100 * c:.2f} %)" if c is not None else ""))
    passed = all(ok.values())
    lines.append(f"{cand} against {base}: " + ", ".join(f"{k} {'holds' if v else 'FAILS'}" for k, v in ok.items()) + (" (R4 not checked)" if not name else "")
                 + f"; R1-R4 {'pass' if passed else 'FAIL'}" + (" (rule 2's bars; R5 is `r5`'s)" if rule == 2 else ""))
    return passed, lines


def shown(path):
    """`path` as an output names it: relative to ROOT when it lies under ROOT, else as it is."""
    p = os.path.abspath(path)
    return os.path.relpath(p, ROOT) if os.path.commonpath([p, ROOT]) == ROOT else path


def r5_step(ds, base, cand, out=None):
    """Rule 2's R5 on the phase C night: aid_diag.py r5 on the 8 apartments, written to OUT
    (default ds/runs/CAND/score/R5-BASE.txt), each file named relative to ROOT (`shown`; aid_diag
    runs in ROOT). Returns aid_diag's exit code (0: R5 passes)."""
    cmd = [sys.executable, "-I", f"{os.path.dirname(os.path.abspath(__file__))}/aid_diag.py", "r5"]
    for apt in APTS:
        cmd += ["--pair"] + [shown(p) for p in (f"{ds}/runs/{base}/phasec_apt-{apt}.json", f"{ds}/runs/{cand}/phasec_apt-{apt}.json", rec_path(ds, "phasec", apt))]
    out = out or f"{ds}/runs/{cand}/score/R5-{base}.txt"
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w") as f:
        f.write(head())
        f.flush()
        r = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, cwd=ROOT)
    with open(out) as f:
        print(f.read(), end="")
    return r.returncode


INPUTS = ("--recording", "--outputs", "--model", "--place-bounds")


def jobfile(ds, out, binary, specs):
    """The job lines of each MODE:NIGHT:CONFIG[:TAG] spec behind the binary, to OUT: (sha256, lines,
    the inputs not there now). Each line's --out folder is made (vigil_reperceive makes none)."""
    import hashlib
    lines, missing = [], []
    for s in specs:
        parts = s.split(":")
        if len(parts) not in (3, 4):
            raise SystemExit(f"d30_step jobfile: {s}: MODE:NIGHT:CONFIG[:TAG]")
        for a in jobs(ds, parts[0], parts[1], parts[2], tag=parts[3] if len(parts) == 4 else None):
            lines.append(" ".join([binary] + a))
            os.makedirs(os.path.dirname(a[a.index("--out") + 1]), exist_ok=True)
            for p in [binary] + [a[a.index(k) + 1] for k in INPUTS if k in a]:
                if not os.path.exists(p) and p not in missing:
                    missing.append(p)
    text = "\n".join(lines) + "\n"
    with open(out, "w") as f:
        f.write(text)
    return hashlib.sha256(text.encode()).hexdigest(), len(lines), missing


def rows_text(path):
    """Each row of the table at PATH: name, at, correction, bound, fit frames, fit p99."""
    rr, t = rows(path)
    out = [f"{path} (model {t.get('modelSha256', '?')[:8]}):"]
    for r in rr:
        out.append(f"  {r['name']}: at {r.get('at')}, correction {r.get('correctionM')}, bound {r['boundM']}, fit frames {r['fitFrames']}, fit p99 {r.get('fitP99M')}")
    return out


def self_test():
    t = tempfile.mkdtemp(prefix="d30_step_selftest.", dir=os.environ.get("TMPDIR"))
    ds = f"{t}/ds2"
    # Jobs: counts, paths and flags.
    j = jobs(ds, "full", "phasec", "base", tag="base-3a0c824e")
    assert len(j) == 8 and j[0][:2] == ["--recording", f"{ds}/ca/phasec/wing_night_apt-1.json"], j[0]
    assert f"{ds}/runs/base-3a0c824e/phasec_apt-1.json" in j[0] and "--save-outputs" not in j[0] and "--outputs" not in j[0]
    j = jobs(ds, "full", "home", "centroid0", save=True)
    assert j[2][j[2].index("--save-outputs") + 1] == f"{ds}/net/home_apt-3.netout" and f"{ds}/ca/reperceive/centroid0/home_apt-3.json" in j[2]
    j = jobs(ds, "replay", "home", "centroidJA", tag="centroidJA-53fd")
    assert f"{ds}/ca/reperceive/centroidJA-53fd/home_apt-1.json" in j[0] and j[0][j[0].index("--outputs") + 1] == f"{ds}/net/home_apt-1.netout"
    j = jobs(ds, "replay", "wing-s30011", "A")
    assert j[7][j[7].index("--outputs") + 1] == f"{t}/out/cache/wing-s30011_apt-8.netout"
    assert j[7][-5:-1] == ["--hold-seated", "0.2", "--join-by-fit", "--outputs"], j[7]
    j = jobs(ds, "replay", "probes", "B")
    assert len(j) == 18 and len({tuple(x) for x in j}) == 18
    assert j[0][:6] == ["--recording", f"{ds}/ca/wing-s20011/wing_night_apt-4.json", "--from", "80", "--to", "130"], j[0]
    assert j[0][j[0].index("--outputs") + 1] == f"{t}/out/probes/s20011_apt-4_bed+0.3.netout"
    assert sorted({p[3] for p in PROBES}) == sorted(GROUPS) and all(sum(p[3] == g for p in PROBES) == (4 if g.startswith("bed") else 2) for g in GROUPS)
    # The table command: fit then same scenes, as the deployed table's generator orders them.
    a = table_args("centroidJ", ("6", "0"), SAME, "ca-fit-A/walker_place_bounds.json")
    assert a[:8] == ["--place-bounds", "--correct", "parking", "bedside", "--gate", "6", "0", "--fit"]
    assert a[8:10] == ["ca/wing-r19b/wing_night_apt-1.json", "ca/reperceive/centroidJ/wing-r19b_apt-1.json"]
    assert a[a.index("--held-out") + 1] == "--same-scenes" and a.count("--fit") == 1 and len(a) == 8 + 32 + 2 + 32 + 2
    assert "--gate" not in table_args("centroidJ", None, SAME, "x")
    f = table_args("centroid0", None, [], "x")
    assert f[f.index("--same-scenes") + 1] == "--write" and len(f) == 5 + 32 + 2 + 2, "the fit-only form: no same-scene file"

    # Bars on made-up scores: one candidate that passes, then one that fails each bar.
    def line(name, s):
        return f"{name}: no bound: within reach {s[0]} (false alerts 0), out of reach {s[2]} (misses 0); stated bound: within reach {s[0]} (false alerts {s[1]}), out of reach {s[2]} (misses {s[3]})"

    def put(tag, edge, dec, probes):
        d = f"{ds}/runs/{tag}/score"
        os.makedirs(d, exist_ok=True)
        for night in SCORED:
            for kind, v in (("edge", edge), ("dec", dec)):
                with open(f"{d}/{night}_{kind}.txt", "w") as f:
                    f.write("  x t 1.0 s: truly 0.5 m; perceived 0.4 m ± 0.1 m\n")
                    f.write(line(f"{ds}/runs/{tag}/{night}_apt-1.json", v) + "\n" + line("pooled", v) + "\n")
        with open(f"{d}/probes.txt", "w") as f:
            for apt, _, _, lab, _, _ in PROBES:
                f.write(f"s20011_apt-{apt}_{lab} " + line("pooled", probes.get(lab, (0, 0, 41, 1))) + "\n")

    def put_table(name, frames, covered):
        os.makedirs(f"{ds}/tables", exist_ok=True)
        for night in SAME:
            row = lambda n: {"name": n, "boundM": 0.1, "correctionM": None, "fitFrames": 9, "sameScenes": {"frames": frames, "covered": covered}}
            with open(f"{ds}/tables/{name}_{night}.json", "w") as f:
                json.dump({"places": [row("p")], "elsewhere": row("elsewhere")}, f)

    put("b", (4, 2, 3, 1), (100, 59, 50, 7), {})
    put("ok", (4, 2, 3, 1), (100, 59, 50, 7), {"park+1.0": (41, 6, 0, 0)})
    put_table("ok", 60, 0.995)
    passed, lines = bars(ds, "b", "ok", "ok")
    text = "\n".join(lines)
    assert passed, text
    assert "R4 wing-s20011, p (bound 0.100 m): 99.50 % of 60 frames at rest: holds" in text, text
    assert "    park+1.0: BASELINE 0 in reach (0 false alerts), 82 out (2 misses) | ok 82 (12), 0 (0)" in text, text
    for tag, edge, dec, probes, frames, covered, want in [
        ("r1", (4, 2, 3, 2), (100, 59, 50, 7), {}, 60, 0.995, "R1 misses at real sit-ups: 2 against BASELINE's 1: FAILS"),
        ("r1p", (4, 2, 3, 1), (100, 59, 50, 7), {"bed+0.6": (0, 0, 41, 2)}, 60, 0.995, "R1 misses in probe group bed+0.6: 8 against BASELINE's 4: FAILS"),
        ("r2", (4, 3, 3, 1), (100, 59, 50, 7), {}, 60, 0.995, "R2 false alerts at real sit-ups: 3 against BASELINE's 2: FAILS"),
        ("r3", (4, 2, 3, 1), (100, 62, 50, 7), {}, 60, 0.995, "R3 false alerts every 1 s: 62 against BASELINE's 59: FAILS"),
        ("r4", (4, 2, 3, 1), (100, 59, 50, 7), {}, 60, 0.985, "99 % of"),
    ]:
        put(tag, edge, dec, probes)
        put_table(tag, frames, covered)
        passed, lines = bars(ds, "b", tag, tag)
        text = "\n".join(lines)
        assert not passed, text
        if tag == "r4":
            assert "R4 wing-s20011, p (bound 0.100 m): 98.50 % of 60 frames at rest: FAILS" in text, text
        else:
            assert want in text, text
    # Under 50 frames a row is not barred.
    put_table("ok", 49, 0.5)
    passed, lines = bars(ds, "b", "ok", "ok")
    assert passed and "49 frames at rest, under 50: no bar (50.00 %)" in "\n".join(lines)
    # No walker estimate.
    p = f"{t}/nw.json"
    with open(p, "w") as f:
        json.dump({"frames": [{"walker": None}, {"walker": {"position": None}}, {"walker": {"position": [1, 2]}}]}, f)
    assert no_walker(p) == (3, 2)
    # --cite: the header line on what the step writes, and the manifest of a run.
    global CITE
    CITE = "ruling x sha256 ab"
    run(["echo", "pooled: 1"], f"{t}/cited.txt")
    with open(f"{t}/cited.txt") as f:
        assert f.read() == "# ruling x sha256 ab\npooled: 1\n"
    os.makedirs(f"{ds}/runs/m/probes", exist_ok=True)
    for q in (f"{ds}/runs/m/a.json", f"{ds}/runs/m/probes/b.json"):
        with open(q, "w") as f:
            f.write("{}")
    manifest(ds, "m")
    with open(f"{ds}/runs/m/MANIFEST.txt") as f:
        m = f.read().splitlines()
    assert m[0] == "# ruling x sha256 ab" and m[1].endswith("  a.json") and m[2].endswith("  probes/b.json") and len(m) == 3, m
    CITE = None

    # Rule 2: K2's and K1's job lines (the join, the gate and the hold off).
    j = jobs(ds, "replay", "phasec", "K2", tag="K2-x")
    assert j[0][j[0].index("--place-bounds") + 1] == f"{ds}/ca-fit-K2/walker_place_bounds.json" and "--place-rows-at-rest" in j[0], j[0]
    assert f"{ds}/runs/K2-x/phasec_apt-1.json" in j[0] and j[0][j[0].index("--outputs") + 1] == f"{ds}/net/phasec_apt-1.netout", j[0]
    j = jobs(ds, "replay", "probes", "K1")
    assert all(x[x.index("--place-bounds") + 1] == f"{ds}/tree/perception/walker_place_bounds.json" and "--place-rows-at-rest" in x for x in j), j[0]
    assert not any(k in x for x in j + jobs(ds, "replay", "wing-s20011", "K2") for k in ("--join-by-fit", "--hold-seated", "--gate")), "rule 2: join, gate, hold off"
    # K2's TABLE command (readings K2.3, K2.4), and rule 1's form unchanged without the flags.
    a = table_args("centroid0", None, SAME, "ca-fit-K2/walker_place_bounds.json", standing=True, rest=True)
    assert a[:8] == ["--place-bounds", "--standing-row", "--place-rows-at-rest", "--correct", "parking", "bedside", "standing", "--fit"], a[:8]
    assert len(a) == 8 + 32 + 2 + 32 + 2 and a[-2:] == ["--write", "ca-fit-K2/walker_place_bounds.json"]
    a = table_args("centroid0", None, SAME, "x", rest=True)
    assert a[:6] == ["--place-bounds", "--place-rows-at-rest", "--correct", "parking", "bedside", "--fit"], a[:6]
    assert table_args("centroid0", None, SAME, "x") == table_args("centroid0", None, SAME, "x", False, False)
    # --rows-as: the rows by their fit fields.
    row = {"name": "p", "at": [1, 2], "correctionM": [0.1, 0.0], "boundM": 0.1, "fitFrames": 9, "fitP99M": 0.1, "sameScenes": {"frames": 1, "covered": 1.0}}
    for k, v in (("t1.json", {"places": [row], "elsewhere": {**row, "name": "elsewhere"}}),
                 ("t2.json", {"places": [{**row, "sameScenes": {"frames": 5, "covered": 0.2}}], "elsewhere": {**row, "name": "elsewhere"}}),
                 ("t3.json", {"places": [{**row, "boundM": 0.11}], "elsewhere": {**row, "name": "elsewhere"}})):
        with open(f"{t}/{k}", "w") as f:
            json.dump(v, f)
    assert same_rows(f"{t}/t1.json", f"{t}/t2.json") is None, "the coverage is not a fit field"
    assert same_rows(f"{t}/t1.json", f"{t}/t3.json") == "p: boundM 0.1 against 0.11"
    assert rows_text(f"{t}/t1.json")[1] == "  p: at [1, 2], correction [0.1, 0.0], bound 0.1, fit frames 9, fit p99 0.1"
    # Rule 2's R3: the in-bed counts decide it; rule 1's R3 is reported with no bar.
    def put_inbed(tag, fa):
        for night in SCORED:
            with open(f"{ds}/runs/{tag}/score/{night}_inbed.txt", "w") as f:
                f.write(f"x\npooled: in bed at night: within reach 40 (false alerts {fa}), out of reach 3 (misses 0)\npooled, all decisions: x\n")
    put("k2", (4, 2, 3, 1), (100, 62, 50, 7), {})
    put_table("k2", 60, 0.995)
    put_inbed("b", 5)
    put_inbed("k2", 4)
    passed, lines = bars(ds, "b", "k2", "k2", rule=2)
    text = "\n".join(lines)
    assert passed, text
    assert "  R3 false alerts every 1 s, her true state in bed at night (of 40 in-reach decisions; BASELINE 40): 4 against BASELINE's 5: holds" in text, text
    assert "  rule 1's R3, no bar: false alerts every 1 s, all decisions: 62 against BASELINE's 59" in text and text.endswith("(rule 2's bars; R5 is `r5`'s)"), text
    assert not bars(ds, "b", "k2", "k2", rule=1)[0], "under rule 1 the same scores fail R3"
    assert ("R3 pooled over the 3 nights counted, no bar (the bar holds per night): false alerts every 1 s, her true state in bed at night: "
            "12 of 120 in-reach decisions, BASELINE 15 of 120") in text, text
    put_inbed("k2", 6)
    passed, lines = bars(ds, "b", "k2", "k2", rule=2)
    assert not passed and "6 against BASELINE's 5: FAILS" in "\n".join(lines)
    # The bar holds per night: one night over BASELINE fails R3 though the pooled count is under it.
    put_inbed("k2", 0)
    with open(f"{ds}/runs/k2/score/wing-s30011_inbed.txt", "w") as f:
        f.write("pooled: in bed at night: within reach 40 (false alerts 6), out of reach 3 (misses 0)\n")
    passed, lines = bars(ds, "b", "k2", "k2", rule=2)
    text = "\n".join(lines)
    assert not passed and "6 against BASELINE's 5: FAILS" in text and "6 of 120 in-reach decisions, BASELINE 15 of 120" in text, text
    put_inbed("k2", 4)
    with open(f"{ds}/runs/k2/score/phasec_inbed.txt", "w") as f:
        f.write("checks: 1 problems:\n")
    passed, lines = bars(ds, "b", "k2", "k2", rule=2)
    assert not passed and "no count (k2): FAILS" in "\n".join(lines), "a missing in-bed count fails R3"
    # jobfile: each spec's lines behind the binary.
    os.makedirs(f"{ds}/ca/phasec", exist_ok=True)
    with open(rec_path(ds, "phasec", 1), "w") as f:
        f.write("{}")
    sha, n, missing = jobfile(ds, f"{t}/jobs.txt", "/b/vigil_reperceive-x", ["replay:phasec:K2:K2-x", "replay:probes:base:base-x"])
    with open(f"{t}/jobs.txt") as f:
        jl = f.read().splitlines()
    import hashlib
    assert n == 26 == len(jl) and jl[0].startswith(f"/b/vigil_reperceive-x --recording {ds}/ca/phasec/wing_night_apt-1.json --out {ds}/runs/K2-x/phasec_apt-1.json")
    assert sha == hashlib.sha256(("\n".join(jl) + "\n").encode()).hexdigest() and f"{ds}/runs/base-x/probes/" in jl[8]
    assert os.path.isdir(f"{ds}/runs/K2-x") and os.path.isdir(f"{ds}/runs/base-x/probes"), "each line's --out folder is made"
    assert missing[0] == "/b/vigil_reperceive-x" and f"{ds}/ca-fit-K2/walker_place_bounds.json" in missing and f"{ds}/net/phasec_apt-1.netout" in missing, missing
    assert f"{ds}/ca/phasec/wing_night_apt-1.json" not in missing, "a recording that is there is not listed"
    # --ds before or after the command.
    for argv in (["--ds", ds, "jobfile", f"{t}/j2.txt", "--bin", "/b/x", "replay:phasec:K1"], ["jobfile", f"{t}/j2.txt", "--ds", ds, "--bin", "/b/x", "replay:phasec:K1"]):
        assert main(argv) == 1, argv
        with open(f"{t}/j2.txt") as f:
            assert f.readline().startswith(f"/b/x --recording {ds}/ca/phasec/wing_night_apt-1.json --out {ds}/runs/K1/phasec_apt-1.json"), argv
    # r5: aid_diag.py r5 on the phase C night's 8 apartments.
    for tag in ("rb", "rc"):
        os.makedirs(f"{ds}/runs/{tag}", exist_ok=True)
    os.makedirs(f"{ds}/ca/phasec", exist_ok=True)
    fr = lambda aid, staff: {"t": 0.0, "residentState": "Walking", "residentConfidence": 0.5,
                             "people": [{"role": "Resident", "withAid": aid}, {"role": "Staff", "withAid": staff}]}
    for apt in APTS:
        with open(rec_path(ds, "phasec", apt), "w") as f:
            json.dump({"frames": [{"t": 0.0, "people": [{"role": "Resident", "truthState": "Walking"}]}]}, f)
        for tag, aid in (("rb", False), ("rc", apt == 3)):
            with open(f"{ds}/runs/{tag}/phasec_apt-{apt}.json", "w") as f:
                json.dump({"recording": "r", "spec": {}, "frames": [fr(aid, False)]}, f)
    assert r5_step(ds, "rb", "rb") == 0, "a run against itself passes R5"
    with open(f"{ds}/runs/rb/score/R5-rb.txt") as f:
        assert f.read().rstrip().endswith("R5: pass")
    assert r5_step(ds, "rb", "rc") == 1, "a wrong withAid in apt-3 fails R5 (b)"
    with open(f"{ds}/runs/rc/score/R5-rb.txt") as f:
        r5t = f.read()
    assert "  R5 (b) withAid: on the 1 frames where withAid or the state differ, CAND wrong on 1, BASE on 0: FAILS" in r5t, r5t
    # R5's report names its files relative to ROOT (`shown`), and `--out` writes it elsewhere.
    assert shown(f"{ROOT}/code/target-d30/ds4/runs/K1/phasec_apt-1.json") == "code/target-d30/ds4/runs/K1/phasec_apt-1.json"
    outside = os.path.join(os.path.dirname(ROOT) or "/", "elsewhere", "x.json")
    assert shown(outside) == outside, shown(outside)
    assert r5_step(ds, "rb", "rb", out=f"{t}/r5-out.txt") == 0
    with open(f"{t}/r5-out.txt") as f, open(f"{ds}/runs/rb/score/R5-rb.txt") as g:
        assert f.read() == g.read(), "--out writes the same report"
    print(f"d30_step self-test: OK ({t})")


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    ds = DS
    if "--ds" in argv:  # anywhere: taken out before the command is read
        i = argv.index("--ds")
        if i + 1 >= len(argv):
            raise SystemExit("d30_step: --ds DIR")
        ds, argv = os.path.abspath(argv[i + 1]), argv[:i] + argv[i + 2:]
    opt = lambda k: argv[argv.index(k) + 1] if k in argv else None
    global CITE
    CITE = opt("--cite")
    if argv[:1] == ["manifest"] and len(argv) >= 2:
        manifest(ds, argv[1])
    elif argv[:1] == ["jobs"] and len(argv) >= 4:
        for a in jobs(ds, argv[1], argv[2], argv[3], tag=opt("--tag"), save="--save" in argv):
            print(" ".join(a))
    elif argv[:1] == ["score"] and len(argv) >= 2 and opt("--bin"):
        score(ds, argv[1], opt("--bin"))
    elif argv[:1] == ["table"] and len(argv) >= 3 and opt("--bin"):
        g = argv.index("--gate") if "--gate" in argv else None
        table(ds, argv[1], argv[2], opt("--bin"), (argv[g + 1], argv[g + 2]) if g else None, fit_only="--fit-only" in argv,
              standing="--standing-row" in argv, rest="--rows-at-rest" in argv, rows_as=opt("--rows-as"))
    elif argv[:1] == ["bars"] and len(argv) >= 3:
        rule = int(opt("--rule") or 1)
        if rule not in (1, 2):
            raise SystemExit(f"d30_step bars: --rule {rule}: 1 or 2")
        passed, lines = bars(ds, argv[1], argv[2], opt("--table"), rule)
        print(head() + "\n".join(lines))
        return 0 if passed else 1
    elif argv[:1] == ["r5"] and len(argv) >= 3:
        return r5_step(ds, argv[1], argv[2], opt("--out"))
    elif argv[:1] == ["jobfile"] and len(argv) >= 4 and opt("--bin"):
        specs = [a for a in argv[2:] if ":" in a and not a.startswith("--")]
        sha, n, missing = jobfile(ds, argv[1], opt("--bin"), specs)
        print(f"wrote {argv[1]}: {n} lines, sha256 {sha}")
        print(f"inputs not there now: {len(missing)}" + "".join(f"\n  {p}" for p in missing))
        return 1 if missing else 0
    elif argv[:1] == ["rows"] and len(argv) >= 2:
        for p in [a for a in argv[1:] if not a.startswith("--")]:
            print("\n".join(rows_text(p)))
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
