#!/usr/bin/env python3
"""Two perception runs over the same frames, compared field by field (D-30's data step).

  perc_diff.py [--cite TEXT] [--ignore KEY ...] [--detail] [--show T0 T1] A1.json B1.json [A2.json B2.json ...]
  perc_diff.py --self-test

`--cite TEXT` prints "# TEXT" as the output's first line (e.g. the ruling a run answers to).
`--show T0 T1` also lists every frame with T0 <= t <= T1, differing or not, as both runs give it.

`--detail` lists, after the per-path counts, every differing frame (all of them, not only the first
SHOW per path) with what both runs say there: each person's position, posture and withAid, the
walker's position and stated bound, and the resident's state and confidence.

Each pair is two `vigil_reperceive` outputs (vigil-contract PerceptionRecording: recording, spec,
frames). Every field is compared exactly, as parsed (the writer prints each f32 in its shortest
round-trip form, so equal values are equal text): the header (recording, spec), the frame count,
and, frame by frame, every field of every frame, nested ones included (people[k].withAid, ...).
`--ignore KEY` (repeatable) leaves out a frame's top-level field KEY (e.g. `walker`: R5 of the
rule, every field other than the walker's).

Prints, per pair: the frames compared, the frames that differ, and per field path the frames it
differs in, with the first differing frames' t and values; then one overall line. Exit 0 when
every pair is identical, 1 when any differs, 2 on a usage or read error.
"""
import json
import os
import sys
import tempfile

SHOW = 3  # differing frames shown per field path


def walk(a, b, path, out):
    """Every path under which a and b differ, appended to out as (path, a_value, b_value)."""
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(set(a) | set(b)):
            if k not in a or k not in b:
                out.append((f"{path}.{k}", a.get(k, "<absent>"), b.get(k, "<absent>")))
            else:
                walk(a[k], b[k], f"{path}.{k}", out)
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            out.append((f"{path}.len", len(a), len(b)))
        for i, (x, y) in enumerate(zip(a, b)):
            walk(x, y, f"{path}[{i}]", out)
    elif type(a) is not type(b) or a != b:
        out.append((path, a, b))


def norm(path):
    """A field path with list indices dropped (people[0].withAid -> people[].withAid)."""
    out, skip = [], False
    for ch in path:
        if ch == "[":
            skip = True
            out.append("[]")
        elif ch == "]":
            skip = False
        elif not skip:
            out.append(ch)
    return "".join(out)


def short(v):
    s = json.dumps(v)
    return s if len(s) <= 80 else s[:77] + "..."


def at(frame):
    """What a frame says, in one line: people (position, posture, withAid), walker, resident state."""
    def r(v):
        return None if v is None else [round(x, 3) for x in v]
    people = "; ".join(f"{p.get('role', '?')} {r(p.get('position'))} {p.get('posture')} withAid={p.get('withAid')}" for p in frame.get("people", []))
    w = frame.get("walker")
    walker = "none" if not w else f"{r(w.get('position'))} +- {w.get('positionErrorM')}"
    return f"people [{people}] walker {walker} state {frame.get('residentState')} {frame.get('residentConfidence')}"


def compare(pa, pb, ignore, detail=False, show=None):
    """(identical, report lines) for one pair of perception files."""
    try:
        with open(pa) as f:
            a = json.load(f)
        with open(pb) as f:
            b = json.load(f)
    except (OSError, ValueError) as e:
        raise SystemExit(f"perc_diff: {e}")
    lines = [f"{pa} against {pb}:"]
    same = True
    for key in ("recording", "spec"):
        d = []
        walk(a.get(key), b.get(key), key, d)
        for p, x, y in d:
            same = False
            lines.append(f"  header {p}: {short(x)} against {short(y)}")
    fa, fb = a.get("frames", []), b.get("frames", [])
    if len(fa) != len(fb):
        same = False
        lines.append(f"  frame count {len(fa)} against {len(fb)}")
    by_path, frames_diff, listed, shown = {}, 0, [], []
    for x0, y0 in zip(fa, fb):
        if show and show[0] <= x0.get("t", -1) <= show[1]:
            shown += [f"    t {x0.get('t')}: {pa}: {at(x0)}", f"    t {y0.get('t')}: {pb}: {at(y0)}"]
        x = {k: v for k, v in x0.items() if k not in ignore}
        y = {k: v for k, v in y0.items() if k not in ignore}
        d = []
        walk(x, y, "frame", d)
        if d:
            frames_diff += 1
            if detail:
                listed += [f"    t {x0.get('t')}: {pa}: {at(x0)}", f"    t {y0.get('t')}: {pb}: {at(y0)}"]
            seen = set()
            for p, u, v in d:
                n = norm(p)
                e = by_path.setdefault(n, [0, []])
                if n not in seen:
                    seen.add(n)
                    e[0] += 1
                if len(e[1]) < SHOW:
                    e[1].append((x.get("t"), p, u, v))
    n = min(len(fa), len(fb))
    ign = f" (leaving out {', '.join(sorted(ignore))})" if ignore else ""
    lines.append(f"  {n} frames compared{ign}: {frames_diff} differ")
    for p in sorted(by_path):
        cnt, ex = by_path[p]
        lines.append(f"    {p}: {cnt} frames")
        for t, full, u, v in ex:
            lines.append(f"      t {t}: {full}: {short(u)} against {short(v)}")
    if listed:
        lines.append("  every differing frame, as each run gives it:")
        lines += listed
    if show:
        lines.append(f"  every frame from t {show[0]} to {show[1]}, as each run gives it:")
        lines += shown
    return same and frames_diff == 0, lines


def main(argv):
    ignore, files, detail, show, cite = set(), [], False, None, None
    i = 0
    while i < len(argv):
        if argv[i] == "--ignore" and i + 1 < len(argv):
            ignore.add(argv[i + 1])
            i += 2
        elif argv[i] == "--cite" and i + 1 < len(argv):
            cite = argv[i + 1]
            i += 2
        elif argv[i] == "--show" and i + 2 < len(argv):
            try:
                show = (float(argv[i + 1]), float(argv[i + 2]))
            except ValueError:
                print(__doc__, file=sys.stderr)
                return 2
            i += 3
        elif argv[i] == "--detail":
            detail = True
            i += 1
        else:
            files.append(argv[i])
            i += 1
    if not files or len(files) % 2:
        print(__doc__, file=sys.stderr)
        return 2
    if cite:
        print(f"# {cite}")
    bad = 0
    for pa, pb in zip(files[0::2], files[1::2]):
        ok, lines = compare(pa, pb, ignore, detail, show)
        print("\n".join(lines))
        bad += not ok
    pairs = len(files) // 2
    print(f"overall: {pairs - bad} of {pairs} pairs identical" + (f" (leaving out {', '.join(sorted(ignore))})" if ignore else ""))
    return 0 if bad == 0 else 1


def self_test():
    def frame(t, walker=(1.0, 2.0), with_aid=False, state="LyingInBed"):
        return {
            "t": t,
            "people": [{"trackId": 0, "bboxPx": [1.0, 2.0, 3.0, 4.0], "withAid": with_aid, "posture": state}],
            "walker": None if walker is None else {"position": list(walker), "positionErrorM": 0.1},
            "robot": {"position": [0.5, 0.5]},
            "residentState": state,
            "residentConfidence": 0.9,
            "truthState": None,
        }

    def rec(frames, sha="ab"):
        return {"recording": "r", "spec": {"modelSha256": sha}, "frames": frames}

    d = tempfile.mkdtemp(prefix="perc_diff_selftest.", dir=os.environ.get("TMPDIR"))

    def put(name, obj):
        p = os.path.join(d, name)
        with open(p, "w") as f:
            json.dump(obj, f)
        return p

    base = put("base.json", rec([frame(0.0), frame(0.2), frame(0.4)]))
    same = put("same.json", rec([frame(0.0), frame(0.2), frame(0.4)]))
    walker = put("walker.json", rec([frame(0.0), frame(0.2, walker=(1.5, 2.0)), frame(0.4, walker=None)]))
    aid = put("aid.json", rec([frame(0.0), frame(0.2, with_aid=True), frame(0.4)]))
    short_ = put("short.json", rec([frame(0.0), frame(0.2)]))
    spec = put("spec.json", rec([frame(0.0), frame(0.2), frame(0.4)], sha="cd"))
    checks = [
        (compare(base, same, set()), True, ["3 frames compared: 0 differ"]),
        (compare(base, walker, set()), False, ["2 differ", "frame.walker.position[]: 1 frames", "frame.walker: 1 frames"]),
        (compare(base, walker, {"walker"}), True, ["(leaving out walker): 0 differ"]),
        (compare(base, aid, {"walker"}), False, ["frame.people[].withAid: 1 frames", "t 0.2: frame.people[0].withAid: false against true"]),
        (compare(base, short_, set()), False, ["frame count 3 against 2", "2 frames compared: 0 differ"]),
        (compare(base, spec, set()), False, ['header spec.modelSha256: "ab" against "cd"']),
        (compare(base, aid, {"walker"}, detail=True), False, [
            f"t 0.2: {base}: people [? None LyingInBed withAid=False] walker [1.0, 2.0] +- 0.1 state LyingInBed 0.9",
            f"t 0.2: {aid}: people [? None LyingInBed withAid=True] walker [1.0, 2.0] +- 0.1 state LyingInBed 0.9"]),
        (compare(base, aid, {"walker"}, show=(0.3, 0.5)), False, [
            "every frame from t 0.3 to 0.5", f"t 0.4: {base}: people [? None LyingInBed withAid=False]", f"t 0.4: {aid}: people"]),
    ]
    text = "\n".join(compare(base, aid, {"walker"}, show=(0.3, 0.5))[1]).split("every frame from")[1]
    if "t 0.2:" in text or "t 0.0:" in text:
        raise SystemExit(f"perc_diff self-test: --show lists frames outside its window:\n{text}")
    for k, ((ok, lines), want_ok, want) in enumerate(checks):
        text = "\n".join(lines)
        if ok != want_ok:
            raise SystemExit(f"perc_diff self-test {k}: identical={ok}, want {want_ok}:\n{text}")
        for w in want:
            if w not in text:
                raise SystemExit(f"perc_diff self-test {k}: lacks {w!r}:\n{text}")
    if main([base, same, base, aid]) != 1 or main([base, same]) != 0 or main([base]) != 2:
        raise SystemExit("perc_diff self-test: exit codes")
    print(f"perc_diff self-test: OK ({d})")


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test()
    else:
        sys.exit(main(sys.argv[1:]))
