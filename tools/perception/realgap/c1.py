"""Amendment C1's file (RV.11): docs/results/perception_realvideo_c1.json, checked against its schema and rules.

The schema is c1_schema.json, the text of RV.11's schema block (a self-test
holds the two equal). This validator reads the subset of JSON Schema that file
uses (type, const, enum, required, properties, additionalProperties,
minProperties, items, minItems, maxItems, minimum, maximum, exclusiveMinimum,
minLength, pattern, oneOf), then RV.11's rules, which a schema cannot state:
1. items_sha256 is the sha256 of the items in canonical JSON (keys sorted, no
   spaces, UTF-8);
2. outcomes, once written, are recorded after the items (C1 records its five
   items before it runs any rule);
3. the fit is RV.2.1's preparation check applied: the pillarbox if it passes
   (whole at least 0.99, median area at least 0.01), else the centre crop if
   it passes; neither passing leaves no valid file (the plan stops);
4. C-3's measure is RV.3's rule applied to the development falls C1 scores:
   alarm if the oracle's alarm reaches three quarters of them (rounded up),
   else floor_state if its floor state does, else no valid file;
5. C-4's development check: B0 alarms in at least half of the development
   activity videos C1 scores (rounded up), else no valid file;
6. no counted number exceeds what it is counted of; no video is listed twice;
7. the activity patterns' development videos: every development subject has
   exactly 5 falls and exactly 1 kneeling video, and no video is both;
8. a centre-crop source is named exactly when the centre crop was checked.

With `--sources DIR` it also checks the outcomes' numbers against the outputs
that produced them, found in DIR by the sha256s the outcomes name: the
preparer's check (`real_caucafall.py --check --out-json`, schema
"vigil-realvideo-prep-check-v1") for each fit checked, and vigil_realdata's
development rules (`--dev-rules-out`, schema "vigil-realvideo-dev-rules-v1")
for C-3's and C-4's counts. Each must name these items' sha256 and the four
development subjects, and hold the same numbers (SOURCE_FORMATS). The landing
check of C1's row runs it on code/target-realvideo/out/c1-sources/.

Every error is tagged with the rule it reports: "[schema]" or "[rule N]".
This validator is the single authority for rule 1, the items' hash: R1's Rust
validator checks the schema and rules 2-8 and compares sha256 strings only.

Every CAUCAFall reader takes the file through one flag, `--c1 FILE`, and
refuses to run without a valid one (`for_set`): attrib.py and battery.py here,
real_caucafall.py (row R2) and vigil_realdata (row R1). On a test-side set
`for_set` also refuses any file that is not what its prepared.json names
(index.jsonl, frames.u8), before anything is read. c1_examples.json holds
the valid and invalid examples both this validator and R1's are tested on: each
invalid one breaks exactly the rule it names; the one marked python_only breaks
rule 1, and R1's test skips it.

    python -I c1.py check FILE [--complete] [--sources DIR]   the items' sha256 and the state, or every error (exit 1)
    python -I c1.py items-sha256 FILE                         the items' sha256, to write into the file
    python -I c1.py examples c1_examples.json                 each example: the rule it breaks, its paths, its hash
"""

import copy
import hashlib
import json
import math
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCHEMA = json.loads((HERE / "c1_schema.json").read_text())
WHOLE_MIN = 0.99
AREA_MIN = 0.01
DEV = ("subject-02", "subject-05", "subject-07", "subject-08")
# The outputs C1's outcomes come from (RV.11): their schema names and the keys this checks.
SOURCE_FORMATS = {
    "prep_check": {"schema": "vigil-realvideo-prep-check-v1", "keys": ("schema", "c1_items_sha256", "fit", "subjects", "prep_check")},
    "dev_rules": {"schema": "vigil-realvideo-dev-rules-v1", "keys": ("schema", "c1_items_sha256", "subjects", "c3_dev", "c4_dev")},
}
TYPES = {"object": dict, "array": list, "string": str, "null": type(None), "boolean": bool}


def _is(v, t: str) -> bool:
    if t == "integer":
        return isinstance(v, int) and not isinstance(v, bool)
    if t == "number":
        return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)
    return isinstance(v, TYPES[t])


def schema_errors(v, s: dict, at: str = "$") -> list[str]:
    errs: list[str] = []
    if "oneOf" in s:
        ok = [sub for sub in s["oneOf"] if not schema_errors(v, sub, at)]
        if len(ok) != 1:
            errs.append(f"{at}: matches {len(ok)} of oneOf's {len(s['oneOf'])} forms, not one")
            if not ok:  # say why the form of the value's own type fails
                for sub in s["oneOf"]:
                    if "type" in sub and _is(v, sub["type"]):
                        errs += schema_errors(v, sub, at)
        return errs
    if "const" in s and v != s["const"]:
        errs.append(f"{at}: is not {s['const']!r}")
    if "enum" in s and v not in s["enum"]:
        errs.append(f"{at}: {v!r} is not one of {s['enum']}")
    if "type" in s and not _is(v, s["type"]):
        return errs + [f"{at}: is not of type {s['type']}"]
    if isinstance(v, dict):
        for k in s.get("required", []):
            if k not in v:
                errs.append(f"{at}: lacks {k!r}")
        if len(v) < s.get("minProperties", 0):
            errs.append(f"{at}: has fewer than {s['minProperties']} keys")
        props = s.get("properties", {})
        extra = s.get("additionalProperties", True)
        for k, x in v.items():
            if k in props:
                errs += schema_errors(x, props[k], f"{at}.{k}")
            elif extra is False:
                errs.append(f"{at}: unknown key {k!r}")
            elif isinstance(extra, dict):
                errs += schema_errors(x, extra, f"{at}.{k}")
    if isinstance(v, list):
        if len(v) < s.get("minItems", 0) or len(v) > s.get("maxItems", len(v)):
            errs.append(f"{at}: has {len(v)} items")
        if "items" in s:
            for i, x in enumerate(v):
                errs += schema_errors(x, s["items"], f"{at}[{i}]")
    if isinstance(v, str):
        if len(v) < s.get("minLength", 0):
            errs.append(f"{at}: is too short")
        if "pattern" in s and not re.search(s["pattern"], v):
            errs.append(f"{at}: does not match {s['pattern']}")
    if _is(v, "number"):
        if "minimum" in s and v < s["minimum"]:
            errs.append(f"{at}: is below {s['minimum']}")
        if "maximum" in s and v > s["maximum"]:
            errs.append(f"{at}: is above {s['maximum']}")
        if "exclusiveMinimum" in s and v <= s["exclusiveMinimum"]:
            errs.append(f"{at}: is not above {s['exclusiveMinimum']}")
    return errs


def items_sha256(items: dict) -> str:
    return hashlib.sha256(json.dumps(items, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")).hexdigest()


def at_least(count: int, of: int, num: int, den: int) -> bool:
    """count reaches num/den of `of`, rounded up."""
    return count >= -(-of * num // den)


def passes(check: dict | None) -> bool:
    return check is not None and check["whole"] >= WHOLE_MIN and check["median_area"] >= AREA_MIN


def rule_errors(doc: dict, skip: frozenset = frozenset()) -> list[str]:
    """RV.11's rules 1-8, each error tagged "[rule N]"; `skip` names rules not checked (the Rust validator's 1)."""
    errs = []

    def add(rule: int, msg: str) -> None:
        if rule not in skip:
            errs.append(f"[rule {rule}] {msg}")

    it, out = doc["items"], doc["outcomes"]
    if doc["items_sha256"] != items_sha256(it):
        add(1, f"items_sha256 is not the items' sha256 ({items_sha256(it)})")
    vids = [(v["subject"], v["activity_folder"]) for v in it["excluded"]["videos"]]
    if len(set(vids)) != len(vids):
        add(6, "an excluded video is listed twice")
    falls, kneel = it["falls"]["dev_videos"], it["kneeling"]["dev_videos"]
    if len(set(kneel)) != len(kneel):
        add(6, "a kneeling video is listed twice")
    if len(set(falls)) != len(falls):
        add(6, "a fall video is listed twice")
    if set(falls) & set(kneel):
        add(7, "a video is both a fall and kneeling")
    for s in DEV:
        nf, nk = sum(v.split("/")[0] == s for v in falls), sum(v.split("/")[0] == s for v in kneel)
        if (nf, nk) != (5, 1):
            add(7, f"{s} has {nf} fall videos and {nk} kneeling videos, not 5 and 1")
    if out is None:
        return errs
    if out["recorded"] <= it["recorded"]:
        add(2, "the outcomes are not recorded after the items")
    if (out["prep_check"]["centre-crop"] is None) != (out["sources"]["prep_check"]["centre-crop"] is None):
        add(8, "a centre-crop source is named if and only if the centre crop was checked")
    pc = out["prep_check"]
    want = "pillarbox" if passes(pc["pillarbox"]) else "centre-crop" if passes(pc["centre-crop"]) else None
    if want is None:
        add(3, "neither fit passes the preparation check: no valid C1, the plan stops")
    elif out["fit"] != want:
        add(3, f"fit is {out['fit']!r}, but the preparation check gives {want!r}")
    c3 = out["c3_dev"]
    n = c3["falls_scored"]
    if c3["oracle_alarm"] > n or c3["oracle_floor_state"] > n:
        add(6, "c3_dev counts more falls than it scores")
    want3 = "alarm" if at_least(c3["oracle_alarm"], n, 3, 4) else "floor_state" if at_least(c3["oracle_floor_state"], n, 3, 4) else None
    if want3 is None:
        add(4, "the oracle reaches neither measure on three quarters of the development falls: no valid C1, the plan stops")
    elif out["c3_measure"] != want3:
        add(4, f"c3_measure is {out['c3_measure']!r}, but RV.3's rule gives {want3!r}")
    c4 = out["c4_dev"]
    if c4["b0_alarm"] > c4["videos_scored"]:
        add(6, "c4_dev counts more videos than it scores")
    elif not at_least(c4["b0_alarm"], c4["videos_scored"], 1, 2):
        add(5, "B0 alarms in fewer than half of the development activity videos: no valid C1, the plan stops")
    return errs


def errors(doc, skip: frozenset = frozenset()) -> list[str]:
    """Every error, tagged "[schema]" or "[rule N]"; the rules run only on a document the schema accepts."""
    errs = [f"[schema] {e}" for e in schema_errors(doc, SCHEMA)]
    return errs if errs else rule_errors(doc, skip)


def rules_broken(errs: list[str]) -> set[str]:
    """The tags of the rules the errors report: "schema", "rule 1" ... "rule 8"."""
    return {e[1 : e.index("]")] for e in errs if e.startswith("[")}


def _parent(doc, pointer: str):
    tokens = [t.replace("~1", "/").replace("~0", "~") for t in pointer.split("/")[1:]]
    node = doc
    for t in tokens[:-1]:
        node = node[int(t)] if isinstance(node, list) else node[t]
    return node, tokens[-1]


def expand(base: dict, example: dict) -> dict:
    """An example of c1_examples.json as a document: the base with its 'set' pointers set, then its 'remove' pointers removed."""
    doc = copy.deepcopy(base)
    for pointer, value in example.get("set", {}).items():
        node, key = _parent(doc, pointer)
        if isinstance(node, list):
            node[int(key)] = copy.deepcopy(value)
        else:
            node[key] = copy.deepcopy(value)
    for pointer in example.get("remove", []):
        node, key = _parent(doc, pointer)
        del node[int(key) if isinstance(node, list) else key]
    return doc


def _tokens(pointer: str) -> tuple[str, ...]:
    return tuple(t.replace("~1", "/").replace("~0", "~") for t in pointer.split("/")[1:])


def paths_disjoint(example: dict) -> bool:
    """No change of the example touches a path another of its changes touches, or a path inside it."""
    ps = [_tokens(p) for p in list(example.get("set", {})) + list(example.get("remove", []))]
    return all(not (a[: len(b)] == b or b[: len(a)] == a) for i, a in enumerate(ps) for b in ps[i + 1 :])


def example_report(examples: dict) -> list[dict]:
    """Each example of c1_examples.json checked: its changes' paths disjoint; its items_sha256 the items' own (all
    but the Python-only ones, which break rule 1 itself); a valid one with no error; an invalid one breaking
    exactly the one rule it names."""
    out = []
    for kind in ("valid", "invalid"):
        for ex in examples[kind]:
            doc = expand(examples["base"], ex)
            broken = rules_broken(errors(doc))
            sha_ok = ex.get("python_only", False) or doc.get("items_sha256") == items_sha256(doc.get("items", {}))
            want = set() if kind == "valid" else {ex["rule"]}
            out.append({"kind": kind, "name": ex["name"], "rule": ex.get("rule"), "broken": sorted(broken), "items_sha256_now": items_sha256(doc.get("items", {})), "sha_ok": sha_ok, "disjoint": paths_disjoint(ex), "ok": sha_ok and paths_disjoint(ex) and broken == want})
    return out


def file_sha256(p: Path) -> str:
    with open(p, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def source_errors(doc: dict, sources: Path) -> list[str]:
    """The outcomes' numbers against the outputs that produced them, found in `sources` by sha256."""
    out = doc["outcomes"]
    if out is None:
        return ["no outcomes to check against their sources"]
    by_sha = {file_sha256(p): p for p in sorted(Path(sources).iterdir()) if p.is_file()}
    want = [("prep_check", fit, sha) for fit, sha in out["sources"]["prep_check"].items() if sha is not None]
    want.append(("dev_rules", None, out["sources"]["dev_rules"]))
    errs = []
    for kind, fit, sha in want:
        name = f"{kind}" + (f" ({fit})" if fit else "")
        if sha not in by_sha:
            errs.append(f"{name}: no file in {sources} has sha256 {sha}")
            continue
        try:
            src = json.loads(by_sha[sha].read_text())
        except ValueError:
            errs.append(f"{name}: {by_sha[sha].name} is not JSON")
            continue
        fmt = SOURCE_FORMATS[kind]
        if not isinstance(src, dict) or src.get("schema") != fmt["schema"] or any(k not in src for k in fmt["keys"]):
            errs.append(f"{name}: {by_sha[sha].name} is not a {fmt['schema']} file")
            continue
        if src["c1_items_sha256"] != doc["items_sha256"]:
            errs.append(f"{name}: made with other C1 items")
        if sorted(src["subjects"]) != list(DEV):
            errs.append(f"{name}: not the four development subjects")
        if kind == "prep_check":
            if src["fit"] != fit or src["prep_check"] != out["prep_check"][fit]:
                errs.append(f"{name}: its numbers are not the outcomes'")
        elif (src["c3_dev"], src["c4_dev"]) != (out["c3_dev"], out["c4_dev"]):
            errs.append(f"{name}: its counts are not the outcomes'")
    return errs


def load(path: Path, complete: bool) -> dict:
    try:
        doc = json.loads(Path(path).read_text())
    except (OSError, ValueError) as e:
        raise SystemExit(f"refused: {path} is not a readable C1 file ({e})")
    errs = errors(doc)
    if errs:
        raise SystemExit(f"refused: {path} is not a valid C1 file (RV.11): " + "; ".join(errs))
    if complete and doc["outcomes"] is None:
        raise SystemExit(f"refused: {path} holds C1's items only; this step needs its outcomes too (RV.11)")
    return doc


def is_caucafall(set_dir: Path) -> bool:
    p = Path(set_dir) / "prepared.json"
    if p.is_file() and json.loads(p.read_text()).get("dataset") == "CAUCAFall":
        return True
    ix = Path(set_dir) / "index.jsonl"
    if ix.is_file():
        with open(ix) as f:
            first = f.readline()
        return bool(first.strip()) and "subject" in json.loads(first)
    return False


def development_side(prep: dict) -> bool:
    """A prepared set is the development side's only when its prepared.json names at least one subject and every one
    is a development subject (`DEV`); any other set counts as the test side's."""
    subjects = prep.get("subjects")
    return isinstance(subjects, list) and len(subjects) > 0 and all(s in DEV for s in subjects)


def files_unlike_prepared(set_dir, prep: dict) -> list[str]:
    """The set's index.jsonl and frames.u8 that are not the files its prepared.json names (index_sha256,
    frames_sha256), each hashed as bytes, nothing parsed. A file missing, or a sha256 not named, is unlike."""
    out = []
    for name, key in (("index.jsonl", "index_sha256"), ("frames.u8", "frames_sha256")):
        p, named = Path(set_dir) / name, prep.get(key)
        if not isinstance(named, str):
            out.append(f"{name} (prepared.json names no {key})")
        elif not p.is_file():
            out.append(f"{name} (missing)")
        elif (got := file_sha256(p)) != named:
            out.append(f"{name} (sha256 {got}, prepared.json names {named})")
    return out


def for_set(c1_path, set_dir, complete: bool = True) -> dict | None:
    """C1 for a set: None for a set that is not CAUCAFall's; for CAUCAFall's, the valid file whose items prepared it, else SystemExit.

    On the test side (`development_side` false) the set must also be exactly the files its prepared.json names, else
    SystemExit before anything is read or scored: every run on test subjects, the registered scoring run among them.
    On the development side a difference is the reader's to record: a probe carries prepared.json along with other
    frames (probes.py)."""
    if not is_caucafall(Path(set_dir)):
        return None
    if c1_path is None:
        raise SystemExit(f"refused: {set_dir} is a CAUCAFall set: --c1 FILE (Amendment C1, RV.11) is required")
    doc = load(Path(c1_path), complete)
    p = Path(set_dir) / "prepared.json"
    if not p.is_file():
        raise SystemExit(f"refused: {set_dir} has no prepared.json naming the C1 it was prepared with")
    prep = json.loads(p.read_text())
    if prep.get("c1_items_sha256") != doc["items_sha256"]:
        raise SystemExit(f"refused: {set_dir} was prepared with C1 items {prep.get('c1_items_sha256')}, not {doc['items_sha256']}")
    if doc["outcomes"] is not None and prep.get("fit") != doc["outcomes"]["fit"]:
        raise SystemExit(f"refused: {set_dir} was prepared with fit {prep.get('fit')!r}, C1 chose {doc['outcomes']['fit']!r}")
    if not development_side(prep):
        unlike = files_unlike_prepared(set_dir, prep)
        if unlike:
            raise SystemExit(f"refused: {set_dir} is a test-side set, and these are not the files its prepared.json names: {'; '.join(unlike)}")
    return doc


def main(argv: list[str]) -> int:
    if len(argv) >= 2 and argv[0] == "check":
        doc = json.loads(Path(argv[1]).read_text())
        errs = errors(doc)
        if not errs and "--complete" in argv[2:] and doc["outcomes"] is None:
            errs = ["the outcomes are not written yet"]
        if not errs and "--sources" in argv[2:]:
            k = argv.index("--sources")
            if k + 1 >= len(argv):
                errs = ["--sources needs a folder"]
            else:
                errs = source_errors(doc, Path(argv[k + 1]))
        for e in errs:
            print(e)
        if errs:
            return 1
        print(f"valid C1 ({'complete' if doc['outcomes'] is not None else 'items only'}), items sha256 {doc['items_sha256']}")
        return 0
    if len(argv) == 2 and argv[0] == "items-sha256":
        print(items_sha256(json.loads(Path(argv[1]).read_text())["items"]))
        return 0
    if len(argv) == 2 and argv[0] == "examples":
        rows = example_report(json.loads(Path(argv[1]).read_text()))
        for r in rows:
            flag = "ok " if r["ok"] else "BAD"
            print(f"{flag} {r['kind']:7} {r['name']}: names {r['rule']}, breaks {r['broken']}, items sha256 now {r['items_sha256_now']}{'' if r['sha_ok'] else ' (stale items_sha256)'}{'' if r['disjoint'] else ', paths overlap'}")
        return 0 if all(r["ok"] for r in rows) else 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
