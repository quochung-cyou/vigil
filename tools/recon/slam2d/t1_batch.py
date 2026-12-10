"""Gate T1's runs on a set of logs, in order, one step (one process, one container) at a time,
with the run's manifest and its table and verdict after every log (Amendment 11 and its
erratum, docs/results/recon_eval_preregistration.md).

    python -I t1_batch.py --run RUN --set held-out --preregistration bd07c6e \\
        --slam-log-bin BIN --bin-sha256 SHA --fetch DATA/FETCH.json \\
        --log fr-clinic=DATA/fr-clinic_robotlaser.clf,DATA/fr-clinic.relations,scores-global:DATA/fr-clinic-global.relations \\
        --log mit-killian=DATA/mit-killian.clf,DATA/mit-killian.relations \\
        --scan-timing instant --half-extent-m 300
    python -I t1_batch.py ... --set seen --product-only --baselines-run T1_RUN     (the port beside T1's baselines)
    python -I test_t1_batch.py                                                    (self-test, no runs)

Before any step it refuses to start unless the binary's sha256 is the one given, every input's
sha256 is FETCH.json's, and the pre-registration commit exists. Per log, every system once:
run_t1.py io (the product with the gated scan timing, export, bag, Cartographer, slam_toolbox),
score, variants (the product with the other scan timing, the bag with /odom, Cartographer with
use_odometry: ungated), crosscheck; then every further relations file (DIR:RELATIONS) scored into
RUN/DIR, ungated. --product-only runs the product's two readings, the export and their scores
alone. A step that fails is recorded and the batch goes on (a step that needs its output then
fails too, and is recorded); t1_verdict.py makes a missing product a failed log.

RUN/manifest.json: the set, the pre-registration commit, the binary, every input with its
sha256 and FETCH.json's, the scan timing and extent, each log's laser beam counts (from the
export, as logged), every step with its record's sha256 and exit, and the tables written.
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import run_t1  # noqa: E402
import t1_verdict  # noqa: E402

OTHER_RUNS = ("product-c1", "product-instant", "cartographer-odom")


def sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_log(spec: str) -> dict:
    """NAME=LOG,RELATIONS[,DIR:RELATIONS ...]: the log, its gated relations, further ones."""
    name, sep, rest = spec.partition("=")
    parts = rest.split(",")
    if not sep or not name or len(parts) < 2:
        raise ValueError(f"--log {spec!r}: NAME=LOG,RELATIONS[,DIR:RELATIONS ...]")
    more = []
    for p in parts[2:]:
        d, sep, rel = p.partition(":")
        if not sep or not d or os.path.basename(d) != d or d == "scores":
            raise ValueError(f"--log {spec!r}: {p!r} is not DIR:RELATIONS with DIR one new directory name")
        more.append((d, rel))
    return {"name": name, "log": parts[0], "relations": parts[1], "more": more}


def check_inputs(logs: list[dict], fetch: str) -> dict:
    """Every input's sha256 against FETCH.json's record of its download; refuse on any difference."""
    with open(fetch) as f:
        files = json.load(f)["files"]
    out = {}
    for l in logs:
        for path in (l["log"], l["relations"], *(r for _, r in l["more"])):
            rec = files.get(os.path.basename(path))
            got = sha256(path)
            if rec is None or rec["sha256"] != got:
                raise SystemExit(f"{path}: sha256 {got} is not FETCH.json's ({rec and rec['sha256']})")
            out[os.path.abspath(path)] = {"sha256": got, "fetch_sha256": rec["sha256"]}
    return out


def check_binary(path: str, want: str) -> str:
    got = sha256(path)
    if got != want:
        raise SystemExit(f"{path}: sha256 {got}, not the frozen {want}")
    return got


def check_commit(commit: str) -> str:
    r = subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{commit}^{{commit}}"], cwd=run_t1.REPO, capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit(f"pre-registration commit {commit}: not found")
    return r.stdout.strip()


def beam_counts(export: str) -> dict:
    """How many laser messages have each beam count, as logged (the export's ranges)."""
    c = collections.Counter()
    with open(export) as f:
        for line in f:
            m = json.loads(line)
            if m.get("kind") == "laser":
                c[len(m["ranges"])] += 1
    return {str(k): c[k] for k in sorted(c)}


def plan(l: dict, a) -> list[list[str]]:
    """run_t1.py argument lists for one log, one step each, in order."""
    base = ["--run", a.run, "--name", l["name"]]
    prod = ["--slam-log-bin", a.slam_log_bin, "--scan-timing", a.scan_timing] + ([] if a.half_extent_m is None else ["--half-extent-m", str(a.half_extent_m)])
    log_args = ["--log", l["log"]]
    rel = ["--relations", l["relations"]]
    other = f"product-{run_t1.other_timing(a.scan_timing)}"
    phases = [("io", base + log_args + prod + ["--rate", str(a.rate)], run_t1.io_commands(l["log"], a.run, l["name"], a.slam_log_bin, a.rate, a.scan_timing, a.half_extent_m)),
              ("score", base + rel, run_t1.score_commands(l["relations"], a.run, l["name"])),
              ("variants", base + log_args + rel + prod, run_t1.variant_commands(l["log"], l["relations"], a.run, l["name"], a.slam_log_bin, a.scan_timing, a.half_extent_m)),
              ("crosscheck", base + rel, run_t1.crosscheck_commands(l["relations"], a.run, l["name"]))]
    for d, r in l["more"]:
        extra = (other, "cartographer-odom")
        phases.append(("score", base + ["--relations", r, "--scores-dir", d, "--extra", ",".join(extra)], run_t1.score_commands(r, a.run, l["name"], d, extra)))
    keep = None
    if a.product_only:
        keep = {"product", "export", "score-product", other, f"score-{other}"}
    out = []
    for what, args, cmds in phases:
        for label, _, _ in cmds:
            if keep is None or label in keep:
                out.append([what, *args, "--only", label])
    return out


def rerun_steps(plan_: list[list[str]], label: str) -> list[list[str]]:
    """A step to run again and every step that reads its output: the system's scores (gated and
    further relations files) and, for Cartographer, the crosscheck on its pbstream."""
    def wanted(l: str) -> bool:
        return l == label or l == f"score-{label}" or l.startswith(f"score-{label}@") or (label == "cartographer" and l.startswith("crosscheck-"))
    out = [s for s in plan_ if wanted(s[-1])]
    if not any(s[-1] == label for s in out):
        raise SystemExit(f"{label}: not a step of this plan")
    return out


def move_aside(run: str, name: str, steps: list[list[str]], dest: str) -> list[list[str]]:
    """Move an earlier attempt's records and outputs of these steps under DEST (never deleted):
    steps/NAME.LABEL.{json,log}; a system's RUN/SYSTEM/NAME.* and its ROS log directory; a
    score's NAME.SYSTEM.{json,errors.tsv}. Returns [from, to, {file: sha256}] for each: the
    sha256 of the file, or of every file under a moved directory (relative to it), taken
    after the move."""
    moved = []

    def mv(src: str) -> None:
        if os.path.lexists(src):
            to = os.path.join(dest, os.path.relpath(src, run))
            os.makedirs(os.path.dirname(to), exist_ok=True)
            os.rename(src, to)
            if os.path.isdir(to):
                sums = {os.path.relpath(os.path.join(r, f), to): sha256(os.path.join(r, f)) for r, _, fs in sorted(os.walk(to)) for f in sorted(fs)}
            else:
                sums = {".": sha256(to)}
            moved.append([src, to, sums])

    for s in steps:
        label = s[-1]
        for ext in ("json", "log"):
            mv(os.path.join(run, "steps", f"{name}.{label}.{ext}"))
        if label.startswith("score-"):
            system, _, d = label[len("score-"):].partition("@")
            for ext in ("json", "errors.tsv"):
                mv(os.path.join(run, d or "scores", f"{name}.{system}.{ext}"))
        elif not label.startswith("crosscheck-"):
            sd = os.path.join(run, label)
            if os.path.isdir(sd):
                for f in sorted(os.listdir(sd)):
                    if f.startswith(f"{name}.") or f.startswith(f"ros-log-{name}-"):
                        mv(os.path.join(sd, f))
    return moved


def write_json(path: str, obj) -> None:
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        json.dump(obj, f, indent=1)
    os.replace(tmp, path)


def verdicts(a, logs: list[dict], done: list[str], manifest: dict, out_dir: str | None = None) -> None:
    """The table and verdict of the logs done so far, gated, and one per further relations file,
    written into RUN (or OUT_DIR: the same tables, made elsewhere, e.g. to compare)."""
    out_dir = out_dir or a.run
    common = ["--run", a.run, "--names", ",".join(done), "--label", a.set] + (["--baselines-run", a.baselines_run] if a.baselines_run else [])
    tables = {"scores": {"json": os.path.join(out_dir, "t1_verdict.json"), "markdown": os.path.join(out_dir, "t1_table.md")}}
    for d in sorted({d for l in logs if l["name"] in done for d, _ in l["more"]}):
        tables[d] = {"json": os.path.join(out_dir, f"t1_verdict.{d}.json"), "markdown": os.path.join(out_dir, f"t1_table.{d}.md"),
                     "names": [l["name"] for l in logs if l["name"] in done and any(x == d for x, _ in l["more"])]}
    for d, t in tables.items():
        names = t.pop("names", None)
        args = list(common)
        if names is not None:
            # A further relations file decides nothing: its table says so (t1_verdict --ungated).
            args[args.index("--names") + 1] = ",".join(names)
            args[args.index("--label") + 1] = f"{a.set}, {d} (ungated)"
            args.append("--ungated")
        elif getattr(a, "ungated", False):
            # A whole set that decides nothing (e.g. the seen logs): its gated-relations table too.
            args.append("--ungated")
        t1_verdict.main(args + ["--scores-dir", d, "--out", t["json"], "--markdown", t["markdown"]])
    manifest["tables"] = tables


host_gate = run_t1.host_gate  # the shared host's rule, in one place (run_t1.py)


def run_step(run: str, name: str, argv_: list[str], gate: tuple[float, float] | None = None) -> dict:
    """One run_t1.py step, after the host gate; a failure is recorded and the batch goes on."""
    label = argv_[-1]
    waited = host_gate(gate)
    try:
        run_t1.main(argv_)
        exit_ = 0
    except SystemExit as e:
        exit_ = e.code if isinstance(e.code, int) else 1
        print(f"{name} {label}: failed ({e.code}); recorded, going on", flush=True)
    sj = os.path.join(run, "steps", f"{name}.{label}.json")
    out = {"step": label, "phase": argv_[0], "exit": exit_, "record": sj, "record_sha256": sha256(sj) if os.path.exists(sj) else None}
    if waited is not None:
        out["host_gate"] = waited
    return out


def rerun(a, logs: list[dict], steps: dict, mpath: str, command: list[str], commit: str, bin_sha: str) -> int:
    """--rerun: the named steps again in an existing run, the earlier attempt moved aside and
    kept, the manifest told why; then the tables again."""
    with open(mpath) as f:
        manifest = json.load(f)
    if (manifest["preregistration_commit"], manifest["slam_log_bin"]["sha256"]) != (commit, bin_sha):
        raise SystemExit("--rerun: another pre-registration commit or binary than the run's")
    by_name = {l["name"]: l for l in logs}
    todo = []
    for item in a.rerun.split(","):
        name, _, label = item.partition(":")
        if name not in manifest["logs"] or name not in by_name:
            raise SystemExit(f"--rerun {item}: {name} is not a log of this run")
        todo.append((name, label, rerun_steps(steps[name], label)))
    if a.dry_run:
        for name, label, s in todo:
            for argv_ in s:
                print(name, "rerun", " ".join(argv_))
        return 0
    for name, label, s in todo:
        k = len(manifest.setdefault("reruns", [])) + 1
        dest = os.path.join(a.run, "attempts", f"{k}-{name}-{label}")
        # An earlier rerun of the same step whose own run never finished (its process ended
        # before it could record anything): say so where it is recorded.
        for prev in manifest["reruns"]:
            if (prev["log"], prev["step"]) == (name, label) and "finished_unix" not in prev and "ended_unfinished" not in prev:
                prev["ended_unfinished"] = f"its run did not finish; its partial outputs were moved aside by rerun {k} (attempts/{k}-{name}-{label}/)"
                if a.previous_ended:
                    prev["ended"] = a.previous_ended
        entry = {"rerun": k, "log": name, "step": label, "reason": a.reason, "command": command, "started_unix": time.time(),
                 "moved_aside": move_aside(a.run, name, s, dest)}
        manifest["reruns"].append(entry)
        for st in manifest["logs"][name]["steps"]:
            if st["step"] in {x[-1] for x in s} and "superseded_by_rerun" not in st:
                st["superseded_by_rerun"] = k
        write_json(mpath, manifest)
        for argv_ in s:
            manifest["logs"][name]["steps"].append({**run_step(a.run, name, argv_, a.host_gate), "rerun": k})
            write_json(mpath, manifest)
        entry["finished_unix"] = time.time()
    done = [l["name"] for l in logs if "finished_unix" in manifest["logs"].get(l["name"], {})]
    verdicts(a, logs, done, manifest)
    write_json(mpath, manifest)
    return 0


def check(a, logs: list[dict], manifest: dict) -> dict:
    """The run as recorded: every step record's sha256 against the manifest's (where the record
    is now: in place, or where a rerun moved it aside), and the tables made again from the
    scores, in a scratch directory, compared byte for byte with the run's."""
    moved_by = {r["rerun"]: {m[0]: m[1] for m in r["moved_aside"]} for r in manifest.get("reruns", [])}
    out = {"step_records": [], "tables": [], "ok": True}
    for name, l in manifest["logs"].items():
        for s in l["steps"]:
            # A superseded step's record is where the rerun that superseded it moved it.
            path = moved_by.get(s.get("superseded_by_rerun"), {}).get(s["record"], s["record"])
            now = sha256(path) if os.path.exists(path) else None
            same = now == s["record_sha256"]
            out["step_records"].append({"log": name, "step": s["step"], "rerun": s.get("rerun"), "superseded_by_rerun": s.get("superseded_by_rerun"),
                                        "path": path, "recorded_sha256": s["record_sha256"], "sha256_now": now, "same": same})
            out["ok"] = out["ok"] and same
    done = [l["name"] for l in logs if "finished_unix" in manifest["logs"].get(l["name"], {})]
    with tempfile.TemporaryDirectory() as tmp:
        verdicts(a, logs, done, {}, tmp)
        for f in sorted(os.listdir(tmp)):
            mine = os.path.join(a.run, f)
            again, now = sha256(os.path.join(tmp, f)), sha256(mine) if os.path.exists(mine) else None
            out["tables"].append({"file": mine, "sha256_now": now, "sha256_made_again": again, "same": again == now})
            out["ok"] = out["ok"] and again == now
    return out


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--run", required=True)
    ap.add_argument("--set", required=True, help="the label every table carries: held-out, or seen (decides nothing)")
    ap.add_argument("--preregistration", required=True, help="the commit of the pre-registration these runs follow")
    ap.add_argument("--slam-log-bin", required=True)
    ap.add_argument("--bin-sha256", required=True, help="the frozen binary's sha256")
    ap.add_argument("--fetch", required=True, action="append", help="FETCH.json of the inputs' download (repeat for several datasets)")
    ap.add_argument("--log", required=True, action="append", help="NAME=LOG,RELATIONS[,DIR:RELATIONS ...]")
    ap.add_argument("--scan-timing", choices=["c1", "instant"], required=True)
    ap.add_argument("--half-extent-m", type=float)
    ap.add_argument("--rate", type=float, default=1.0)
    ap.add_argument("--product-only", action="store_true")
    ap.add_argument("--baselines-run", help="tables: every row but the product's from this run")
    ap.add_argument("--dry-run", action="store_true", help="the checks and the plan, no step")
    ap.add_argument("--rerun", help="NAME:LABEL[,NAME:LABEL ...]: in an existing RUN, run these steps again, and every step reading "
                                    "their output, after moving the earlier attempt aside (RUN/attempts/); only for a step the "
                                    "harness broke, with --reason")
    ap.add_argument("--reason", help="--rerun: why, recorded in the manifest")
    ap.add_argument("--previous-ended", help="--rerun: how an earlier rerun of the same step that never finished was ended, recorded on it")
    ap.add_argument("--host-gate", help="LOAD:GB: before each step, wait until the 1-min load is below LOAD and / has at least GB free")
    ap.add_argument("--check", metavar="OUT", help="check an existing RUN against its manifest (step records, tables made again); write the result to OUT")
    ap.add_argument("--tables", action="store_true", help="make an existing RUN's tables again from its scores (no step runs)")
    ap.add_argument("--ungated", action="store_true", help="the whole set decides nothing (e.g. the seen logs): every table it writes is t1_verdict --ungated")
    a = ap.parse_args(argv)
    if a.rerun and not a.reason:
        ap.error("--rerun needs --reason")
    if a.host_gate:
        try:
            lo, gb = (float(x) for x in a.host_gate.split(":"))
        except ValueError:
            ap.error("--host-gate LOAD:GB")
        a.host_gate = (lo, gb)
    a.run = os.path.abspath(a.run)
    logs = [parse_log(s) for s in a.log]
    commit = check_commit(a.preregistration)
    bin_sha = check_binary(a.slam_log_bin, a.bin_sha256)
    inputs = {}
    for f in a.fetch:
        mine = [l for l in logs if os.path.dirname(os.path.abspath(l["log"])) == os.path.dirname(os.path.abspath(f))]
        inputs.update(check_inputs(mine, f))
    missing = [l["name"] for l in logs if os.path.abspath(l["log"]) not in inputs]
    if missing:
        raise SystemExit(f"no FETCH.json beside the logs of {missing}")
    steps = {l["name"]: plan(l, a) for l in logs}
    mpath = os.path.join(a.run, "manifest.json")
    command = [sys.executable, "-I", os.path.abspath(__file__), *(argv or sys.argv[1:])]
    if a.tables:
        # The tables again from the scores already in RUN (no step runs), recorded in the manifest.
        with open(mpath) as f:
            manifest = json.load(f)
        done = [l["name"] for l in logs if "finished_unix" in manifest["logs"].get(l["name"], {})]
        verdicts(a, logs, done, manifest)
        manifest.setdefault("tables_remade", []).append({"unix": time.time(), "command": command})
        write_json(mpath, manifest)
        return 0
    if a.check:
        with open(mpath) as f:
            result = check(a, logs, json.load(f))
        write_json(a.check, result)
        print(f"check: {'all same' if result['ok'] else 'DIFFERENCES'}; {len(result['step_records'])} step records, {len(result['tables'])} tables; {a.check}")
        return 0 if result["ok"] else 1
    if a.rerun:
        return rerun(a, logs, steps, mpath, command, commit, bin_sha)
    if a.dry_run:
        for name, s in steps.items():
            for argv_ in s:
                print(name, " ".join(argv_))
        return 0
    os.makedirs(a.run, exist_ok=True)
    manifest = {"set": a.set, "preregistration_commit": commit, "command": command,
                "slam_log_bin": {"path": os.path.abspath(a.slam_log_bin), "sha256": bin_sha}, "inputs": inputs,
                "scan_timing": a.scan_timing, "map_half_extent_m": a.half_extent_m, "slam_toolbox_play_rate": a.rate,
                "product_only": a.product_only, "baselines_run": a.baselines_run, "ungated": a.ungated, "started_unix": time.time(), "logs": {}}
    write_json(mpath, manifest)
    done = []
    for l in logs:
        rec = manifest["logs"][l["name"]] = {"log": os.path.abspath(l["log"]), "relations": os.path.abspath(l["relations"]),
                                             "more_relations": {d: os.path.abspath(r) for d, r in l["more"]}, "steps": []}
        for argv_ in steps[l["name"]]:
            rec["steps"].append(run_step(a.run, l["name"], argv_, a.host_gate))
            write_json(mpath, manifest)
        export = run_t1.paths(a.run, l["name"])["export"]
        rec["laser_beam_counts"] = beam_counts(export) if os.path.exists(export) else None
        done.append(l["name"])
        verdicts(a, logs, done, manifest)
        rec["finished_unix"] = time.time()
        write_json(mpath, manifest)
    manifest["finished_unix"] = time.time()
    write_json(mpath, manifest)
    return 0


if __name__ == "__main__":
    sys.exit(main())
