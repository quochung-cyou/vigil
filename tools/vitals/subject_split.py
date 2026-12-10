#!/usr/bin/env python3
"""The pre-registered subject-disjoint split of the Schellenberger et al. 2020
radar dataset (docs/results/vitals_real_preregistration.md).

  tools/vitals/subject_split.py            # prints the split as JSON
  tools/vitals/subject_split.py --check

Rule, fixed before it was first drawn: the 30 subject IDs GDN0001..GDN0030
are sorted by the SHA-256 hex digest of SALT + ID (ascending); the first 15
are the development subjects, the other 15 are held out. Library- and
version-independent (only SHA-256), so anyone can redraw it.
"""

import argparse
import hashlib
import json
import sys

SALT = "VITALS-REAL 2026-11-14 Schellenberger2020 subject split "
SUBJECTS = [f"GDN{k:04d}" for k in range(1, 31)]
N_DEVELOPMENT = 15


def key(subject: str) -> str:
    return hashlib.sha256((SALT + subject).encode("utf-8")).hexdigest()


def split(subjects=SUBJECTS, n_dev=N_DEVELOPMENT):
    order = sorted(subjects, key=key)
    return sorted(order[:n_dev]), sorted(order[n_dev:])


def subject_of(recording: str) -> str:
    """GDN0007_3_Apnea -> GDN0007."""
    s = recording.split("_", 1)[0]
    if s not in SUBJECTS:
        raise ValueError(f"not a subject recording: {recording}")
    return s


def check() -> int:
    dev, held = split()
    assert len(dev) == 15 and len(held) == 15 and not set(dev) & set(held), (dev, held)
    assert sorted(dev + held) == SUBJECTS
    # Deterministic: a second draw is identical, and the order is the digest order.
    assert split() == (dev, held)
    order = sorted(SUBJECTS, key=key)
    assert all(key(a) < key(b) for a, b in zip(order, order[1:]))
    assert subject_of("GDN0007_3_Apnea") == "GDN0007"
    try:
        subject_of("XYZ_1_Resting")
        raise AssertionError("accepted a non-subject")
    except ValueError:
        pass
    # The salt is part of the registered rule: changing it changes the draw.
    assert key("GDN0001") == hashlib.sha256(b"VITALS-REAL 2026-11-14 Schellenberger2020 subject split GDN0001").hexdigest()
    print("check: OK")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    if a.check:
        return check()
    dev, held = split()
    json.dump({"rule": "sorted by sha256(SALT + ID) ascending; first 15 development", "salt": SALT, "development": dev, "heldOut": held}, sys.stdout, indent=1)
    print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
