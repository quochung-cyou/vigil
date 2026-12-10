"""CAUCAFall for the real-video plan (docs/results/perception_realvideo_preregistration.md RV.2.1, row R2): a side
prepared as the product's input, and its check.

A prepared side is a folder below perception/real/caucafall/ (or code/target-*/): frames.u8 (320 x 180 grey frames
back to back), index.jsonl (one row per frame, RV.2.1's fields) and prepared.json ({"dataset": "CAUCAFall",
"c1_items_sha256", "fit", "subjects", "frames_sha256", "index_sha256"}).

    python -I perception/real_caucafall.py prepare --c1 C1.json --root ROOT --split caucafall_split.json --subjects LIST [--fit pillarbox|centre-crop] --out DIR
    python -I perception/real_caucafall.py --check DIR --c1 C1.json [--out-json FILE]

`prepare` (RV.2.1 "Preparation"; written on the development subjects' folders after PINS, RV.6 step 4):
- ROOT is the given download folder; caucafall_files.py's layout rule (Amendment 2) finds the subject folders. LIST
  is subject-NN names of one side of the split only. C1 must be valid (c1.py `load`): its items at least on the
  development side, the complete file on the test side; once its outcomes exist, --fit must be C1's fit.
- Kinds: each activity folder's kind by C1's two patterns (caucafall_files.kind_of); a folder matching both stops it.
  It refuses when the patterns' development matches are not C1's listed dev_videos (caucafall_files.dev_kind_errors),
  whichever side it prepares.
- Frames: caucafall_files.sources, the .png frames with a label file of the same stem and nothing else; the .avi is
  never opened. A frame without a label of its stem is never a row, so C1's unlabelled must be not_scored (Amendment
  3). A frame's number k is every digit of its file name, in order ("name_digits"; "cds5-00001" is 500001), or its
  place in name order from 0 ("sorted_index"; Amendment 3). Rows go in k order; two frames of a video with one k stop
  it. t = (k - k0) / f, k0 "first" being the video's lowest k.
- Labels, the dataset's YOLO lines "class cx cy w h" (the box's centre and size as shares of the frame): a file with
  no line is C1's empty_label; one line gives the frame's raw_label (its class) and its box. raw_label maps by C1's
  label_map: floor 1, not_floor -1, ambiguous 0. A class the map does not hold, a line that is not a class and four
  numbers in 0..1, or a file of more than one line stops it (Amendment 3).
- A fall video's first frame mapped to floor gives first_floor_t, its t plus C1's offset_s; the frames within C1's
  onset window around that frame's t, ends included (Amendment 3), are not scored. No frame mapped to floor leaves
  first_floor_t null. No other video has one. Every frame of a video C1 excludes is not scored.
- Conversion: PIL "L" (ITU-R 601-2 luma). pillarbox: the frame resized bilinear to 180 rows at its own aspect, then
  centred on black in 320 x 180 (Amendment 3). centre-crop: the central 16:9 band (round(w * 9 / 16) rows from
  (h - band) // 2), resized bilinear to 320 x 180, as perception/real_urfall.py takes UR Fall's. Each box is mapped
  into the 320 x 180 frame and not clipped (the preparation check counts the boxes wholly inside).
- Lighting, read on the frame's own RGB: ir when the three channels agree within 1 grey level on at least 99 % of the
  pixels [D], else colour. A frame whose alpha is 255 everywhere (an RGBA frame, or one whose file declares a
  transparency) is treated as opaque and accepted; any alpha below 255 stops it (Amendment 3).
- It stops on frames of more than one size, on a frame or label it cannot read, and on a video that keeps no labelled
  frame while C1 does not exclude it; every frame is read, its size and alpha checked, before anything is written. It
  refuses a C1 under which a development video keeps no scored frame unless C1 excludes that video.
- It writes frames.u8, index.jsonl and prepared.json into a new folder, only below perception/real/ or code/target-*/
  (safe_out.py), and prints counts and sha256s. On the test side no refusal names a video or a file, only its subject
  (Amendment 3), and a read error's own text, which may name the file, is left out.

It takes C1 through c1.py `for_set`: the file whose items prepared the side (its items alone on the development side,
RV.6 step 5; the complete file on the test side, step 11). On the test side `for_set` first refuses any index.jsonl or
frames.u8 that is not the file prepared.json names, before a row is read. Then the rows are checked as vigil_realdata
checks them (each label 1, -1 or 0 with "scored" = label != 0; one subject, activity, kind and first_floor_t per
video; a first on-the-floor time on fall videos only; times rising; "boxes" a list of [x0, y0, x1, y1]), and their
subjects must be prepared.json's. It prints counts and sha256s only, never a video:
- every side: each subject's videos by kind, and how many of those not kneeling are scored (RV.2.1 "Scored videos": a
  video needs a scored frame, a fall video also a first on-the-floor frame);
- the development side: the preparation check's numbers for the side's fit, over every box of its rows (RV.2.1: (a)
  whole, the share of boxes wholly inside the 320 x 180 frame; (b) seen, the boxes' median area inside the frame as a
  share of it). With `--out-json`, and only on the four development subjects, they are written as RV.11's prep-check
  output (schema "vigil-realvideo-prep-check-v1", c1.py SOURCE_FORMATS), never over a file that exists;
- the test side: RV.2.1's "enough test videos, and the right kinds", per subject. It needs the six test subjects of
  the split, ten videos each. The kinds: each must have exactly 5 fall and 1 kneeling video
  (caucafall_files.test_kind_errors). The scored videos: at least 5 of the 6 must keep at least 7 scored videos of the
  9 not kneeling [D]. A subject below 7 stays in the scoring: the count selects nothing.

Exit 0: the check passes; 1: refused (a fault, nothing judged); 2: RV.2.1's stop, before the test (the test is not
spent, the test subjects stay sealed, and the engineering review decides).
"""

import argparse
import hashlib
import json
import math
import re
import statistics
import sys
from pathlib import Path

import numpy as np
from PIL import Image

REALGAP = Path(__file__).resolve().parents[1] / "tools" / "perception" / "realgap"
sys.path.insert(0, str(REALGAP))

import c1 as c1mod  # noqa: E402
import caucafall_files  # noqa: E402
import safe_out  # noqa: E402
import split as splitmod  # noqa: E402

W, H = 320, 180
KINDS = ("fall", "activity", "kneeling")
LIGHTING = ("ir", "colour")
# RV.2.1's rules that leave a video unscored, by their names there (vigil_realdata's realdata.rs, the same words).
NO_SCORED_FRAME = "no scored frame"
NO_FIRST_FLOOR = "no first on-the-floor frame"
# RV.2.1's "enough test videos": ten activity folders per subject (the layout rule), at least SCORED_MIN of the nine
# not kneeling scored [D] in at least SUBJECTS_MIN of the six test subjects.
VIDEOS_PER_SUBJECT = caucafall_files.N_ACTIVITIES
SCORED_MIN = 7
SUBJECTS_MIN = 5
PREP_CHECK_SCHEMA = c1mod.SOURCE_FORMATS["prep_check"]["schema"]
# The preparation (RV.2.1).
FITS = ("pillarbox", "centre-crop")
LABEL_OF = {"floor": 1, "not_floor": -1, "ambiguous": 0}  # C1's label_map values
EMPTY_OF = {"not_scored": 0, "not_floor": -1}  # C1's empty_label
LIGHT_TOLERANCE = 1  # grey levels the three channels may differ by on an infrared frame [D]
LIGHT_SHARE = 0.99  # the share of pixels within it [D]


class Stop(Exception):
    """RV.2.1's stop before the test."""


def refuse(msg: str):
    raise SystemExit(f"refused: {msg}")


def test_subjects() -> list[str]:
    return sorted(splitmod.make_caucafall_split()["test"])


def read_rows(set_dir: Path) -> list[dict]:
    rows = []
    for k, line in enumerate((set_dir / "index.jsonl").read_text().splitlines()):
        if line.strip():
            try:
                rows.append(json.loads(line))
            except ValueError as e:
                refuse(f"index.jsonl line {k + 1}: {e}")
    return rows


def is_number(v) -> bool:
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)


def row_errors(i: int, r: dict) -> list[str]:
    """One index row against RV.2.1's fields."""
    at = f"index row {i}"
    need = ("subject", "sequence", "activity", "kind", "frame", "t", "label", "scored", "first_floor_t", "boxes", "lighting", "raw_label")
    missing = [k for k in need if k not in r]
    if missing:
        return [f"{at}: no {', '.join(missing)}"]
    err = []
    if not all(isinstance(r[k], str) for k in ("subject", "sequence", "activity")) or r["sequence"] != f"{r['subject']}/{r['activity']}":
        err.append(f"{at}: sequence {r['sequence']!r} is not subject/activity")
    if r["kind"] not in KINDS:
        err.append(f"{at}: kind {r['kind']!r} is not one of {KINDS}")
    if not (isinstance(r["frame"], int) and not isinstance(r["frame"], bool) and r["frame"] >= 0) or not is_number(r["t"]):
        err.append(f"{at}: frame {r['frame']!r} or t {r['t']!r} is not a frame number and a time")
    label = r["label"]
    if not (isinstance(label, int) and not isinstance(label, bool) and label in (-1, 0, 1)) or r["scored"] is not (label != 0):
        err.append(f"{at}: label {r['label']!r} with scored {r['scored']!r}")
    if r["first_floor_t"] is not None and not is_number(r["first_floor_t"]):
        err.append(f"{at}: first_floor_t {r['first_floor_t']!r} is not a time or null")
    if r["lighting"] not in LIGHTING:
        err.append(f"{at}: lighting {r['lighting']!r} is not one of {LIGHTING}")
    boxes = r["boxes"]
    if not isinstance(boxes, list) or not all(isinstance(b, list) and len(b) == 4 and all(is_number(x) for x in b) and b[0] < b[2] and b[1] < b[3] for b in boxes):
        err.append(f"{at}: boxes are not a list of [x0, y0, x1, y1] with x0 < x1 and y0 < y1")
    return err


def videos(rows: list[dict]) -> dict[str, dict]:
    """Each video (sequence) by name: its subject, activity, kind, first_floor_t and rows in file order, refused as
    vigil_realdata refuses (realdata.rs `caucafall_videos`)."""
    errs = [e for i, r in enumerate(rows) for e in row_errors(i, r)]
    if errs:
        refuse("; ".join(errs[:5]) + (f"; and {len(errs) - 5} more" if len(errs) > 5 else ""))
    by: dict[str, dict] = {}
    for i, r in enumerate(rows):
        v = by.setdefault(r["sequence"], {"subject": r["subject"], "activity": r["activity"], "kind": r["kind"], "first_floor_t": r["first_floor_t"], "rows": []})
        if (r["subject"], r["activity"], r["kind"], r["first_floor_t"]) != (v["subject"], v["activity"], v["kind"], v["first_floor_t"]):
            refuse(f"index row {i}: {r['sequence']}'s rows differ in subject, activity, kind or first_floor_t")
        if v["rows"] and r["t"] <= v["rows"][-1]["t"]:
            refuse(f"index row {i}: {r['sequence']}'s times do not rise ({r['t']} after {v['rows'][-1]['t']})")
        v["rows"].append(r)
    for name, v in by.items():
        if v["kind"] != "fall" and v["first_floor_t"] is not None:
            refuse(f"{name}: a {v['kind']} video with a first on-the-floor time; only a fall video has one (RV.2.1)")
    return by


def not_scored(v: dict) -> str | None:
    """The rule that leaves a video unscored, None if it is scored (RV.2.1; realdata.rs `Video::not_scored`)."""
    if not any(r["scored"] for r in v["rows"]):
        return NO_SCORED_FRAME
    if v["kind"] == "fall" and v["first_floor_t"] is None:
        return NO_FIRST_FLOOR
    return None


def per_subject(vids: dict[str, dict], subjects: list[str]) -> dict[str, dict]:
    """Each subject's counts: its videos by kind, and of those not kneeling, how many and how many scored."""
    out = {}
    for s in subjects:
        mine = [v for v in vids.values() if v["subject"] == s]
        by_kind = {k: sorted(v["activity"] for v in mine if v["kind"] == k) for k in KINDS}
        rest = [v for v in mine if v["kind"] != "kneeling"]
        out[s] = {"videos": len(mine), "by_kind": by_kind, "not_kneeling": len(rest), "scored": sum(not_scored(v) is None for v in rest)}
    return out


def enough_test_videos(counts: dict[str, dict]) -> list[str]:
    """RV.2.1's two stops on the test side's per-subject counts: the kinds, then the scored videos. Empty: none."""
    found = {s: c["by_kind"] | {"both": []} for s, c in counts.items()}
    stops = [f"the kinds: {e}" for e in caucafall_files.test_kind_errors(found, sorted(counts))]
    kept = sum(c["scored"] >= SCORED_MIN for c in counts.values())
    if kept < SUBJECTS_MIN:
        stops.append(f"the scored videos: {kept} of the {len(counts)} test subjects keep at least {SCORED_MIN} scored videos of the {VIDEOS_PER_SUBJECT - 1} not kneeling, fewer than {SUBJECTS_MIN}")
    return stops


def prep_check(rows: list[dict]) -> dict:
    """The preparation check's numbers over every box of the rows (RV.2.1): how many, the share wholly inside the
    frame, and the median of each box's area inside the frame as a share of the frame."""
    boxes = [b for r in rows for b in r["boxes"]]
    if not boxes:
        refuse("the rows hold no box: the preparation check has nothing to count")
    whole = sum(x0 >= 0 and y0 >= 0 and x1 <= W and y1 <= H for x0, y0, x1, y1 in boxes) / len(boxes)
    inside = [max(0.0, min(x1, W) - max(x0, 0)) * max(0.0, min(y1, H) - max(y0, 0)) / (W * H) for x0, y0, x1, y1 in boxes]
    return {"boxes": len(boxes), "whole": whole, "median_area": statistics.median(inside)}


def check(set_dir: Path, c1_path, out_json: Path | None) -> tuple[list[str], list[str]]:
    """The check's printed lines, and RV.2.1's stops (test side only); SystemExit on a refusal."""
    p = set_dir / "prepared.json"
    if not p.is_file():
        refuse(f"{set_dir} has no prepared.json: not a prepared CAUCAFall side")
    prep = json.loads(p.read_text())
    if prep.get("dataset") != "CAUCAFall":
        refuse(f"{set_dir}: prepared.json does not name CAUCAFall")
    dev = c1mod.development_side(prep)
    if not dev and any(s in c1mod.DEV for s in prep.get("subjects") or []):
        refuse(f"{set_dir} holds subjects of both sides: {prep.get('subjects')}")
    if out_json is not None and sorted(prep.get("subjects") or []) != list(c1mod.DEV):
        refuse(f"--out-json writes the preparation check of the four development subjects {list(c1mod.DEV)} (RV.11); this side holds {prep.get('subjects')}")
    if out_json is not None and Path(out_json).exists():
        refuse(f"{out_json} exists; --out-json writes a new file only")
    doc = c1mod.for_set(c1_path, set_dir, complete=not dev)
    rows = read_rows(set_dir)
    size = (set_dir / "frames.u8").stat().st_size
    if size != len(rows) * W * H:
        refuse(f"{size} bytes of frames for {len(rows)} index rows")
    vids = videos(rows)
    subjects = sorted({v["subject"] for v in vids.values()})
    if subjects != sorted(prep.get("subjects") or []):
        refuse(f"the index's subjects {subjects} are not prepared.json's {prep.get('subjects')}")
    side = "development" if dev else "test"
    lines = [
        f"CAUCAFall, {side} side: {len(subjects)} subjects, {len(vids)} videos, {len(rows)} frames; C1 items {doc['items_sha256']}, fit {prep.get('fit')}",
        f"index.jsonl sha256 {c1mod.file_sha256(set_dir / 'index.jsonl')}, prepared.json names {prep.get('index_sha256')}",
        f"frames.u8 sha256 {c1mod.file_sha256(set_dir / 'frames.u8')}, prepared.json names {prep.get('frames_sha256')}",
    ]
    counts = per_subject(vids, subjects)
    for s, c in counts.items():
        k = c["by_kind"]
        lines.append(f"{s}: {c['videos']} videos, {len(k['fall'])} fall, {len(k['kneeling'])} kneeling, {len(k['activity'])} activity; {c['scored']} of the {c['not_kneeling']} not kneeling scored")
    if dev:
        pc = prep_check(rows)
        lines.append(f"the preparation check ({prep.get('fit')}): {pc['boxes']} boxes, {pc['whole']:.4f} wholly inside (needs {c1mod.WHOLE_MIN}), median area {pc['median_area']:.4f} of the frame (needs {c1mod.AREA_MIN})")
        if out_json is not None:
            out = safe_out.check(out_json)
            src = {"schema": PREP_CHECK_SCHEMA, "c1_items_sha256": doc["items_sha256"], "fit": prep.get("fit"), "subjects": list(c1mod.DEV), "prep_check": pc}
            sha = caucafall_files.write_once(out, src)
            lines.append(f"wrote {out}, sha256 {sha}")
        return lines, []
    if subjects != test_subjects():
        refuse(f"the test side's counts need the six test subjects {test_subjects()}; this side holds {subjects}")
    short = [s for s, c in counts.items() if c["videos"] != VIDEOS_PER_SUBJECT]
    if short:
        refuse(f"{', '.join(short)}: not {VIDEOS_PER_SUBJECT} videos in the index (each subject folder holds {VIDEOS_PER_SUBJECT} activities, RV.2.1's layout rule)")
    return lines, enough_test_videos(counts)


class Place:
    """Where a refusal points: the whole path on the development side, the subject alone on the test side."""

    def __init__(self, test_side: bool):
        self.test_side = test_side

    def __call__(self, subject: str, activity: str = "", name: str = "") -> str:
        if self.test_side:
            return f"{subject} (a test subject: no video or file is named)"
        return "/".join(x for x in (subject, activity, name) if x)


def frame_number(stem: str, rule: str, place: int) -> int | None:
    """A frame's number by C1's time.frame_number: the digits of its file name, or its place in name order from 0."""
    if rule == "sorted_index":
        return place
    digits = re.sub(r"\D", "", stem)
    return int(digits) if digits else None


def read_label(text: str) -> tuple[str, tuple[float, float, float, float] | None] | str:
    """A YOLO label file: (raw_label, the box as (cx, cy, w, h) shares of the frame); ("", None) for no line; or the
    reason it is not one class and four numbers in 0..1 on one line."""
    lines = [ln.split() for ln in text.splitlines() if ln.strip()]
    if not lines:
        return "", None
    if len(lines) > 1:
        return f"{len(lines)} lines, not one"
    toks = lines[0]
    if len(toks) != 5:
        return f"{len(toks)} values on its line, not a class and four numbers"
    try:
        box = tuple(float(x) for x in toks[1:])
    except ValueError:
        return "a box value that is not a number"
    if not all(math.isfinite(x) and 0.0 <= x <= 1.0 for x in box):
        return "a box value outside 0..1"
    return toks[0], box


class Geometry:
    """One frame size's conversion to the product's 320 x 180 input under a fit, and its box map."""

    def __init__(self, size: tuple[int, int], fit: str):
        w, h = size
        self.size, self.fit = size, fit
        if fit == "pillarbox":
            self.inner = round(w * H / h)
            if self.inner > W:
                refuse(f"a {w} x {h} frame is wider than 16:9: a pillarbox cannot hold it")
            self.x0 = (W - self.inner) // 2
            self.sx, self.sy, self.top = self.inner / w, H / h, 0.0
        else:
            self.band = round(w * 9 / 16)
            if self.band > h:
                refuse(f"a {w} x {h} frame is wider than 16:9: it has no 16:9 band to crop")
            self.top = (h - self.band) // 2
            self.x0, self.sx, self.sy = 0, W / w, H / self.band

    def frame(self, img: Image.Image) -> np.ndarray:
        grey = img.convert("L")
        if self.fit == "pillarbox":
            out = Image.new("L", (W, H), 0)
            out.paste(grey.resize((self.inner, H), Image.BILINEAR), (self.x0, 0))
        else:
            w, _ = self.size
            out = grey.crop((0, self.top, w, self.top + self.band)).resize((W, H), Image.BILINEAR)
        return np.asarray(out, dtype=np.uint8)

    def box(self, yolo: tuple[float, float, float, float]) -> list[float]:
        """A YOLO box (shares of the source frame) as [x0, y0, x1, y1] pixels of the 320 x 180 frame, unclipped."""
        w, h = self.size
        cx, cy, bw, bh = yolo
        x0, y0, x1, y1 = (cx - bw / 2) * w, (cy - bh / 2) * h, (cx + bw / 2) * w, (cy + bh / 2) * h
        return [x0 * self.sx + self.x0, (y0 - self.top) * self.sy, x1 * self.sx + self.x0, (y1 - self.top) * self.sy]


def transparent(img: Image.Image) -> bool:
    """Any alpha below 255 (Amendment 3): the frame's alpha band, or a transparency its file declares (a palette's
    or a colour key's), read as RGBA. A frame whose alpha is 255 everywhere is opaque."""
    if "A" not in img.getbands() and "transparency" not in img.info:
        return False
    return img.convert("RGBA").getchannel("A").getextrema()[0] < 255


def unreadable(place: Place, subject: str, activity: str, name: str, e: Exception):
    """A frame, label or video folder that cannot be read: refused. On the test side the error's own text, which may
    name the file, is left out."""
    detail = "" if place.test_side else f" ({type(e).__name__}: {e})"
    refuse(f"{place(subject, activity, name)}: a file that cannot be read{detail}")


def lighting(img: Image.Image) -> str:
    """ir when the three channels agree within LIGHT_TOLERANCE on at least LIGHT_SHARE of the pixels, else colour."""
    a = np.asarray(img.convert("RGB"), dtype=np.int16)
    spread = np.maximum(np.maximum(np.abs(a[..., 0] - a[..., 1]), np.abs(a[..., 1] - a[..., 2])), np.abs(a[..., 0] - a[..., 2]))
    return "ir" if (spread <= LIGHT_TOLERANCE).mean() >= LIGHT_SHARE else "colour"


def side_of(subjects: list[str], split: dict) -> str:
    """The one side LIST's subjects are on; refused for a name not in the split, a name twice, or both sides."""
    if not subjects:
        refuse("--subjects names no subject")
    if len(set(subjects)) != len(subjects):
        refuse("--subjects names a subject twice")
    sides = {("dev" if s in split["dev"] else "test" if s in split["test"] else None) for s in subjects}
    if None in sides:
        refuse(f"--subjects: {[s for s in subjects if s not in split['dev'] + split['test']]} are not CAUCAFall subjects of the split")
    if len(sides) > 1:
        refuse("--subjects holds subjects of both sides; a side is prepared alone")
    return sides.pop()


def video_rows(act: Path, subject: str, kind: str, items: dict, excluded: bool, place: Place) -> tuple[list[dict], list[Path]]:
    """One activity folder's index rows (without lighting and boxes mapped yet) and their frames, in k order."""
    try:
        pairs, _ = caucafall_files.sources(act)
    except OSError as e:
        unreadable(place, subject, act.name, "", e)
    pairs.sort(key=lambda pt: pt[0].name)  # name order (Amendment 3): the frames' file names, not their stems
    time = items["time"]
    numbered = []
    for i, (png, txt) in enumerate(pairs):
        k = frame_number(png.stem, time["frame_number"], i)
        if k is None:
            refuse(f"{place(subject, act.name, png.name)}: no digits in the frame's name (C1 time.frame_number)")
        numbered.append((k, png, txt))
    numbered.sort(key=lambda x: x[0])
    ks = [k for k, _, _ in numbered]
    if len(set(ks)) != len(ks):
        refuse(f"{place(subject, act.name)}: two frames with one number k")
    k0 = (ks[0] if ks else 0) if time["k0"] == "first" else time["k0"]
    rows, frames = [], []
    for k, png, txt in numbered:
        try:
            text = txt.read_text(encoding="utf-8")
        except (OSError, ValueError) as e:  # ValueError: a file that is not UTF-8
            unreadable(place, subject, act.name, txt.name, e)
        got = read_label(text)
        if isinstance(got, str):
            refuse(f"{place(subject, act.name, txt.name)}: a label file with {got} (RV.2.1's YOLO lines)")
        raw, yolo = got
        if raw == "":
            label = EMPTY_OF[items["empty_label"]]
        elif raw in items["label_map"]:
            label = LABEL_OF[items["label_map"][raw]]
        else:
            refuse(f"{place(subject, act.name, txt.name)}: the label value {raw!r} is not in C1's label_map")
        rows.append({"subject": subject, "sequence": f"{subject}/{act.name}", "activity": act.name, "kind": kind, "frame": k, "t": (k - k0) / time["fps"], "label": label, "raw_label": raw, "yolo": yolo})
        frames.append(png)
    floor_t = next((r["t"] for r in rows if r["raw_label"] and items["label_map"].get(r["raw_label"]) == "floor"), None) if kind == "fall" else None
    before, after = items["excluded"]["onset_window_s"]
    for r in rows:
        r["first_floor_t"] = None if floor_t is None else floor_t + items["first_floor"]["offset_s"]
        if excluded or (floor_t is not None and floor_t - before <= r["t"] <= floor_t + after):
            r["label"] = 0
        r["scored"] = r["label"] != 0
    return rows, frames


def prepare(c1_path: Path, root: Path, split_path: Path, subjects: list[str], fit: str, out: Path) -> list[str]:
    """RV.2.1's preparation of one side (module doc); the lines it prints."""
    split = caucafall_files.load_split(split_path)
    side = side_of(subjects, split)
    test_side = side == "test"
    doc = c1mod.load(c1_path, complete=test_side)
    items = doc["items"]
    if items["unlabelled"] != "not_scored":
        refuse(f"C1's unlabelled is {items['unlabelled']}: Amendment 3 fixes it as not_scored, as a frame without a label of its stem is never a row")
    if doc["outcomes"] is not None and doc["outcomes"]["fit"] != fit:
        refuse(f"--fit {fit}: C1 chose {doc['outcomes']['fit']}")
    if fit not in FITS:
        refuse(f"--fit {fit}: one of {FITS}")
    place = Place(test_side)
    out = safe_out.check(out)
    if out.exists():
        refuse(f"{out} exists; a side is prepared into a new folder only")
    try:
        found = caucafall_files.kinds(root, items, split["dev"])
        _, _, dirs, _ = caucafall_files.layout(root)
    except caucafall_files.Refused as e:
        refuse(f"the download's layout: {e}")
    dev_err = caucafall_files.dev_kind_errors(found, items, split["dev"])
    if dev_err:
        refuse("the patterns' development matches are not C1's listed dev_videos: " + "; ".join(dev_err))
    excluded = {(v["subject"], v["activity_folder"]) for v in items["excluded"]["videos"]}
    by_subject = {f"subject-{n:02d}": d for n, d in dirs.items()}
    videos = []
    for subject in sorted(subjects):
        for act in (p for p in caucafall_files.entries(by_subject[subject]) if p.is_dir()):
            kind = caucafall_files.kind_of(act.name, items["falls"]["activity_folder_glob"], items["kneeling"]["activity_folder_glob"])
            if kind == "both":
                refuse(f"{place(subject, act.name)}: an activity folder matching both of C1's patterns")
            is_excluded = (subject, act.name) in excluded
            rows, frames = video_rows(act, subject, kind, items, is_excluded, place)
            if not rows and not is_excluded:
                refuse(f"{place(subject, act.name)}: a video with no labelled frame, and C1 does not exclude it")
            if not test_side and rows and not any(r["scored"] for r in rows) and not is_excluded:
                refuse(f"C1 leaves {subject}/{act.name} no scored frame and does not exclude it (RV.2.1)")
            videos.append((rows, frames))
    # Every frame read whole, its size and alpha checked, before anything is written: a stop writes nothing.
    size = None
    for rows, frames in videos:
        for r, png in zip(rows, frames):
            try:
                with Image.open(png) as img:
                    img.load()
                    got, clear = img.size, not transparent(img)
            except Exception as e:  # PIL raises more than OSError on a damaged file; a refusal (SystemExit) is not caught
                unreadable(place, r["subject"], r["activity"], png.name, e)
            if size is None:
                size = got
            elif got != size:
                refuse(f"{place(r['subject'], r['activity'], png.name)}: a {got[0]} x {got[1]} frame among {size[0]} x {size[1]} ones")
            if not clear:
                refuse(f"{place(r['subject'], r['activity'], png.name)}: a frame with transparency")
    if size is None:
        refuse("no labelled frame to prepare")
    geometry = Geometry(size, fit)
    out.mkdir(parents=True)
    fh, ih = hashlib.sha256(), hashlib.sha256()
    n = 0
    with open(out / "frames.u8", "xb") as ff, open(out / "index.jsonl", "x", encoding="utf-8") as fi:
        for rows, frames in videos:
            for r, png in zip(rows, frames):
                try:
                    with Image.open(png) as img:
                        img.load()
                        data = geometry.frame(img).tobytes()
                        light = lighting(img)
                except Exception as e:  # as in the first pass
                    unreadable(place, r["subject"], r["activity"], png.name, e)
                ff.write(data)
                fh.update(data)
                row = {k: r[k] for k in ("subject", "sequence", "activity", "kind", "frame", "t", "label", "scored", "first_floor_t")}
                row["boxes"] = [] if r["yolo"] is None else [geometry.box(r["yolo"])]
                row["lighting"], row["raw_label"] = light, r["raw_label"]
                line = json.dumps(row) + "\n"
                fi.write(line)
                ih.update(line.encode("utf-8"))
                n += 1
    prepared = {"dataset": "CAUCAFall", "c1_items_sha256": doc["items_sha256"], "fit": fit, "subjects": sorted(subjects), "frames_sha256": fh.hexdigest(), "index_sha256": ih.hexdigest()}
    with open(out / "prepared.json", "x", encoding="utf-8") as f:
        f.write(json.dumps(prepared, indent=1) + "\n")
    return [
        f"prepared {len(subjects)} {side} subjects, {len(videos)} videos, {n} frames, fit {fit}, into {out}",
        f"frames.u8 sha256 {prepared['frames_sha256']}; index.jsonl sha256 {prepared['index_sha256']}",
    ]


def main(argv: list[str]) -> int:
    if argv[:1] == ["prepare"]:
        pp = argparse.ArgumentParser(prog="real_caucafall.py prepare", description="RV.2.1's preparation of one side")
        pp.add_argument("--c1", type=Path, required=True)
        pp.add_argument("--root", type=Path, required=True)
        pp.add_argument("--split", type=Path, required=True)
        pp.add_argument("--subjects", required=True, help="comma-separated subject-NN of one side")
        pp.add_argument("--fit", default="pillarbox", choices=FITS)
        pp.add_argument("--out", type=Path, required=True)
        p = pp.parse_args(argv[1:])
        for line in prepare(p.c1, p.root, p.split, [s.strip() for s in p.subjects.split(",") if s.strip()], p.fit, p.out):
            print(line)
        return 0
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--check", type=Path, required=True, metavar="DIR", help="a prepared CAUCAFall side")
    ap.add_argument("--c1", type=Path, help="Amendment C1's file (RV.11)")
    ap.add_argument("--out-json", type=Path, help="the development side's preparation check, RV.11's prep-check output")
    a = ap.parse_args(argv)
    lines, stops = check(a.check, a.c1, a.out_json)
    for line in lines:
        print(line)
    if stops:
        for s in stops:
            print(f"stop: {s}")
        print("RV.2.1: the plan stops before the test; the test is not spent, the test subjects stay sealed, and the engineering review decides")
        return 2
    if not c1mod.development_side(json.loads((a.check / "prepared.json").read_text())):
        print("RV.2.1's counts pass: enough test videos, and the right kinds")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
