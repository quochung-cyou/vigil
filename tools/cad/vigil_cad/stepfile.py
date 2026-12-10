"""
Writing each part's STEP file: compact, and dependent only on its own part.

OpenCASCADE's STEP writer numbers assembly occurrences
(NEXT_ASSEMBLY_USAGE_OCCURRENCE ids) with one counter for the whole process,
so a file's ids depend on every part exported before it: adding one part
would rewrite every later file with the same geometry. The ids are labels,
not entity references, so they are renumbered 1..n in file order.

The writer leaves out (build123d write_pcurves=False, OpenCASCADE write.surfacecurve.mode 0)
each edge's 2D parameter curve on its faces (PCURVE), which readers rebuild
from the 3D geometry; on a board with pin headers they were 40 % of the file.
"""
from __future__ import annotations

import itertools
import re

_NAUO = re.compile(r"(NEXT_ASSEMBLY_USAGE_OCCURRENCE\(')(\d+)(')")
STEP_TIMESTAMP = "2026-01-01T00:00:00"  # fixed, so a rebuild is byte-identical


def write_step(shape, path: str) -> None:
    """Export a shape (a part's compound of labelled solids) to STEP without parameter curves."""
    from build123d import export_step

    export_step(shape, path, timestamp=STEP_TIMESTAMP, write_pcurves=False)
    normalise_step_ids(path)


def normalise_step_ids(path: str) -> None:
    """Renumber the assembly-occurrence ids of a STEP file 1..n in file order, in place."""
    with open(path, encoding="latin-1") as fh:
        text = fh.read()
    n = itertools.count(1)
    out = _NAUO.sub(lambda m: f"{m.group(1)}{next(n)}{m.group(3)}", text)
    if out != text:
        with open(path, "w", encoding="latin-1", newline="") as fh:
            fh.write(out)
