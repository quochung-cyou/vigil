#!/usr/bin/env python3
"""The home run's camera clips for the site, every apartment in one command.

  tools/optics/home_clips.py --runs DIR [--apartments apt-1,apt-3] [--ir-size 960x540]
        [--frames DIR] [--vigil-render BIN] [--ffmpeg PATH] [--encode-only]
  tools/optics/home_clips.py --check        self-test (no builds, no renders)

DIR holds the run's plain apartment recordings, <run>_apt-<n>.json, as vigil_wing_record writes
them (the site copies in web/public/recordings/ are reduced from them; their manifest names each
one's sourceSha256). A relative DIR is from the directory the tool runs in: it is resolved once,
where it is parsed, as --frames DIR is, because vigil_render runs in code/. For every apartment
whose recording holds alarm episodes, `vigil_render --stream --clips episodes` renders the clips
of the engineering review's episode window rule (vigil_optics::stream::clips) into
web/public/renders/stream/<run>_apt-<n>/, the folder the web loads
(web/src/data/home/apartments.ts streamPathFor). An apartment whose camera perception (its
site copy) shows a fall also gets a "hero" IR clip over the Perception page's loop around that
fall, the moment ± the page's own LOOP_LEAD_S / LOOP_TAIL_S (read from
web/src/pages/perception/perceptionView.ts), since a long episode's video has a gap the fall can
fall in. The page shows it largest, so it is encoded at the room node camera's own size (its
4608x2592 array / BINNING, read from vigil-optics' camera.rs: 1152x648), the episode clips at
--ir-size (engineering review, 2026-11-13: 960x540, VMAF 93 at the size shipped). Afterwards every apartment's page moment (its first fall, else its first bed exit, as
perceptionView.ts firstMoment) must lie inside a published IR clip with the loop's lead and tail,
or the tool fails. Each folder is then checked against the site copy and its provenance written
(`vigil_render --check --site-files --write-provenance`), the check tools/gate.sh repeats, and
spot-checked (`--check --full --spot --sources DIR`: frames of every clip rendered again on the
CPU reference from the run's plain recording and compared with the decoded clips), as the gate's
stream-full step repeats from fixtures/recordings/<run>_apt-<n>.json.gz: a landing puts the run's
plain recordings there (tools/fixtures/fixtures.py add), or that step fails on their sha256.

vigil_render renders on the GPU (VIGIL_OPTICS_BACKEND=gpu) unless --cpu; without --vigil-render
it is built and run with cargo from the tree's code/. A --vigil-render BIN or --ffmpeg PATH (or
$FFMPEG) with a "/" is resolved from the directory the tool runs in, like DIR; a bare name stays
a lookup on PATH. --encode-only re-encodes the frames kept in
--frames (another --ir-size, say) without rendering again. Apartments without episodes get no
folder: the Twin says the camera shows nothing outside an episode.
"""
from __future__ import annotations

import argparse
import gzip
import json
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
RECORDINGS = ROOT / "web/public/recordings"
STREAMS = ROOT / "web/public/renders/stream"
PERCEPTION_VIEW = ROOT / "web/src/pages/perception/perceptionView.ts"
CAMERA_RS = ROOT / "code/crates/vigil-optics/src/camera.rs"
# A string, so the parser takes it as it takes a given --ffmpeg (`program_from_here`).
DEFAULT_FFMPEG = os.environ.get("FFMPEG", str(Path.home() / "tools/ffmpeg/ffmpeg-7.0.2"))

# perceptionView.ts FLOOR and firstMoment's states.
FLOOR = ("LyingOnFloor", "SittingOnFloor")
BED_EDGE = "SittingOnBedEdge"
# Half a frame at the streams' 10 fps: clip ends sit on the frame grid.
GRID_SLACK_S = 0.05


def loop_constants(text: str) -> tuple[float, float]:
    """LOOP_LEAD_S and LOOP_TAIL_S from perceptionView.ts's source."""
    def one(name: str) -> float:
        m = re.search(rf"export const {name} = ([0-9.]+);", text)
        if not m:
            raise ValueError(f"perceptionView.ts has no `export const {name} = <number>;`")
        return float(m.group(1))
    return one("LOOP_LEAD_S"), one("LOOP_TAIL_S")


def camera_size(text: str) -> str:
    """The room node camera's image size, `WxH`, from camera.rs: NATIVE_SIZE_PX / BINNING."""
    native = re.search(r"pub const NATIVE_SIZE_PX: \[u32; 2\] = \[(\d+), (\d+)\];", text)
    binning = re.search(r"pub const BINNING: u32 = (\d+);", text)
    if not native or not binning:
        raise ValueError("camera.rs has no NATIVE_SIZE_PX = [w, h] and BINNING = n")
    b = int(binning.group(1))
    return f"{int(native.group(1)) // b}x{int(native.group(2)) // b}"


def first_moment(frames: list[dict]) -> tuple[str, float] | None:
    """The page's moment (perceptionView.ts firstMoment): the first fall, else the first bed exit."""
    for f in frames:
        if f.get("residentState") in FLOOR:
            return ("fall", float(f["t"]))
    for f in frames:
        if f.get("residentState") == BED_EDGE:
            return ("bed exit", float(f["t"]))
    return None


def hero_spec(moment: tuple[str, float] | None, lead: float, tail: float, size: str) -> str | None:
    """vigil_render's explicit clip for a fall's loop, `hero:T0:T1:ir:WxH`; none for other moments."""
    if not moment or moment[0] != "fall":
        return None
    t = moment[1]
    return f"hero:{t - lead:.1f}:{t + tail:.1f}:ir:{size}"


def covered(stream: dict, t0: float, t1: float) -> bool:
    """Whether one published IR clip holds [t0, t1] (to the frame grid)."""
    return any(
        "ir" in c["channels"] and c["t0"] <= t0 + GRID_SLACK_S and c["t0"] + c["durationS"] >= t1 - GRID_SLACK_S
        for c in stream["clips"]
    )


def apartment_runs(runs: Path) -> list[Path]:
    """The plain apartment recordings in `runs`: <run>_apt-<n>.json, perception and its timing aside."""
    return sorted(p for p in runs.glob("*_apt-*.json") if not p.name.endswith(("_perception.json", "_perception_timing.json")))


def read_json(path: Path) -> dict:
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", encoding="utf-8") as f:
        return json.load(f)


def vigil_render(args: argparse.Namespace) -> list[str]:
    if args.vigil_render:
        return [str(args.vigil_render)]
    return ["cargo", "run", "--release", "-q", "-p", "vigil-optics", "--features", "gpu", "--bin", "vigil_render", "--"]


def provenance_args(name: str) -> list[str]:
    """`vigil_render` arguments that check a published folder against its site copy and write its
    provenance record, with paths relative to code/ (where it runs, as tools/gate.sh runs it): the
    record keeps the command, which must not hold this machine's paths."""
    return [
        "--recording", f"../web/public/recordings/{name}.json.gz",
        "--site-files", "../web/public/recordings/manifest.json",
        "--stream", "--out", f"../web/public/renders/stream/{name}",
        "--check", "--write-provenance",
    ]


def spot_args(name: str, runs: Path, frames: Path, ffmpeg: Path) -> list[str]:
    """`vigil_render` arguments that spot-check a published folder: frames of every clip rendered
    again on the CPU reference from the run's plain recording (`runs`/<name>.json) and compared with
    the decoded clips, as tools/gate.sh's stream-full step does from fixtures/recordings (scratch
    frames under `frames`/spot/). `runs` and `frames` as parsed (`from_here`). Not recorded, so the
    paths may be this machine's."""
    return [
        "--recording", f"../web/public/recordings/{name}.json.gz",
        "--site-files", "../web/public/recordings/manifest.json",
        "--stream", "--out", f"../web/public/renders/stream/{name}",
        "--check", "--full", "--ffmpeg", str(ffmpeg),
        "--spot", "--sources", str(runs), "--frames-dir", str(frames),
    ]


def from_here(path: str) -> Path:
    """A directory argument, absolute from the directory the tool runs in: the one path every use
    takes, the Python side's and vigil_render's, which runs in code/."""
    return Path(path).resolve()


def program_from_here(arg: str) -> Path:
    """A program argument: with a "/", a path resolved from here (`from_here`); a bare name kept
    as it is, a lookup on PATH (the subprocess's for --vigil-render, vigil_render's for --ffmpeg)."""
    return from_here(arg) if "/" in arg else Path(arg)


def run(cmd: list[str], env: dict[str, str]) -> None:
    print("+ " + " ".join(cmd), flush=True)
    subprocess.run(cmd, cwd=ROOT / "code", env=env, check=True)


def publish(args: argparse.Namespace) -> int:
    lead, tail = loop_constants(PERCEPTION_VIEW.read_text(encoding="utf-8"))
    hero_size = camera_size(CAMERA_RS.read_text(encoding="utf-8"))
    env = dict(os.environ)
    env["VIGIL_OPTICS_BACKEND"] = "cpu" if args.cpu else "gpu"
    wanted = set(args.apartments.split(",")) if args.apartments else None
    done = 0
    for plain in apartment_runs(args.runs):
        name = plain.stem
        apt = name.rsplit("_", 1)[1]
        if wanted is not None and apt not in wanted:
            continue
        rec = read_json(plain)
        if not rec.get("episodes"):
            print(f"{name}: no alarm episodes, no clips")
            continue
        frames = read_json(RECORDINGS / f"{name}_perception.json.gz")["frames"]
        moment = first_moment(frames)
        out = STREAMS / name
        cmd = vigil_render(args) + ["--recording", str(plain), "--stream", "--out", str(out), "--clips", "episodes"]
        hero = hero_spec(moment, lead, tail, hero_size)
        if hero:
            cmd += ["--clips", hero]
        cmd += ["--ffmpeg", str(args.ffmpeg), "--frames-dir", str(args.frames / apt)]
        if args.ir_size:
            cmd += ["--ir-size", args.ir_size]
        if args.encode_only:
            cmd += ["--encode-only"]
        run(cmd, env)
        stream = read_json(out / "stream.json")
        if moment and not covered(stream, moment[1] - lead, moment[1] + tail):
            print(f"{name}: the Perception page's {moment[0]} at {moment[1]} s ({moment[1] - lead}..{moment[1] + tail} s) is in no IR clip", file=sys.stderr)
            return 1
        run(vigil_render(args) + provenance_args(name), env)
        run(vigil_render(args) + spot_args(name, args.runs, args.frames / apt, args.ffmpeg), env)
        done += 1
    print(f"home_clips: {done} apartment streams published")
    return 0 if done else 1


def parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="self-test")
    ap.add_argument("--runs", type=from_here, help="the run's plain apartment recordings (relative: from here)")
    ap.add_argument("--apartments", help="only these, e.g. apt-1,apt-3")
    ap.add_argument("--ir-size", help="IR video size, WxH (vigil_render's default otherwise)")
    ap.add_argument("--frames", type=from_here, default=ROOT / "code/target/home-clips-frames", help="lossless frames, one folder per apartment (relative: from here)")
    ap.add_argument("--vigil-render", type=program_from_here, help="a built vigil_render (else cargo run; with a /: from here)")
    ap.add_argument("--ffmpeg", type=program_from_here, default=DEFAULT_FFMPEG, help="ffmpeg (with a /: from here; else on PATH)")
    ap.add_argument("--encode-only", action="store_true")
    ap.add_argument("--cpu", action="store_true", help="render on the CPU reference")
    return ap


def main(argv: list[str] | None = None) -> int:
    ap = parser()
    a = ap.parse_args(argv)
    if a.check:
        suite = unittest.defaultTestLoader.discover(str(HERE), pattern="test_home_clips.py", top_level_dir=str(HERE))
        ok = unittest.TextTestRunner(verbosity=1).run(suite).wasSuccessful()
        print("check: OK" if ok else "check: FAILED")
        return 0 if ok else 1
    if not a.runs:
        ap.error("--runs DIR (or --check)")
    return publish(a)


if __name__ == "__main__":
    sys.exit(main())
