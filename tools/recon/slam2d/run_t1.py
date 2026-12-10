"""Gate T1's runs, one log at a time: the product, Cartographer and slam_toolbox on a
Freiburg CARMEN log, and the relation error of each (docs/results/recon_eval_preregistration.md).

    python -I run_t1.py io    --log DATA/aces.clf --run RUN --name aces     product, export, bag, both baselines
    python -I run_t1.py score --relations DATA/aces.relations --run RUN --name aces
    python -I run_t1.py crosscheck --relations DATA/aces.relations --run RUN --name aces
    python -I test_run_t1.py                                                 (self-test: the commands, no runs)

Layout under RUN: product/NAME.{tum,json} (vigil_slam_log run), export/NAME.export.jsonl
(vigil_slam_log export), bags/NAME (carmen_to_rosbag2.py), cartographer/NAME.* and
slam_toolbox/NAME.* (the two container scripts), scores/NAME.SYSTEM.json, steps/NAME.STEP.json
(every command line, exit code, wall time, load average, image id).

Every container: named recon-slam2d-STEP-NAME, no network, no GPU (CUDA_VISIBLE_DEVICES
empty, no --gpus), --cpus 1 [D: the machine is shared; two containers at a time, two CPUs in
all], nice 19, the caller's uid, this directory mounted read-only. The baselines run in the
recon-slam2d image (Dockerfile here) and read the export and the bag, never the dataset. The
product (vigil_slam_log run, built on this host against glibc 2.39) runs in the official
ubuntu:24.04 image, pinned by digest, with the binary and the dataset mounted read-only: so
all three systems run under the same one-CPU limit and their CPU times compare (a process
of this shared host's own session, at nice 19, got about a tenth of a CPU).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
# The host facts every recon run record carries, in one place (tools/recon/host.py).
sys.path.insert(0, os.path.dirname(HERE))
import host  # noqa: E402
IMAGE = "recon-slam2d:humble"
# docker.io/library/ubuntu:24.04, pulled 2026-11-14.
PRODUCT_IMAGE = "ubuntu@sha256:2198e4c65076e9cb0b3d695219df667c0e3b0072da64ca3c2648aca17dcecaf5"
CPUS = 1
SYSTEMS = ("product", "cartographer", "slam_toolbox")


def docker(step: str, name: str, mounts: list[tuple[str, str, bool]], cmd: list[str], cpus: int = CPUS, image: str = IMAGE) -> list[str]:
    """The `docker run` command line of one container step."""
    args = ["docker", "run", "--rm", "--name", f"recon-slam2d-{step}-{name}", "--network", "none", "--cpus", str(cpus),
            "-e", "CUDA_VISIBLE_DEVICES=", "-e", "OMP_NUM_THREADS=1", "-e", "HOME=/tmp", "-u", f"{os.getuid()}:{os.getgid()}"]
    for src, ctr, ro in mounts:
        args += ["-v", f"{os.path.abspath(src)}:{ctr}" + (":ro" if ro else "")]
    return args + [image, "nice", "-n", "19", *cmd]


def product_run(step: str, name: str, log: str, out: str, slam_log_bin: str, extra: list[str] = ()) -> list[str]:
    """`vigil_slam_log run` in the product container: binary and dataset read-only."""
    mounts = [(slam_log_bin, "/opt/vigil/vigil_slam_log", True), (os.path.dirname(os.path.abspath(log)), "/data", True), (out, "/out", False)]
    return docker(step, name, mounts, ["/opt/vigil/vigil_slam_log", "run", "--log", f"/data/{os.path.basename(log)}", "--out", "/out", "--name", name, *extra],
                  image=PRODUCT_IMAGE)


def paths(run: str, name: str) -> dict:
    return {
        "product": os.path.join(run, "product"),
        "export": os.path.join(run, "export", f"{name}.export.jsonl"),
        "bag": os.path.join(run, "bags", name),
        "cartographer": os.path.join(run, "cartographer"),
        "slam_toolbox": os.path.join(run, "slam_toolbox"),
        "scores": os.path.join(run, "scores"),
        "steps": os.path.join(run, "steps"),
        "build": os.path.join(run, "..", "build-exporters"),
    }


def tum_of(run: str, name: str, system: str) -> str:
    return os.path.join(run, system, f"{name}.tum")


def image_id(image: str) -> str | None:
    r = subprocess.run(["docker", "image", "inspect", "--format", "{{.Id}}", image], capture_output=True, text=True)
    return r.stdout.strip() or None


def file_sha256(path: str) -> str:
    import hashlib

    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def host_gate(gate: tuple[float, float] | None, poll_s: float = 60.0, sleep=None) -> dict | None:
    """The shared host's rule before a step starts [D, the engineering review's, 2026-11-16]: the 1-min
    load below LOAD and at least GB free on /; wait (polling) until both hold. Returns what it
    waited and saw, for the step's record."""
    if gate is None:
        return None
    load_max, free_min = gate
    t0, polls = time.monotonic(), 0
    while True:
        load = os.getloadavg()[0]
        free = shutil.disk_usage("/").free / 1e9
        if load < load_max and free >= free_min:
            return {"load_below": load_max, "free_gb_at_least": free_min, "load_1min_at_start": load, "free_gb_at_start": free,
                    "waited_s": time.monotonic() - t0, "polls": polls}
        polls += 1
        (sleep or time.sleep)(poll_s)


def parse_gate(s: str | None) -> tuple[float, float] | None:
    """LOAD:GB, e.g. 10:60."""
    if not s:
        return None
    lo, gb = (float(x) for x in s.split(":"))
    return lo, gb


def step(run: str, name: str, label: str, cmd: list[str], docker_step: bool = False, gate: tuple[float, float] | None = None,
         cwd: str | None = None, env: dict | None = None) -> None:
    """Run one command, its output to steps/NAME.LABEL.log, and record it in steps/NAME.LABEL.json
    with host.py's facts and field names (command, commit, the sha256 of the program it runs, CPU, load at start and end, wall time,
    exit status), plus the image and binary a container step used; stop on failure. cwd/env: where it
    runs and the variables set for it (recorded; the commit recorded is then the cwd's work tree's)."""
    p = paths(run, name)
    os.makedirs(p["steps"], exist_ok=True)
    waited = host_gate(gate)
    where = os.path.abspath(cwd) if cwd else os.getcwd()
    tree = subprocess.run(["git", "rev-parse", "--show-toplevel"], cwd=where, capture_output=True, text=True).stdout.strip() if cwd else REPO
    rec = {"step": label, "command": cmd, "cwd": where, "code": host.code_state(tree or where), "programs_sha256": host.programs(cmd),
           "host": host.host(), "load_average_1_5_15_start": list(os.getloadavg()), "start_unix": time.time()}
    if env:
        rec["env"] = env
    if waited is not None:
        rec["host_gate"] = waited
    if docker_step:
        rec["image"] = next(a for a in cmd if a in (IMAGE, PRODUCT_IMAGE))
        rec["image_id"] = image_id(rec["image"])
        for m in (cmd[i + 1] for i, a in enumerate(cmd) if a == "-v"):
            src, ctr = m.split(":")[:2]
            if ctr == "/opt/vigil/vigil_slam_log":
                rec["slam_log_bin"] = {"path": src, "sha256": file_sha256(src)}
    t0 = time.monotonic()
    log = os.path.join(p["steps"], f"{name}.{label}.log")
    with open(log, "w") as f:
        rc = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, cwd=where, env={**os.environ, **(env or {})}).returncode
    rec.update({"exit_status": rc, "wall_seconds": time.monotonic() - t0, "load_average_1_5_15_end": list(os.getloadavg()), "log": log})
    with open(os.path.join(p["steps"], f"{name}.{label}.json"), "w") as f:
        json.dump(rec, f, indent=1)
    if rc != 0:
        raise SystemExit(f"{label} failed ({rc}); see {log}")


def product_args(timing: str, half_extent_m: float | None) -> list[str]:
    """vigil_slam_log run's input options: the scan timing (c1: T1's input; instant:
    Amendment 11's reading for a log without a documented scanner model) and the map extent."""
    if timing not in ("c1", "instant"):
        raise ValueError(f"scan timing {timing!r}: c1 or instant")
    return ["--scan-timing", timing] + ([] if half_extent_m is None else ["--half-extent-m", str(half_extent_m)])


def other_timing(timing: str) -> str:
    return "c1" if timing == "instant" else "instant"


def io_commands(log: str, run: str, name: str, slam_log_bin: str, rate: float, timing: str = "c1", half_extent_m: float | None = None,
                bags_dir: str | None = None, build_dir: str | None = None) -> list[tuple[str, list[str], bool]]:
    """(label, command, is_docker) of the I/O steps: every system produces its trajectory.
    bags_dir: the bags another run made (a repeat of a baseline on the very bag it read);
    build_dir: the exporters' build, when RUN is not directly beside it."""
    p = paths(run, name)
    if bags_dir:
        p["bag"] = os.path.join(bags_dir, name)
    tools = (HERE, "/tools", True)
    build = (build_dir or p["build"], "/build", True)
    steps = [
        ("product", product_run("product", name, log, p["product"], slam_log_bin, product_args(timing, half_extent_m)), True),
        ("export", ["nice", "-n", "19", slam_log_bin, "export", "--log", log, "--out", p["export"]], False),
        ("bag", docker("bag", name, [tools, (os.path.dirname(p["export"]), "/export", True), (os.path.dirname(p["bag"]), "/bags", False)],
                       ["bash", "-c", f"source /opt/ros/humble/setup.bash && python3 /tools/carmen_to_rosbag2.py --export /export/{name}.export.jsonl --out /bags/{name}"]), True),
        ("cartographer", docker("cartographer", name, [tools, build, (os.path.dirname(p["bag"]), "/bags", True), (p["cartographer"], "/out", False)],
                                ["bash", "/tools/cartographer_offline.sh", f"/bags/{name}", "/out", name, "/build"]), True),
        ("slam_toolbox", docker("slam_toolbox", name, [tools, build, (os.path.dirname(p["bag"]), "/bags", True), (p["slam_toolbox"], "/out", False)],
                                ["bash", "/tools/slam_toolbox_offline.sh", f"/bags/{name}", "/out", name, str(rate), "/build"]), True),
    ]
    # Another run's bags are read, never written: no bag step then.
    return [s for s in steps if not (bags_dir and s[0] == "bag")]


def score_commands(relations: str, run: str, name: str, scores_dir: str = "scores", extra: tuple[str, ...] = (), export: str | None = None) -> list[tuple[str, list[str], bool]]:
    """The pre-registered score of each system: relations.py, Kümmerle's ⊖, nearest pose + odometry;
    and, as a reference row that decides nothing, the log's own odometry scored the same way.
    `extra`: further runs to score the same way (RUN/<system>/NAME.tum, e.g. the ungated
    variants). `scores_dir`: where the scores go, under RUN (another relations file of the same
    log, e.g. fr-clinic's ungated global relations, goes to its own directory; its step
    records are labelled score-SYSTEM@DIR)."""
    out_dir = os.path.join(run, scores_dir)
    export = export or paths(run, name)["export"]  # another run's export: a repeat scored on the same odometry
    tag = "" if scores_dir == "scores" else f"@{scores_dir}"
    out = []
    for s in (*SYSTEMS, "odometry", *extra):
        traj = "odometry" if s == "odometry" else tum_of(run, name, s)
        out.append((f"score-{s}{tag}", [sys.executable, "-I", os.path.join(HERE, "relations.py"), "--relations", relations, "--trajectory", traj,
                                        "--log-export", export, "--out", os.path.join(out_dir, f"{name}.{s}.json"),
                                        "--errors", os.path.join(out_dir, f"{name}.{s}.errors.tsv")], False))
    return out


def has_comment_lines(relations: str) -> bool:
    """Whether the relations file has '#' lines (False for a path that is not a file: the
    crosscheck's own steps then fail on it, recorded)."""
    if not os.path.isfile(relations):
        return False
    with open(relations) as f:
        return any(line.lstrip().startswith("#") for line in f)


def relations_copy(src: str, out: str) -> dict:
    """The relations file without its comment lines, for Cartographer's reader
    (relations_text_file.cc reads numbers to the end of the file and checks it reached it: a
    '# timestamp1 …' header, as fr-clinic.relations has, stops it). Every other line as it is."""
    with open(src) as f:
        lines = f.readlines()
    kept = [l for l in lines if not l.lstrip().startswith("#")]
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w") as f:
        f.writelines(kept)
    return {"source": os.path.abspath(src), "source_sha256": file_sha256(src), "out": os.path.abspath(out), "out_sha256": file_sha256(out),
            "comment_lines_dropped": len(lines) - len(kept), "lines_kept": len(kept)}


def crosscheck_commands(relations: str, run: str, name: str) -> list[tuple[str, list[str], bool]]:
    """Cartographer's own relations tool on its pbstream, and relations.py in that tool's
    convention and lookup on the TUM exported from the same pbstream. A relations file with
    comment lines goes to Cartographer's tool as a copy without them (RUN/relations-copy/,
    written by a step of its own; relations.py reads the original)."""
    p = paths(run, name)
    pre = []
    if has_comment_lines(relations):
        copy = os.path.join(run, "relations-copy", os.path.basename(relations))
        pre.append(("crosscheck-relations-copy", [sys.executable, "-I", os.path.abspath(__file__), "relations-copy", "--run", run, "--name", name,
                                                  "--relations", relations, "--out", copy], False))
        rel_dir, rel_file = os.path.split(os.path.abspath(copy))
    else:
        rel_dir, rel_file = os.path.split(os.path.abspath(relations))
    return pre + [
        ("crosscheck-cartographer-tool", docker("crosscheck", name, [(rel_dir, "/relations", True), (p["cartographer"], "/out", False)],
                                                ["bash", "-c", "source /opt/ros/humble/setup.bash && cartographer_compute_relations_metrics "
                                                 f"-pose_graph_filename /out/{name}.pbstream -relations_filename /relations/{rel_file} "
                                                 "-read_text_file_with_unix_timestamps -write_relation_metrics"]), True),
        ("crosscheck-relations-py", [sys.executable, "-I", os.path.join(HERE, "relations.py"), "--relations", relations, "--trajectory", tum_of(run, name, "cartographer"),
                                     "--convention", "cartographer", "--lookup", "interpolate",
                                     "--out", os.path.join(p["scores"], f"{name}.cartographer.crosscheck.json"),
                                     "--errors", os.path.join(p["scores"], f"{name}.cartographer.crosscheck.errors.tsv")], False),
    ]


def variant_commands(log: str, relations: str, run: str, name: str, slam_log_bin: str, timing: str = "c1", half_extent_m: float | None = None) -> list[tuple[str, list[str], bool]]:
    """The two UNGATED sensitivity runs, each scored like the gated ones: the product with the
    other scan timing than the gated run's (product-instant beside a c1 run, product-c1 beside
    an instant one), and Cartographer with pr2.lua plus use_odometry = true on a bag that also
    has /odom."""
    p = paths(run, name)
    tools = (HERE, "/tools", True)
    build = (p["build"], "/build", True)
    bags_odom = os.path.join(run, "bags-odom")
    other = f"product-{other_timing(timing)}"
    out = {other: os.path.join(run, other), "cartographer-odom": os.path.join(run, "cartographer-odom")}
    cmds = [
        (other, product_run(other, name, log, out[other], slam_log_bin, product_args(other_timing(timing), half_extent_m)), True),
        ("bag-odom", docker("bag-odom", name, [tools, (os.path.dirname(p["export"]), "/export", True), (bags_odom, "/bags", False)],
                            ["bash", "-c", f"source /opt/ros/humble/setup.bash && python3 /tools/carmen_to_rosbag2.py --export /export/{name}.export.jsonl --out /bags/{name} --with-odom"]), True),
        ("cartographer-odom", docker("cartographer-odom", name, [tools, build, (bags_odom, "/bags", True), (out["cartographer-odom"], "/out", False)],
                                     ["bash", "/tools/cartographer_offline.sh", f"/bags/{name}", "/out", name, "/build", "/tools/cartographer_variants/pr2_use_odometry.lua"]), True),
    ]
    for v, d in out.items():
        cmds.append((f"score-{v}", [sys.executable, "-I", os.path.join(HERE, "relations.py"), "--relations", relations, "--trajectory", os.path.join(d, f"{name}.tum"),
                                   "--log-export", p["export"], "--out", os.path.join(p["scores"], f"{name}.{v}.json"),
                                   "--errors", os.path.join(p["scores"], f"{name}.{v}.errors.tsv")], False))
    return cmds


def main(argv=None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    # exec: any command after "--", run and recorded as one step (e.g. a build whose output a run
    # cites), behind the host gate like the rest.
    cmd = []
    if "--" in argv:
        i = argv.index("--")
        argv, cmd = argv[:i], argv[i + 1:]
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("what", choices=["io", "score", "crosscheck", "variants", "relations-copy", "exec"])
    ap.add_argument("--label", help="exec: the step's label")
    ap.add_argument("--cwd", help="exec: the directory the command runs in")
    ap.add_argument("--env", action="append", default=[], help="exec: KEY=VALUE set for the command (repeat)")
    ap.add_argument("--out", help="relations-copy: the copy to write")
    ap.add_argument("--run", required=True)
    ap.add_argument("--name", required=True)
    ap.add_argument("--log")
    ap.add_argument("--relations")
    ap.add_argument("--slam-log-bin", default=os.path.join(REPO, "code", "target", "release", "vigil_slam_log"))
    ap.add_argument("--rate", type=float, default=1.0, help="slam_toolbox bag play rate")
    ap.add_argument("--scan-timing", choices=["c1", "instant"], default="c1", help="the product's gated scan timing (Amendment 11: instant for the held-out logs)")
    ap.add_argument("--half-extent-m", type=float, help="the product's map half-extent [D], per log")
    ap.add_argument("--scores-dir", default="scores", help="score: the directory under RUN the scores go to (another relations file of the same log)")
    ap.add_argument("--extra", default="", help="score: comma-separated further runs to score (RUN/<run>/NAME.tum), e.g. product-c1,cartographer-odom")
    ap.add_argument("--only", help="comma-separated step labels")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--host-gate", help="LOAD:GB: before each step, wait until the 1-min load is below LOAD and / has at least GB free")
    ap.add_argument("--bags-dir", help="io: read the bags another run made (read-only; no bag step)")
    ap.add_argument("--log-export", help="score: the export to score against (default RUN/export/NAME.export.jsonl)")
    ap.add_argument("--exporters-build", help="io: the exporters build directory (default RUN/../build-exporters)")
    a = ap.parse_args(argv)
    if os.path.basename(os.path.normpath(a.scores_dir)) != a.scores_dir or a.scores_dir in (".", ".."):
        ap.error("--scores-dir: one directory name under RUN")
    if a.what == "exec":
        if not cmd or not a.label:
            ap.error("exec needs --label and a command after --")
        env = dict(e.split("=", 1) for e in a.env)
        print(f"[{time.strftime('%H:%M:%S')}] {a.name} {a.label}: {' '.join(cmd)}", flush=True)
        if not a.dry_run:
            step(a.run, a.name, a.label, cmd, gate=parse_gate(a.host_gate), cwd=a.cwd, env=env)
        return 0
    if a.what == "relations-copy":
        # The command of the crosscheck-relations-copy step (crosscheck_commands), not a step itself.
        print(json.dumps(relations_copy(a.relations or ap.error("--relations"), a.out or ap.error("--out")), indent=1))
        return 0
    if a.what == "io":
        cmds = io_commands(a.log or ap.error("--log"), a.run, a.name, a.slam_log_bin, a.rate, a.scan_timing, a.half_extent_m, a.bags_dir, a.exporters_build)
    elif a.what == "score":
        cmds = score_commands(a.relations or ap.error("--relations"), a.run, a.name, a.scores_dir, tuple(e for e in a.extra.split(",") if e), a.log_export)
        os.makedirs(os.path.join(a.run, a.scores_dir), exist_ok=True)
    elif a.what == "variants":
        cmds = variant_commands(a.log or ap.error("--log"), a.relations or ap.error("--relations"), a.run, a.name, a.slam_log_bin, a.scan_timing, a.half_extent_m)
        for d in (f"product-{other_timing(a.scan_timing)}", "cartographer-odom", "bags-odom"):
            os.makedirs(os.path.join(a.run, d), exist_ok=True)
    else:
        cmds = crosscheck_commands(a.relations or ap.error("--relations"), a.run, a.name)
    only = set(a.only.split(",")) if a.only else None
    for d in ("product", "cartographer", "slam_toolbox", "scores"):
        os.makedirs(paths(a.run, a.name)[d], exist_ok=True)
    os.makedirs(os.path.dirname(paths(a.run, a.name)["export"]), exist_ok=True)
    os.makedirs(os.path.dirname(paths(a.run, a.name)["bag"]), exist_ok=True)
    for label, cmd, is_docker in cmds:
        if only and label not in only:
            continue
        print(f"[{time.strftime('%H:%M:%S')}] {a.name} {label}: {' '.join(cmd)}", flush=True)
        if not a.dry_run:
            step(a.run, a.name, label, cmd, is_docker, parse_gate(a.host_gate))
    return 0


if __name__ == "__main__":
    sys.exit(main())
