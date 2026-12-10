"""Sealed development / test splits of the real sets (REALVIDEO, 2026-11-28).

UR Fall (written 2026-11-28, before any per-sequence line of any UR Fall output
was read): its 30 fall sequences, fall-01 ... fall-30, each ranked by
sha256("vigil-realvideo-urfall-split-v1/" + name), lowercase hex, ascending;
the 10 lowest are development, the other 20 the sealed test.

CAUCAFall (written 2026-11-28, before the set was downloaded): its 10 subjects,
named subject-01 ... subject-10 by the number the dataset gives each subject
directory, ranked by sha256("vigil-realvideo-caucafall-split-v1/" + name); the
4 lowest are development, the other 6 the sealed test. The unit is the
subject, so no person is in both sides.

Diagnosis and any tuning read only the development side. `filter_lines` and
`subset` keep one side of a JSON-lines file or a prepared set, keyed by
"sequence" (UR Fall) or "subject" (CAUCAFall), so a file holding both sides
is cut before any look.

    python -I split.py write OUT.json              UR Fall's split file (sha256 printed)
    python -I split.py write-caucafall OUT.json    CAUCAFall's
    python -I split.py filter SPLIT.json dev|test IN.jsonl OUT.jsonl
    python -I split.py subset SPLIT.json dev|test PREPARED_DIR OUT_DIR
        a prepared set (frames.u8 + index.jsonl) cut to one side, frames
        byte-for-byte, index rows unchanged and in order; OUT_DIR must lie
        below perception/real/ or code/target-*/ (safe_out.py, RV.5)
"""

import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import safe_out  # noqa: E402

SALT = "vigil-realvideo-urfall-split-v1"
SEQUENCES = [f"fall-{i:02d}" for i in range(1, 31)]
N_DEV = 10
CAUCA_SALT = "vigil-realvideo-caucafall-split-v1"
CAUCA_SUBJECTS = [f"subject-{i:02d}" for i in range(1, 11)]
CAUCA_N_DEV = 4


def rank_key(name: str, salt: str = SALT) -> str:
    return hashlib.sha256(f"{salt}/{name}".encode()).hexdigest()


def make_split(sequences: list[str] = SEQUENCES, n_dev: int = N_DEV, salt: str = SALT, unit: str = "sequence") -> dict:
    if len(set(sequences)) != len(sequences) or not 0 < n_dev < len(sequences):
        raise ValueError("make_split: names must be distinct and 0 < n_dev < len")
    ranked = sorted(sequences, key=lambda n: rank_key(n, salt))
    s = {
        "rule": f"rank by sha256('{salt}/' + name) ascending; the {n_dev} lowest are dev",
        "salt": salt,
        "dev": sorted(ranked[:n_dev]),
        "test": sorted(ranked[n_dev:]),
    }
    if unit != "sequence":
        s["unit"] = unit  # UR Fall's file (unit: sequence) predates this field and stays byte-identical
    return s


def make_caucafall_split() -> dict:
    return make_split(CAUCA_SUBJECTS, CAUCA_N_DEV, CAUCA_SALT, "subject")


def split_bytes(split: dict) -> bytes:
    return (json.dumps(split, indent=1, sort_keys=True) + "\n").encode()


def load(path: Path) -> dict:
    s = json.loads(path.read_text())
    again = make_split(s["dev"] + s["test"], len(s["dev"]), s["salt"], s.get("unit", "sequence"))
    if again != s:
        raise SystemExit(f"{path}: not the rule's split (salt or sides differ)")
    return s


def key_of(split: dict) -> str:
    return split.get("unit", "sequence")


def filter_lines(lines, keep: set[str], key: str = "sequence"):
    """The JSON lines whose `key` is in `keep`."""
    for line in lines:
        if line.strip() and json.loads(line)[key] in keep:
            yield line


FRAME_BYTES = 320 * 180


def subset(prepared: Path, out: Path, keep: set[str], key: str = "sequence") -> int:
    """Copy the frames and index rows whose `key` is in `keep`; returns the frame count."""
    index = (prepared / "index.jsonl").read_text().splitlines()
    size = (prepared / "frames.u8").stat().st_size
    if size != len(index) * FRAME_BYTES:
        raise SystemExit(f"{prepared}: {size} bytes of frames for {len(index)} index rows")
    out.mkdir(parents=True, exist_ok=False)
    n = 0
    with open(prepared / "frames.u8", "rb") as f, open(out / "frames.u8", "wb") as g, open(out / "index.jsonl", "w") as h:
        for i, line in enumerate(index):
            if json.loads(line)[key] not in keep:
                continue
            f.seek(i * FRAME_BYTES)
            g.write(f.read(FRAME_BYTES))
            h.write(line + "\n")
            n += 1
    return n


def write_once(out: Path, split: dict) -> None:
    if out.exists():
        raise SystemExit(f"{out} exists: the split is written once")
    data = split_bytes(split)
    out.write_bytes(data)
    print(f"{out}: sha256 {hashlib.sha256(data).hexdigest()}")


def main(argv: list[str]) -> int:
    if len(argv) == 5 and argv[0] == "subset" and argv[2] in ("dev", "test"):
        safe_out.check(Path(argv[4]))
        s = load(Path(argv[1]))
        n = subset(Path(argv[3]), Path(argv[4]), set(s[argv[2]]), key_of(s))
        print(f"{argv[4]}: {n} frames of {argv[2]} ({len(s[argv[2]])} {key_of(s)}s)")
        return 0
    if len(argv) == 2 and argv[0] == "write":
        write_once(Path(argv[1]), make_split())
        return 0
    if len(argv) == 2 and argv[0] == "write-caucafall":
        write_once(Path(argv[1]), make_caucafall_split())
        return 0
    if len(argv) == 5 and argv[0] == "filter" and argv[2] in ("dev", "test"):
        s = load(Path(argv[1]))
        keep = set(s[argv[2]])
        src, dst = Path(argv[3]), Path(argv[4])
        if dst.exists():
            raise SystemExit(f"{dst} exists")
        with open(src) as f, open(dst, "w") as g:
            n = sum(1 for line in filter_lines(f, keep, key_of(s)) if g.write(line if line.endswith("\n") else line + "\n"))
        print(f"{dst}: {n} lines of {argv[2]} ({len(keep)} {key_of(s)}s)")
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
