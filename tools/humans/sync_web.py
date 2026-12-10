#!/usr/bin/env python3
"""Copy the built humans into the website, or check that the copies match.

assets/humans/ is the single source (built by build_humans.sh). The website
serves the .glb files (every LOD of every character listed in the manifest:
lod0 close-up, lod1 room, lod2 overview) from web/public/humans/ and imports the manifest from
web/src/scene/people/human/manifest.json (with breath_lift.json beside it);
all are copies made only by this
tool, byte-identical to the source (sha256).

It also writes web/public/humans/manifest.json, the provenance every file
under web/public carries (tools/provenance): this generator, the commit it ran
at, every input's sha256 (each source .glb and assets/humans/manifest.json)
and every served copy's sha256. The file is rewritten only when an input or an
output changes, so its commit is the one the copies were made at.

    python3 tools/humans/sync_web.py           copy what differs, report
    python3 tools/humans/sync_web.py --check   exit 1 if any copy or the provenance is missing or differs
                                               (or names a commit outside HEAD's history)
    python3 tools/humans/sync_web.py --self-test   the provenance rules (needs the git repo, no copies)
    ... --root DIR                             the sources, the copies and the git history under DIR,
                                               not this tool's own tree (the gate runs HEAD's copy of
                                               this tool on a patched tree this way)
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "assets" / "humans"
PUBLIC = ROOT / "web" / "public" / "humans"
MANIFEST_COPY = ROOT / "web" / "src" / "scene" / "people" / "human" / "manifest.json"
# The breathing support lift beside the manifest (vigil-body `breath::LIFT_FILE`).
LIFT = "breath_lift.json"
LIFT_COPY = MANIFEST_COPY.with_name(LIFT)
PROVENANCE = PUBLIC / "manifest.json"
GENERATOR = "tools/humans/sync_web.py (byte-for-byte copies of assets/humans, built by tools/humans/build_humans.sh)"


def use_root(root: Path) -> None:
    """--root: every path above, under the tree `root` instead of this tool's own (the gate runs HEAD's
    copy of this tool on a patched tree this way); the git history read is that tree's too."""
    global ROOT, SOURCE, PUBLIC, MANIFEST_COPY, LIFT_COPY, PROVENANCE
    SOURCE, PUBLIC, MANIFEST_COPY, LIFT_COPY, PROVENANCE = (
        root / p.relative_to(ROOT) for p in (SOURCE, PUBLIC, MANIFEST_COPY, LIFT_COPY, PROVENANCE))
    ROOT = root


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def manifest_glbs() -> list[str]:
    """Every .glb the manifest lists: each character's every LOD (lod0, lod1, lod2 …)."""
    path = SOURCE / "manifest.json"
    if not path.exists():
        sys.exit(f"no {path}: run tools/humans/build_humans.sh first")
    manifest = json.loads(path.read_text())
    names = []
    for name, ch in sorted(manifest.get("characters", {}).items()):
        for lod in manifest.get("requiredLods", sorted(ch["files"])):
            if lod not in ch["files"]:
                sys.exit(f"manifest: {name} has no {lod} file: rebuild with tools/humans/build_humans.sh")
            names.append(ch["files"][lod]["file"])
    missing = [n for n in names if not (SOURCE / n).exists()]
    if missing:
        sys.exit(f"listed in the manifest but not built: {missing}")
    return names


def pairs() -> list[tuple[Path, Path]]:
    """(source, copy) for every file the website uses."""
    out = [(SOURCE / n, PUBLIC / n) for n in manifest_glbs()]
    out.append((SOURCE / "manifest.json", MANIFEST_COPY))
    out.append((SOURCE / LIFT, LIFT_COPY))
    return out


def provenance_body() -> dict:
    """The provenance fields that must match the files (everything but the commit)."""
    glbs = manifest_glbs()
    inputs = {f"assets/humans/{n}": sha256(SOURCE / n) for n in glbs}
    inputs["assets/humans/manifest.json"] = sha256(SOURCE / "manifest.json")
    inputs[f"assets/humans/{LIFT}"] = sha256(SOURCE / LIFT)
    # The served copies are byte-identical to their sources (checked above).
    outputs = {n: sha256(SOURCE / n) for n in glbs}
    return {"generator": GENERATOR, "inputs": dict(sorted(inputs.items())), "outputs": dict(sorted(outputs.items()))}


def head_commit() -> str:
    out = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True, text=True, check=True)
    return out.stdout.strip()


def read_provenance() -> dict | None:
    try:
        return json.loads(PROVENANCE.read_text())
    except (OSError, ValueError):
        return None


def is_ancestor(commit: str) -> bool:
    """The commit is HEAD or one of its ancestors (not a scratch commit that never landed)."""
    r = subprocess.run(["git", "-C", str(ROOT), "merge-base", "--is-ancestor", commit, "HEAD"], capture_output=True)
    return r.returncode == 0


def provenance_current(have: dict | None) -> bool:
    """The written provenance lists exactly these inputs and outputs, at a commit
    of this history (the gate's provenance check refuses any other)."""
    if not have or not re.fullmatch(r"[0-9a-f]{40}", str(have.get("commit", ""))):
        return False
    if not is_ancestor(have["commit"]):
        return False
    return {k: have.get(k) for k in ("generator", "inputs", "outputs")} == provenance_body()


def self_test() -> None:
    head = head_commit()
    assert is_ancestor(head), "HEAD is in its own history"
    assert not is_ancestor("0" * 40), "an unknown commit is not"
    body = provenance_body()
    assert provenance_current({**body, "commit": head})
    assert not provenance_current({**body, "commit": "0" * 40}), "a scratch commit's stamp must read as stale"
    assert not provenance_current({**body, "commit": head, "inputs": {}}), "changed inputs must read as stale"
    print("self-test: OK")


def write_provenance() -> bool:
    """Write the provenance if it is not current; True if it was written."""
    if provenance_current(read_provenance()):
        return False
    body = provenance_body()
    doc = {"generator": body["generator"], "commit": head_commit(), "inputs": body["inputs"], "outputs": body["outputs"]}
    PROVENANCE.parent.mkdir(parents=True, exist_ok=True)
    PROVENANCE.write_text(json.dumps(doc, indent=1) + "\n")
    return True


def stale_copies() -> list[str]:
    """Copies in web/public/humans that the manifest no longer lists."""
    names = set(manifest_glbs())
    return sorted(p.name for p in PUBLIC.glob("*.glb") if p.name not in names) if PUBLIC.exists() else []


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true", help="verify only; copy nothing")
    ap.add_argument("--self-test", action="store_true", help="test the provenance rules; copy nothing")
    ap.add_argument("--root", type=Path, help="the tree to read and check (default: this tool's own)")
    args = ap.parse_args(argv)
    if args.root is not None:
        use_root(args.root.resolve())
    if args.self_test:
        self_test()
        return 0

    bad = []
    for src, dst in pairs():
        same = dst.exists() and sha256(dst) == sha256(src)
        rel = dst.relative_to(ROOT)
        if same:
            print(f"ok      {rel}")
            continue
        if args.check:
            bad.append(str(rel))
            print(f"DIFFERS {rel}" if dst.exists() else f"MISSING {rel}")
            continue
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dst)
        print(f"copied  {rel}")
    for name in stale_copies():
        bad.append(f"web/public/humans/{name}")
        print(f"STALE   web/public/humans/{name} (no source in assets/humans)")
    prov = PROVENANCE.relative_to(ROOT)
    if args.check:
        if provenance_current(read_provenance()):
            print(f"ok      {prov}")
        else:
            bad.append(str(prov))
            print(f"STALE   {prov} (provenance: run tools/humans/sync_web.py)")
    elif not bad:
        print(f"{'wrote ' if write_provenance() else 'ok    '}  {prov}")
    if bad:
        print(f"check: {len(bad)} problem(s)" if args.check else f"note: {len(bad)} stale copy(ies) to remove")
        return 1 if args.check else 0
    print("check: OK" if args.check else "sync: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
