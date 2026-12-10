#!/usr/bin/env python3
"""Extract the room-acoustics material table for vigil-audio from PTB's
database of sound absorption coefficients.

Source [S/M]: Physikalisch-Technische Bundesanstalt (PTB), working group 1.63,
"Datenbank Schallabsorptionsgrade", abstab_wf.zip (abstab_wf.xls), from
https://www.ptb.de/cms/fileadmin/internet/fachabteilungen/abteilung_1/1.6_schall/1.63/abstab_wf.zip
Each row cites its primary source (Odeon, CATT, JASA 104(6) 1998, C.M. Harris).
The table is used as published; PTB states it is provided without support.

Which row stands for which surface of the care-home bedroom is a design
decision [D], listed in SELECTION with the reason. Where a row has no 8 kHz
value, the 4 kHz value is used and the entry says so.

  ~/tools/venvs/vigil-devices/bin/python -I tools/audio/ptb_absorption.py \
      --xls <dir>/abstab_wf.xls --zip <dir>/abstab_wf.zip \
      --out code/crates/vigil-audio/data/absorption.json
  ... --check     re-extract and compare with the committed JSON
"""
import argparse
import hashlib
import json
import sys

import xlrd

# PTB "selection_table" sheet: column 0 = row number, 1 = description, 56 = reference,
# octave bands 125, 250, 500, 1k, 2k, 4k, 8k Hz in columns 17, 20, 23, 26, 29, 32, 35.
OCTAVE_COLS = [17, 20, 23, 26, 29, 32, 35]
BANDS_HZ = [125, 250, 500, 1000, 2000, 4000, 8000]

# key -> (PTB row number, why this row stands for this surface [D])
SELECTION = {
    "concreteWallPainted": (31, "apartment envelope walls: painted concrete (the radio model's concrete walls)"),
    "plasterboardPartition": (342, "apartment partitions: 13 mm plasterboard on frame, mineral wool in the cavity"),
    "plasterboardCeiling": (349, "ceiling: plasterboard on battens with an air space above"),
    "linoleumOnConcrete": (110, "floor: care-home sheet floor (hygiene) on the concrete slab"),
    "doubleGlazing": (203, "window: double glazing 3 mm / 30 mm"),
    "curtainLight": (160, "window curtain, 0.2 kg/m2, hung 90 mm from the wall"),
    "upholsteredChair": (484, "armchair: empty chair, upholstered with a cloth cover"),
    "bedWithDuvet": (480, "bed top (mattress and duvet): proxy, floor with cloth-upholstered seats; no bed entry in the database [D]"),
}


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def extract(xls, zip_path):
    sheet = xlrd.open_workbook(xls).sheet_by_name("selection_table")
    rows = {}
    for r in range(20, sheet.nrows):
        n = sheet.cell_value(r, 0)
        if isinstance(n, float):
            rows[int(n)] = r
    out = {
        "source": "PTB AG 1.63, Datenbank Schallabsorptionsgrade (abstab_wf.xls)",
        "url": "https://www.ptb.de/cms/fileadmin/internet/fachabteilungen/abteilung_1/1.6_schall/1.63/abstab_wf.zip",
        "zipSha256": sha256(zip_path),
        "xlsSha256": sha256(xls),
        "bandsHz": BANDS_HZ,
        "materials": {},
    }
    for key, (num, why) in SELECTION.items():
        r = rows[num]
        vals = [sheet.cell_value(r, c) for c in OCTAVE_COLS]
        note = None
        if not isinstance(vals[6], float):
            vals[6] = vals[5]
            note = "no 8 kHz value in the database: the 4 kHz value is used"
        if not all(isinstance(v, float) for v in vals):
            raise SystemExit(f"PTB row {num}: incomplete octave data {vals}")
        out["materials"][key] = {
            "ptbRow": num,
            "description": str(sheet.cell_value(r, 1)).strip(),
            "reference": str(sheet.cell_value(r, 56)).strip(),
            "alpha": [round(v, 4) for v in vals],
            "selection": why,
            **({"note": note} if note else {}),
        }
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--xls", required=True)
    ap.add_argument("--zip", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    table = extract(a.xls, a.zip)
    text = json.dumps(table, indent=1, ensure_ascii=False) + "\n"
    if a.check:
        with open(a.out, encoding="utf-8") as f:
            ok = f.read() == text
        print("check:", "OK" if ok else "FAIL (re-run without --check)")
        sys.exit(0 if ok else 1)
    with open(a.out, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"wrote {a.out}: {len(table['materials'])} materials")


if __name__ == "__main__":
    main()
