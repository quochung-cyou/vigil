"""CAUCAFall's download, before any look: its layout checked and its files pinned by sha256 (RV.2.1, RV.6 step 4).

It opens files as bytes only, to hash them: it decodes no image or video,
reads no label file as text, and prints no name below a subject folder, only
counts and sizes per side of the split.

The layout rule (`layout`), applied to the unpacked download:
- `__MACOSX` folders, anywhere, are left out: never counted, hashed or pinned;
- ROOT is the given folder, or, while the folder holds exactly one folder and
  besides it only regular files of which none is an archive, that one folder
  (an archive's wrapper folder), as often as that holds; the regular files
  passed on the way are documentation (RV.11.1, Amendment 2);
- ROOT holds exactly ten folders, each name holding exactly one number, the
  numbers 1 ... 10 (the dataset's subject numbers), and besides them only
  regular files (the documentation, or per-subject archives);
- each subject folder holds exactly 10 folders (its activities), by count only;
- no symlink anywhere.
Otherwise it writes nothing and exits 2: nothing has been opened, so the plan
stops for a dated amendment of this rule before any look (RV.6 step 4).

    python -I caucafall_files.py unpack ROOT
        nested per-subject archives first: each ROOT-level .zip whose name holds
        one number 1-10 is unpacked in place, into a folder of its stem, if no
        such folder exists. A single folder holding everything inside the
        archive (its own wrapper) is stripped. Members with absolute paths, ".."
        parts or symlink bits are refused, `__MACOSX/` members skipped. Archives
        are kept.
    python -I caucafall_files.py pin ROOT --split caucafall_split.json --out PINS.json --test-rows ROWS.json
        PINS.json, the committed pin list: the layout's wrapper path (relative),
        the documentation's files one by one (path below the given folder, as
        it may lie above ROOT; size, sha256), the development subjects' files
        one by one (path below ROOT, size, sha256, subject), and for the test subjects only their
        file count, total bytes and one sha256 over their sorted lines
        "path<TAB>size<TAB>sha256<LF>" (`digest`). ROWS.json, the test
        subjects' rows one by one, must lie below code/target-*/ (safe_out.py)
        and is read by nothing before RV.6 step 11. The test side's total file
        count is printed: an aggregate (it gives the mean clip length over 60
        videos, not any one clip's).
    python -I caucafall_files.py verify ROOT --split caucafall_split.json --pins PINS.json --test-rows ROWS.json
        step 11: ROWS.json against PINS.json's digest; then the whole download
        hashed again and its pins recomputed, which must equal PINS.json (so an
        added, changed or missing file shows); prints counts only.
    python -I caucafall_files.py kinds ROOT --split caucafall_split.json --c1 C1.json
        RV.6 step 5, right after C1's items: each activity folder's kind by
        C1's two patterns, case-folded, from folder names only (`kinds`). The
        development side is checked first: its matches must be exactly C1's
        listed dev_videos (exit 1 otherwise, with nothing about the test
        subjects computed or printed; the preparer refuses then too, through
        `kind_errors`). Only then are the test subjects' folders listed: each
        must have 5 falls, 1 kneeling video and no folder matching both,
        printed as counts only (exit 2, a stop, otherwise).

`sources(activity_dir)`, the only way the preparer (perception/real_caucafall.py)
finds its frames: the lossless .png frames that have a label file of the same
stem (.txt), in name order. It lists names only and opens nothing; the .avi is
never decoded.
"""

import argparse
import fnmatch
import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath

sys.path.insert(0, str(Path(__file__).resolve().parent))

import c1 as c1mod  # noqa: E402
import safe_out  # noqa: E402
import split as splitmod  # noqa: E402

N_SUBJECTS = 10
N_ACTIVITIES = 10
SKIP = "__MACOSX"
ARCHIVES = (".zip", ".rar", ".7z", ".tar", ".gz", ".tgz")
PINS_SCHEMA = "vigil-realvideo-caucafall-pins-v1"


class Refused(Exception):
    pass


def entries(d: Path) -> list[Path]:
    return [p for p in sorted(d.iterdir()) if p.name != SKIP]


def one_number(name: str) -> int | None:
    nums = re.findall(r"\d+", name)
    return int(nums[0]) if len(nums) == 1 else None


def resolve_root(root: Path) -> tuple[Path, str, list[Path]]:
    """ROOT after wrapper folders (RV.2.1, as Amendment 2 reads it): while the folder holds exactly one folder and
    besides it only regular files of which none is an archive, that one folder. (The folder, its path below the given
    one, '' if none, and the regular files passed on the way: documentation.)"""
    if not root.is_dir() or root.is_symlink():
        raise Refused(f"{root} is not a directory")
    parts: list[str] = []
    passed: list[Path] = []
    while True:
        es = entries(root)
        dirs = [p for p in es if p.is_dir() and not p.is_symlink()]
        files = [p for p in es if p.is_file() and not p.is_symlink()]
        if len(dirs) == 1 and len(files) == len(es) - 1 and not any(p.name.lower().endswith(ARCHIVES) for p in files):
            passed += files
            root = dirs[0]
            parts.append(root.name)
            continue
        return root, "/".join(parts), passed


def subject_dirs(root: Path) -> dict[int, Path]:
    """The ten subject folders by number; Refused (with the reason) if the layout is not exactly that."""
    dirs, other = {}, []
    for p in entries(root):
        if p.is_symlink():
            raise Refused(f"a symlink at the top level: {p.name}")
        if p.is_dir():
            n = one_number(p.name)
            if n is None:
                raise Refused(f"top-level folder {p.name!r} does not hold exactly one number")
            if n in dirs:
                raise Refused(f"subject number {n} twice ({dirs[n].name!r}, {p.name!r})")
            dirs[n] = p
        elif not p.is_file():
            other.append(p.name)
    if other:
        raise Refused(f"top-level entries that are neither folders nor files: {other}")
    if sorted(dirs) != list(range(1, N_SUBJECTS + 1)):
        raise Refused(f"{len(dirs)} top-level folders numbered {sorted(dirs)}, not exactly the ten numbered 1-10")
    for n, d in sorted(dirs.items()):
        acts = [p for p in entries(d) if p.is_dir()]
        if len(acts) != N_ACTIVITIES:
            raise Refused(f"subject-{n:02d} holds {len(acts)} activity folders, not {N_ACTIVITIES}")
    return dirs


def layout(root: Path) -> tuple[Path, str, dict[int, Path], list[Path]]:
    """(ROOT, its path below the given folder, the subject folders by number, the documentation passed above ROOT)."""
    r, wrapper, passed = resolve_root(root)
    return r, wrapper, subject_dirs(r), passed


def archive_subject(p: Path) -> int | None:
    """The subject a ROOT-level archive belongs to (its name holds one number 1-10), else None."""
    if not p.is_file() or not p.name.lower().endswith(ARCHIVES):
        return None
    n = one_number(p.name)
    return n if n is not None and 1 <= n <= N_SUBJECTS else None


def safe_members(z: zipfile.ZipFile) -> list[zipfile.ZipInfo]:
    out = []
    for m in z.infolist():
        parts = PurePosixPath(m.filename).parts
        if parts and parts[0] == SKIP:
            continue
        if m.filename.startswith("/") or ".." in parts or (m.external_attr >> 16) & 0o170000 == 0o120000:
            raise Refused(f"an unsafe member in {Path(z.filename).name}")
        out.append(m)
    return out


def unpack(root: Path) -> list[str]:
    """Unpack the per-subject archives at ROOT level in place; returns the folders made."""
    r, _, _ = resolve_root(root)
    made = []
    for p in entries(r):
        if archive_subject(p) is None:
            continue
        if not p.name.lower().endswith(".zip"):
            raise Refused(f"{p.name}: only .zip archives are unpacked here")
        dest = r / p.name[: -len(".zip")]
        if dest.exists():
            continue
        with zipfile.ZipFile(p) as z:
            members = safe_members(z)
            strip = wrapper_of(members)
            dest.mkdir()
            for m in members:
                parts = PurePosixPath(m.filename).parts[1 if strip else 0 :]
                if not parts:
                    continue  # the wrapper folder's own entry
                target = dest.joinpath(*parts)
                if m.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                    continue
                target.parent.mkdir(parents=True, exist_ok=True)
                with z.open(m) as src, open(target, "xb") as dst:
                    for chunk in iter(lambda: src.read(1 << 20), b""):
                        dst.write(chunk)
        made.append(dest.name)
    return made


def wrapper_of(members: list[zipfile.ZipInfo]) -> bool:
    """Whether every member lies inside one top folder (a wrapper inside the subject's archive), to be stripped."""
    tops = {PurePosixPath(m.filename).parts[0] for m in members if PurePosixPath(m.filename).parts}
    if len(tops) != 1:
        return False
    return all(len(PurePosixPath(m.filename).parts) > 1 or m.is_dir() for m in members)


def sha256(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def files_below(d: Path) -> list[Path]:
    out = []
    for p in sorted(d.rglob("*")):
        rel = p.relative_to(d).parts
        if SKIP in rel:
            continue
        if p.is_symlink():
            raise Refused("a symlink below a subject folder")
        if p.is_dir():
            continue
        if not p.is_file():
            raise Refused("an entry below a subject folder that is neither folder nor file")
        out.append(p)
    return out


def rows(root: Path, split: dict) -> tuple[str, list[dict]]:
    """(wrapper, every pinned file's row): path, bytes, sha256, subject, side. A subject's file (and a per-subject
    archive) has its path below ROOT; a documentation file has its path below the given folder, as it may lie above
    ROOT (Amendment 2)."""
    r, wrapper, dirs, passed = layout(root)
    side = {name: s for s in ("dev", "test") for name in split[s]}
    out = []
    for p in passed:
        out.append({"path": p.relative_to(root).as_posix(), "bytes": p.stat().st_size, "sha256": sha256(p), "subject": None, "side": "doc"})
    for p in entries(r):
        if p.is_file():
            n = archive_subject(p)
            subj = f"subject-{n:02d}" if n else None
            path = p.name if subj else p.relative_to(root).as_posix()
            out.append({"path": path, "bytes": p.stat().st_size, "sha256": sha256(p), "subject": subj, "side": side[subj] if subj else "doc"})
    for n, d in sorted(dirs.items()):
        name = f"subject-{n:02d}"
        for p in files_below(d):
            out.append({"path": p.relative_to(r).as_posix(), "bytes": p.stat().st_size, "sha256": sha256(p), "subject": name, "side": side[name]})
    return wrapper, sorted(out, key=lambda x: x["path"])


def digest(rs: list[dict]) -> str:
    """One sha256 over the sorted lines "path<TAB>bytes<TAB>sha256<LF>", UTF-8."""
    text = "".join(f"{x['path']}\t{x['bytes']}\t{x['sha256']}\n" for x in sorted(rs, key=lambda x: x["path"]))
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def pin_files(wrapper: str, rs: list[dict], split_sha: str) -> tuple[dict, dict]:
    test = [x for x in rs if x["side"] == "test"]
    pins = {
        "schema": PINS_SCHEMA,
        "split_sha256": split_sha,
        "wrapper": wrapper,
        "doc": [x for x in rs if x["side"] == "doc"],
        "dev": [x for x in rs if x["side"] == "dev"],
        "test": {"files": len(test), "bytes": sum(x["bytes"] for x in test), "sha256": digest(test)},
    }
    return pins, {"schema": PINS_SCHEMA + "-test-rows", "test": test}


def kind_of(folder: str, falls_glob: str, kneel_glob: str) -> str:
    """An activity folder's kind by C1's two patterns, case-folded: fall, kneeling, activity, or both (a stop)."""
    f = fnmatch.fnmatchcase(folder.casefold(), falls_glob.casefold())
    k = fnmatch.fnmatchcase(folder.casefold(), kneel_glob.casefold())
    return "both" if f and k else "fall" if f else "kneeling" if k else "activity"


def kinds(root: Path, items: dict, subjects: list[str] | None = None) -> dict[str, dict[str, list[str]]]:
    """Per subject (subject-NN), its activity folders by kind under C1's items: folder names only, nothing opened.
    With `subjects`, only those subjects' folders are listed."""
    _, _, dirs, _ = layout(root)
    out = {}
    for n, d in sorted(dirs.items()):
        if subjects is not None and f"subject-{n:02d}" not in subjects:
            continue
        by: dict[str, list[str]] = {"fall": [], "kneeling": [], "activity": [], "both": []}
        for p in entries(d):
            if p.is_dir():
                by[kind_of(p.name, items["falls"]["activity_folder_glob"], items["kneeling"]["activity_folder_glob"])].append(p.name)
        out[f"subject-{n:02d}"] = by
    return out


def kind_errors(found: dict, items: dict, split: dict) -> tuple[list[str], list[str]]:
    """(development errors, test errors). Development: the patterns' matches must be exactly C1's listed dev_videos,
    and no folder both (New 2; the preparer refuses otherwise). Test: by count only, 5 falls, 1 kneeling, none both."""
    return dev_kind_errors(found, items, split["dev"]), test_kind_errors(found, [s for s in split["test"] if s in found])


def dev_kind_errors(found: dict, items: dict, dev: list[str]) -> list[str]:
    """The development subjects' matches against C1's listed dev_videos, and folders matching both."""
    err = []
    for s in dev:
        for kind, key in (("fall", "falls"), ("kneeling", "kneeling")):
            listed = sorted(v.split("/", 1)[1] for v in items[key]["dev_videos"] if v.split("/", 1)[0] == s)
            if sorted(found[s][kind]) != listed:
                err.append(f"{s}: the {key} pattern matches {sorted(found[s][kind])}, C1 lists {listed}")
        if found[s]["both"]:
            err.append(f"{s}: {found[s]['both']} match both patterns")
    return err


def test_kind_errors(found: dict, test: list[str]) -> list[str]:
    """The test subjects' kinds by count only: 5 falls, 1 kneeling, none both."""
    err = []
    for s in test:
        nf, nk, nb = len(found[s]["fall"]), len(found[s]["kneeling"]), len(found[s]["both"])
        if (nf, nk, nb) != (5, 1, 0):
            err.append(f"{s}: {nf} fall, {nk} kneeling, {nb} both, not 5, 1 and 0")
    return err


def sources(activity_dir: Path) -> tuple[list[tuple[Path, Path]], dict[str, int]]:
    """The .png frames that have a .txt label of the same stem, in name order, and a count of what else is there.
    Lists names only: nothing is opened."""
    by_stem: dict[str, dict[str, Path]] = {}
    other: dict[str, int] = {}
    for p in sorted(activity_dir.iterdir()):
        if p.name == SKIP or p.is_dir():
            continue
        suf = p.suffix.lower()
        if suf in (".png", ".txt"):
            by_stem.setdefault(p.stem, {})[suf] = p
        else:
            other[suf or "(none)"] = other.get(suf or "(none)", 0) + 1
    pairs = [(v[".png"], v[".txt"]) for _, v in sorted(by_stem.items()) if ".png" in v and ".txt" in v]
    other["unlabelled .png"] = sum(1 for v in by_stem.values() if ".png" in v and ".txt" not in v)
    other["label without frame"] = sum(1 for v in by_stem.values() if ".txt" in v and ".png" not in v)
    return pairs, other


def write_once(p: Path, doc: dict) -> str:
    data = (json.dumps(doc, indent=1, ensure_ascii=False) + "\n").encode("utf-8")
    p.write_bytes(data)
    return hashlib.sha256(data).hexdigest()


def load_split(p: Path) -> dict:
    split = splitmod.load(p)
    if split.get("unit") != "subject" or sorted(split["dev"] + split["test"]) != splitmod.CAUCA_SUBJECTS:
        raise SystemExit(f"{p} is not CAUCAFall's subject split")
    return split


def stop(e: Refused) -> int:
    print(f"caucafall_files: STOP, the download's layout is not the one RV.2.1 expects: {e}", file=sys.stderr)
    return 2


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    u = sub.add_parser("unpack")
    u.add_argument("root", type=Path)
    p = sub.add_parser("pin")
    p.add_argument("root", type=Path)
    p.add_argument("--split", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--test-rows", type=Path, required=True)
    v = sub.add_parser("verify")
    v.add_argument("root", type=Path)
    v.add_argument("--split", type=Path, required=True)
    v.add_argument("--pins", type=Path, required=True)
    v.add_argument("--test-rows", type=Path, required=True)
    k = sub.add_parser("kinds")
    k.add_argument("root", type=Path)
    k.add_argument("--split", type=Path, required=True)
    k.add_argument("--c1", type=Path, required=True)
    a = ap.parse_args(argv)
    if a.cmd == "kinds":
        items = c1mod.load(a.c1, complete=False)["items"]
        split = load_split(a.split)
        try:
            dev_found = kinds(a.root, items, split["dev"])  # the development side first, alone
        except Refused as e:
            return stop(e)
        dev_err = dev_kind_errors(dev_found, items, split["dev"])
        if dev_err:  # nothing about the test subjects is computed or printed
            for e in dev_err:
                print(f"development: {e}")
            print("caucafall_files: FAIL, the patterns' development matches are not C1's lists", file=sys.stderr)
            return 1
        test_found = kinds(a.root, items, split["test"])
        for s in split["test"]:  # counts only: no test folder is named
            print(f"{s}: {len(test_found[s]['fall'])} fall, {len(test_found[s]['kneeling'])} kneeling, {len(test_found[s]['activity'])} activity, {len(test_found[s]['both'])} both")
        if test_kind_errors(test_found, split["test"]):
            print("caucafall_files: STOP, a test subject's kinds are not 5 falls and 1 kneeling video", file=sys.stderr)
            return 2
        print("kinds: every development subject's matches are C1's lists; every test subject has 5 falls and 1 kneeling video")
        return 0
    if a.cmd == "unpack":
        try:
            made = unpack(a.root)
        except Refused as e:
            return stop(e)
        print(f"unpacked {len(made)} per-subject archives")
        return 0
    if a.cmd == "pin":
        safe_out.check(a.test_rows)
        for o in (a.out, a.test_rows):
            if o.exists():
                raise SystemExit(f"{o} exists: the pin list is written once")
        split = load_split(a.split)
        try:
            wrapper, rs = rows(a.root, split)
        except Refused as e:
            return stop(e)
        pins, test_rows = pin_files(wrapper, rs, hashlib.sha256(a.split.read_bytes()).hexdigest())
        write_once(a.test_rows, test_rows)
        h = write_once(a.out, pins)
        for s in ("doc", "dev"):
            print(f"{s}: {len(pins[s])} files, {sum(x['bytes'] for x in pins[s])} bytes")
        print(f"test: {pins['test']['files']} files, {pins['test']['bytes']} bytes, digest {pins['test']['sha256']}")
        print(f"{a.out}: sha256 {h}")
        return 0
    pins = json.loads(a.pins.read_text())
    test = json.loads(a.test_rows.read_text())["test"]
    t = pins["test"]
    if (len(test), sum(x["bytes"] for x in test), digest(test)) != (t["files"], t["bytes"], t["sha256"]):
        print("caucafall_files: FAIL, the test rows are not the pinned digest", file=sys.stderr)
        return 1
    split_sha = hashlib.sha256(a.split.read_bytes()).hexdigest()
    if split_sha != pins["split_sha256"]:
        print("caucafall_files: FAIL, the split file is not the pinned one", file=sys.stderr)
        return 1
    try:
        wrapper, rs = rows(a.root, load_split(a.split))  # every file hashed again, so an added, changed or missing file shows
    except Refused as e:
        return stop(e)
    now, now_rows = pin_files(wrapper, rs, split_sha)
    if now["test"] != t:
        print(f"caucafall_files: FAIL, the download's test side is not its pins ({now['test']['files']} files now, {t['files']} pinned)", file=sys.stderr)
        return 1
    if (now["doc"], now["dev"], now["wrapper"]) != (pins["doc"], pins["dev"], pins["wrapper"]):
        print("caucafall_files: FAIL, the download's documentation or development side is not its pins", file=sys.stderr)
        return 1
    print(f"download verified against its pins: test {t['files']} files, {t['bytes']} bytes, digest {t['sha256']}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
