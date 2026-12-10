#!/usr/bin/env python3
"""Stage Vigil Cloud's API as one Vercel Function (Rust runtime) in a deploy directory.

Vercel builds every api/*.rs listed as a [[bin]] in the project's root
Cargo.toml (vercel.com/docs/functions/runtimes/rust). This writes, into the
stage directory (the static site already there):

  Cargo.toml        the function crate (code/crates/vigil-cloud-vercel) as the
                    root package, plus a [workspace] holding exactly the crates
                    it depends on by path (found from their Cargo.toml files),
                    the repository's [workspace.package], [workspace.dependencies],
                    [patch.crates-io] and a release profile
  Cargo.lock        the repository's lock file (the versions that were tested)
  api/index.rs      the function
  crates/<name>/    each path dependency (Cargo.toml, src/, migrations/)
  third_party/<n>/  the patched crates [patch.crates-io] points to

  tools/cloud/stage_function.py --src <repo root> --stage <dir>
  tools/cloud/stage_function.py --check        self-test on this repository (no writes)

Reads TOML with tomllib (Python 3.11+). Writes only under --stage, into
paths it owns (Cargo.toml, Cargo.lock, api/, crates/, third_party/).
"""

from __future__ import annotations

import argparse
import shutil
import sys
import tomllib
from typing import NamedTuple
from pathlib import Path

FUNCTION_CRATE = "vigil-cloud-vercel"
# Files of a crate the build needs (tests and benches are not built by Vercel).
CRATE_PARTS = ("Cargo.toml", "src", "migrations", "build.rs")
# [D] Release profile for the remote build: thin LTO keeps Hobby build times reasonable.
PROFILE = '[profile.release]\nopt-level = 3\nlto = "thin"\ncodegen-units = 16\n'


def fail(msg: str) -> None:
    print(f"ERROR: {msg}", file=sys.stderr)
    sys.exit(1)


def path_deps(manifest: Path, workspace_deps: dict) -> list[Path]:
    """Directories of the crates `manifest` depends on by path (directly or via workspace = true)."""
    data = tomllib.loads(manifest.read_text())
    out = []
    for table in ("dependencies", "build-dependencies"):
        for name, spec in data.get(table, {}).items():
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = workspace_deps.get(name, {})
            if isinstance(spec, dict) and "path" in spec:
                out.append((manifest.parent / spec["path"]).resolve() if not spec.get("_ws") else spec["path"])
    return out


def closure(code: Path) -> list[Path]:
    """The function crate's path dependencies, transitively."""
    ws = tomllib.loads((code / "Cargo.toml").read_text())
    wdeps = {}
    for name, spec in ws.get("workspace", {}).get("dependencies", {}).items():
        if isinstance(spec, dict) and "path" in spec:
            wdeps[name] = {"path": str((code / spec["path"]).resolve()), "_ws": True}
        else:
            wdeps[name] = spec
    start = code / "crates" / FUNCTION_CRATE
    seen: dict[Path, None] = {}
    todo = [start]
    while todo:
        d = Path(todo.pop()).resolve()
        if d in seen:
            continue
        seen[d] = None
        for dep in path_deps(d / "Cargo.toml", wdeps):
            todo.append(Path(dep))
    return [d for d in seen if d != start.resolve()]


def toml_value(v) -> str:
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{k} = {toml_value(x)}" for k, x in v.items()) + " }"
    raise TypeError(f"cannot write {v!r} as TOML")


def table(name: str, entries: dict) -> str:
    return f"[{name}]\n" + "".join(f"{k} = {toml_value(v)}\n" for k, v in entries.items())


class Patch(NamedTuple):
    """A [patch.crates-io] entry: the patched crate's directory and its other keys (e.g. `package`)."""

    dir: Path
    extra: dict


def root_manifest(code: Path, crates: list[Path], patches: dict[str, Patch]) -> str:
    ws = tomllib.loads((code / "Cargo.toml").read_text())
    fn = tomllib.loads((code / "crates" / FUNCTION_CRATE / "Cargo.toml").read_text())
    pkg = dict(fn["package"])
    wpkg = ws["workspace"]["package"]
    for k in ("edition", "version", "license"):
        if isinstance(pkg.get(k), dict) and pkg[k].get("workspace"):
            pkg[k] = wpkg[k]
    deps = {}
    for name, spec in fn.get("dependencies", {}).items():
        if isinstance(spec, dict) and "path" in spec:
            spec = dict(spec)
            spec["path"] = f"crates/{Path(spec['path']).name}"
        deps[name] = spec
    wdeps = {}
    for name, spec in ws["workspace"].get("dependencies", {}).items():
        if isinstance(spec, dict) and "path" in spec:
            spec = dict(spec)
            spec["path"] = f"crates/{Path(spec['path']).name}"
        wdeps[name] = spec
    members = ["."] + [f"crates/{c.name}" for c in crates]
    parts = [
        "# Written by tools/cloud/stage_function.py: the Vigil Cloud function and its crates.\n",
        table("package", pkg),
        table("dependencies", deps),
        "".join(f'[[bin]]\nname = "{b["name"]}"\npath = "{b["path"]}"\n' for b in fn.get("bin", [])),
        table("workspace", {"resolver": "2", "members": members}),
        table("workspace.package", wpkg),
        table("workspace.dependencies", wdeps),
        # Only the path moves; every other key of the entry (a renamed patch's `package`) is kept.
        table(
            "patch.crates-io",
            {n: {"path": f"third_party/{p.dir.name}", **p.extra} for n, p in patches.items()},
        ),
        PROFILE,
    ]
    return "\n".join(parts)


def patches_of(code: Path) -> dict[str, Patch]:
    ws = tomllib.loads((code / "Cargo.toml").read_text())
    return {
        n: Patch((code / s["path"]).resolve(), {k: v for k, v in s.items() if k != "path"})
        for n, s in ws.get("patch", {}).get("crates-io", {}).items()
    }


def lock_closure(code: Path, root: str) -> set[tuple[str, str]]:
    """(name, version) of every package reachable from `root` in Cargo.lock (dev-dependencies
    included, so it can only keep too much, never too little)."""
    lock = tomllib.loads((code / "Cargo.lock").read_text())
    by_name: dict[str, list[dict]] = {}
    for p in lock["package"]:
        by_name.setdefault(p["name"], []).append(p)

    def resolve(dep: str) -> dict:
        parts = dep.split(" ")  # "name", "name version" or "name version (source)"
        cands = by_name.get(parts[0], [])
        if len(parts) > 1:
            cands = [c for c in cands if c["version"] == parts[1]]
        if len(cands) != 1:
            fail(f"Cargo.lock: cannot resolve dependency {dep!r}")
        return cands[0]

    roots = by_name.get(root, [])
    if len(roots) != 1:
        fail(f"Cargo.lock: no single package {root}")
    seen: set[tuple[str, str]] = set()
    todo = [roots[0]]
    while todo:
        p = todo.pop()
        key = (p["name"], p["version"])
        if key not in seen:
            seen.add(key)
            todo.extend(resolve(d) for d in p.get("dependencies", []))
    return seen


def function_patches(code: Path) -> dict[str, Patch]:
    """The [patch.crates-io] entries the function actually builds: a patched crate is staged
    only when its package and version are in the function's dependency closure."""
    fn = tomllib.loads((code / "crates" / FUNCTION_CRATE / "Cargo.toml").read_text())
    reach = lock_closure(code, fn["package"]["name"])
    out = {}
    for n, p in patches_of(code).items():
        pkg = tomllib.loads((p.dir / "Cargo.toml").read_text())["package"]
        if (p.extra.get("package", n), pkg["version"]) in reach:
            out[n] = p
    return out


#: Never copied from a patched crate: build output and version control.
SKIP_IN_PATCH = ("target", ".git")
#: Top-level parts of a patched crate the function's build never reads (ring's tests).
PATCH_SKIP = {"ring": ("tests",)}
#: [D] The function is built for Linux x86_64 (Vercel's build image). ring's build script then
#: reads only the ELF assembly of its pregenerated files (build.rs: perlasm_format "elf", files
#: "<stem>-elf.S"); the macOS, Windows (nasm), iOS and ARM Linux ones are never read.
RING_ASM_SUFFIX = "-elf.S"


def parts_of(src: Path, whole: bool, skip: tuple[str, ...] = ()) -> list[Path]:
    """What is copied of a crate: a workspace crate's own parts, or all of a patched
    third-party crate (its build script needs its C sources, headers and assets) but `skip`."""
    if whole:
        return sorted(p for p in src.iterdir() if p.name not in SKIP_IN_PATCH + skip)
    return [src / part for part in CRATE_PARTS if (src / part).exists()]


def patch_ignore(name: str):
    """shutil.copytree ignore: build output, and for ring the other targets' assembly."""

    def ignore(directory: str, names: list[str]) -> set[str]:
        skip = {n for n in names if n in SKIP_IN_PATCH}
        d = Path(directory)
        if name == "ring" and d.name == "pregenerated":
            skip |= {n for n in names if (d / n).is_file() and not n.endswith(RING_ASM_SUFFIX)}
        return skip

    return ignore


def copy_crate(src: Path, dst: Path, whole: bool = False, name: str = "") -> None:
    if dst.exists():
        shutil.rmtree(dst)  # our own staged copy from the previous run
    dst.mkdir(parents=True)
    for p in parts_of(src, whole, PATCH_SKIP.get(name, ())):
        if p.is_dir():
            shutil.copytree(p, dst / p.name, ignore=patch_ignore(name))
        else:
            shutil.copy2(p, dst / p.name)


def stage(src: Path, out: Path) -> list[str]:
    code = src / "code"
    if not (code / "crates" / FUNCTION_CRATE / "Cargo.toml").exists():
        fail(f"{code}/crates/{FUNCTION_CRATE} not found")
    crates = sorted(closure(code), key=lambda p: p.name)
    patches = function_patches(code)
    out.mkdir(parents=True, exist_ok=True)
    (out / "Cargo.toml").write_text(root_manifest(code, crates, patches))
    shutil.copy2(code / "Cargo.lock", out / "Cargo.lock")
    (out / "api").mkdir(exist_ok=True)
    shutil.copy2(code / "crates" / FUNCTION_CRATE / "api" / "index.rs", out / "api" / "index.rs")
    for c in crates:
        copy_crate(c, out / "crates" / c.name)
    for n, p in patches.items():
        copy_crate(p.dir, out / "third_party" / p.dir.name, whole=True, name=p.extra.get("package", n))
    firewall(out)
    return [c.name for c in crates]


def firewall(stage_dir: Path) -> None:
    """DEP-02: the function, as Vercel will build it from the stage, does not resolve the
    simulator's sim-checkpoint feature (tools/provenance/feature_firewall.py on the staged
    workspace, as its own build resolves it)."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "provenance"))
    import feature_firewall

    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    problems = feature_firewall.check(cargo, stage_dir / "Cargo.toml", [FUNCTION_CRATE])
    if problems:
        fail("; ".join(problems))


def self_test() -> None:
    repo = Path(__file__).resolve().parents[2]
    code = repo / "code"
    crates = [c.name for c in closure(code)]
    for need in ("vigil-cloud", "vigil-contract", "vigil-core"):
        if need not in crates:
            fail(f"closure misses {need}: {crates}")
    if any(c in crates for c in ("vigil-world", "vigil-perception", "vigil-nodes")):
        fail(f"closure pulls in simulator or device crates: {crates}")
    staged_patches = function_patches(code)
    text = root_manifest(code, [code / "crates" / c for c in crates], staged_patches)
    parsed = tomllib.loads(text)
    if parsed["bin"][0]["path"] != "api/index.rs" or "." not in parsed["workspace"]["members"]:
        fail("root manifest is malformed")
    if parsed["dependencies"]["vigil-cloud"]["path"] != "crates/vigil-cloud":
        fail("path dependencies are not rewritten")
    ws_patches = tomllib.loads((code / "Cargo.toml").read_text()).get("patch", {}).get("crates-io", {})
    for n in staged_patches:
        spec = ws_patches[n]
        staged = parsed.get("patch", {}).get("crates-io", {}).get(n)
        if staged is None or any(staged.get(k) != v for k, v in spec.items() if k != "path"):
            fail(f"patch {n} loses keys when staged: {spec} -> {staged}")
    # The function's TLS (rustls, ring) must stay; crates it does not build must go.
    if "ring" not in staged_patches:
        fail(f"ring is in the function's closure but not staged: {sorted(staged_patches)}")
    skipped = sorted(set(ws_patches) - set(staged_patches))
    # A patched crate's build script needs more than src/ (ring compiles C from include/ and crypto/),
    # but not ring's tests, nor the assembly of targets other than Linux x86_64.
    ring = staged_patches["ring"]
    parts = {q.name for q in parts_of(ring.dir, True, PATCH_SKIP["ring"])}
    if not {"include", "crypto", "pregenerated"} <= parts or "tests" in parts:
        fail(f"ring would be staged with the wrong parts: {sorted(parts)}")
    pre = ring.dir / "pregenerated"
    names = [p.name for p in pre.iterdir()]
    dropped = patch_ignore("ring")(str(pre), names)
    kept_asm = [n for n in names if n not in dropped and (pre / n).is_file()]
    if not kept_asm or any(not n.endswith(RING_ASM_SUFFIX) for n in kept_asm):
        fail(f"ring's pregenerated files kept are not exactly the ELF ones: {kept_asm}")
    if any((pre / n).is_dir() for n in dropped):
        fail("ring's pregenerated headers would be dropped")
    print(
        f"check: OK (function crates: {', '.join(sorted(crates))}; patched crates staged: "
        f"{', '.join(sorted(staged_patches))}; not built by the function: {', '.join(skipped) or 'none'}; "
        f"ring assembly kept: {len(kept_asm)} of {sum((pre / n).is_file() for n in names)} files)"
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--src", type=Path, help="repository root to stage from (working tree or a HEAD export)")
    ap.add_argument("--stage", type=Path, help="the deploy directory (the static site is already there)")
    ap.add_argument("--check", action="store_true", help="self-test on this repository")
    a = ap.parse_args()
    if a.check:
        self_test()
        return
    if not a.src or not a.stage:
        ap.error("--src and --stage are required")
    names = stage(a.src.resolve(), a.stage.resolve())
    print(f"staged the API function with {len(names)} crates: {', '.join(names)}")


if __name__ == "__main__":
    main()
