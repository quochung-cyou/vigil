#!/usr/bin/env python3
"""DEP-02, the feature firewall: no shipped build resolves the simulator's checkpoint features.

The product crates' state export/import for the simulator's checkpoint (vigil-nodes,
vigil-care, vigil-perception, ...) is behind their `sim-checkpoint` feature, and the
checkpoint's helpers in the shared crates behind `checkpoint` (vigil-contract
`checkpoint_json`; vigil-body's pose tracker state). Only the simulator (vigil-world,
vigil-wing) turns them on. Cargo resolves features per invocation, so a workspace build
that includes vigil-wing builds the product crates with them, while `cargo build -p
vigil-nodes` alone does not. Every script that builds a product binary for shipping runs
this first on its own -p set, as its own invocation resolves it, and stops if any is on.
The gate runs it for every product package, with or without a binary: every workspace
member but the simulator and tool crates NOT_SHIPPED names (`product_packages`), each as
its own build, so a new crate is checked until it is named there with its reason.

It reads cargo's own resolution, never the manifests: `cargo tree -f '{p}|{f}'` prints
every package of the build with the features resolved for it, however they were turned on
(a dependency's declaration, a crate's own feature list, its `default`, the command line).
The tree's feature nodes (`-e features`) are not enough: they show what dependency edges
ask for and miss what a crate's own features turn on in its dependencies. The dependency
kinds are normal, build and dev (`-e normal,build,dev`), so features resolve as for a
build with the packages' tests: a product crate's test build is held to the rule too.

    python3 tools/provenance/feature_firewall.py [--cargo CARGO] [--manifest code/Cargo.toml] \\
        [--target TRIPLE] -p PKG [-p PKG ...] [-- extra cargo tree args]
        exit 1, naming each crate/feature that resolves, if any does
    python3 tools/provenance/feature_firewall.py [--cargo CARGO] [--manifest code/Cargo.toml] --workspace
        every product package, one build each, as the gate checks them; exit 1 if any fails
    python3 tools/provenance/feature_firewall.py --check     self-test; its resolution
        tests run `cargo tree --offline` on this workspace (no build), and are reported
        as skipped when there is no cargo or no workspace
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FEATURE = "sim-checkpoint"
# The shared crates whose `checkpoint` feature holds the checkpoint's helpers.
CHECKPOINT_CRATES = ("vigil-contract", "vigil-body")

NOT_SHIPPED = {
    "vigil-world": "one apartment's night, simulated: it turns the product crates' sim-checkpoint on",
    "vigil-wing": "the simulated care-home wing: the checkpoint itself, which turns sim-checkpoint on",
    "vigil-day": "a 24-hour day of the wing, simulated",
    "vigil-sim": "radar IQ physics and LiDAR ray casting, simulated (its tests turn vigil-contract's checkpoint on)",
    "vigil-body": "the rigged human bodies the simulator renders (it owns the gated `checkpoint`)",
    "vigil-optics": "the night-vision and depth camera optics, simulated",
    "vigil-scene": "the scene geometry the simulator builds its rooms from",
    "vigil-glb": "the simulator's compressed GLB reader",
    "vigil-mujoco": "rigid-body physics for the simulator (MuJoCo)",
    "vigil-hil": "tools: software-in-the-loop runs of the product nodes on QNX in QEMU",
    "vigil-bench": "tools: the software-in-the-loop benchmarks",
    "vigil-perception-lab": "tools: perception training and scoring",
    "vigil-provenance": "tools: provenance stamps for generated files",
    "vigil-vitals-lab": "tools: breathing-radar validation, Linux only",
    "vigil-insights-lab": "tools: insights scoring against the simulator, Linux only",
    "vigil-mapping-lab": "tools: mapping scored against the true sites, Linux only",
}
"""The workspace members the firewall does not check, each with why: the simulator and the tools
around it (README.md's status table calls each "simulated" or "tools"). Every other member is a
product package and is checked, its build and its test build (`product_packages`), so a new crate
is checked until it is named here with its reason."""


def product_packages(metadata: dict) -> list[str]:
    """The packages the firewall checks: every workspace member of `metadata` (cargo metadata)
    but NOT_SHIPPED, with or without a binary, by name."""
    members = set(metadata.get("workspace_members", []))
    return sorted(p["name"] for p in metadata.get("packages", []) if p["id"] in members and p["name"] not in NOT_SHIPPED)


def workspace_metadata(cargo: str, manifest: Path) -> dict:
    """The workspace's own packages (`cargo metadata --no-deps`)."""
    p = subprocess.run([cargo, "metadata", "--offline", "--no-deps", "--format-version", "1", "--manifest-path", str(manifest)],
                       capture_output=True, text=True)
    if p.returncode != 0:
        raise RuntimeError(f"cargo metadata failed: {p.stderr.strip()[-300:]}")
    return json.loads(p.stdout)
# `cargo tree --prefix none -f '{p}|{f}'` prints a package as
# `vigil-care v0.1.0 (/path)|default,sim-checkpoint`, ` (*)` after it when its
# dependencies were shown already.
PACKAGE_LINE = re.compile(r"^(\S+) [^|]*\|(\S*)")
CARGO = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")


def tree_command(cargo: str, manifest: Path, pkgs: list[str], target: str | None, extra: list[str]) -> list[str]:
    cmd = [cargo, "tree", "--offline", "--manifest-path", str(manifest), "-e", "normal,build,dev", "--prefix", "none", "-f", "{p}|{f}"]
    for p in pkgs:
        cmd += ["-p", p]
    if target:
        cmd += ["--target", target]
    return cmd + extra


def gated(crate: str, feature: str) -> bool:
    """A feature no shipped build may resolve."""
    return feature == FEATURE or (feature == "checkpoint" and crate in CHECKPOINT_CRATES)


def resolving(tree_out: str) -> list[str]:
    """Each gated feature the tree resolves, as `crate/feature`, sorted, each once."""
    found = set()
    for line in tree_out.splitlines():
        m = PACKAGE_LINE.match(line.strip())
        if m:
            crate = m.group(1)
            found |= {f"{crate}/{f}" for f in m.group(2).split(",") if f and gated(crate, f)}
    return sorted(found)


def check(cargo: str, manifest: Path, pkgs: list[str], target: str | None = None, extra: list[str] | None = None) -> list[str]:
    """Every problem for this -p set, as a message (empty: every gated feature is off)."""
    p = subprocess.run(tree_command(cargo, manifest, pkgs, target, extra or []), capture_output=True, text=True)
    if p.returncode != 0:
        return [f"cargo tree failed for -p {' -p '.join(pkgs)}: {p.stderr.strip()[-300:]}"]
    return [f"{cf}: resolves in a build of -p {' -p '.join(pkgs)}" for cf in resolving(p.stdout)]


class Tests(unittest.TestCase):
    def test_resolved_features_are_read_from_each_package_line(self):
        out = "\n".join([
            "vigil-nodes v0.1.0 (/r/code/crates/vigil-nodes)|default",
            "vigil-care v0.1.0 (/r/code/crates/vigil-care)|default,sim-checkpoint",
            "vigil-perception v0.1.0 (/r/code/crates/vigil-perception)|sim-checkpoint (*)",
            "vigil-care v0.1.0 (/r/code/crates/vigil-care)|default,sim-checkpoint (*)",
            "serde v1.0.228|derive,std",
            "vigil-radar v0.1.0 (/r/code/crates/vigil-radar)|sim-checkpoint-extra",
        ])
        self.assertEqual(resolving(out), ["vigil-care/sim-checkpoint", "vigil-perception/sim-checkpoint"])

    def test_a_feature_the_root_turns_on_itself_is_caught(self):
        # The blind spot of the tree's feature nodes (-e features): a product crate whose
        # own `default` lists sim-checkpoint, and what that turns on in its dependencies.
        out = "\n".join([
            "vigil-nodes v0.1.0 (/r/code/crates/vigil-nodes)|default,sim-checkpoint",
            "vigil-care v0.1.0 (/r/code/crates/vigil-care)|sim-checkpoint",
            "vigil-contract v0.1.0 (/r/code/crates/vigil-contract)|checkpoint",
        ])
        self.assertEqual(resolving(out), ["vigil-care/sim-checkpoint", "vigil-contract/checkpoint", "vigil-nodes/sim-checkpoint"])

    def test_a_tree_without_the_feature_passes(self):
        self.assertEqual(resolving("vigil-nodes v0.1.0 (/x)|\nserde v1.0.228|std\nvigil-contract v0.1.0 (/c)| (*)\n"), [])

    def test_the_shared_crates_checkpoint_is_caught_and_no_other_crates(self):
        out = "\n".join([
            "vigil-nodes v0.1.0 (/r/code/crates/vigil-nodes)|",
            "vigil-contract v0.1.0 (/r/code/crates/vigil-contract)|checkpoint",
            "some-library v2.0.0|checkpoint,std",
            "vigil-body v0.1.0 (/r/code/crates/vigil-body)|checkpoints",
        ])
        self.assertEqual(resolving(out), ["vigil-contract/checkpoint"])

    def test_a_checkpoint_arriving_through_a_dev_dependency_chain_is_named(self):
        # vigil-perception's tests reach vigil-body through vigil-optics, a dev-dependency.
        out = "\n".join([
            "vigil-perception v0.1.0 (/r/code/crates/vigil-perception)|",
            "vigil-contract v0.1.0 (/r/code/crates/vigil-contract)|",
            "[dev-dependencies]",
            "vigil-optics v0.1.0 (/r/code/crates/vigil-optics)|default",
            "vigil-body v0.1.0 (/r/code/crates/vigil-body)|checkpoint",
            "vigil-contract v0.1.0 (/r/code/crates/vigil-contract)|checkpoint",
        ])
        self.assertEqual(resolving(out), ["vigil-body/checkpoint", "vigil-contract/checkpoint"])

    def test_the_command_resolves_each_package_as_its_own_build(self):
        cmd = tree_command("cargo", Path("code/Cargo.toml"), ["vigil-nodes"], "x86_64-pc-qnx", ["--release"])
        self.assertEqual(cmd[:2], ["cargo", "tree"])
        self.assertIn("--offline", cmd)
        self.assertEqual(cmd[cmd.index("-e") + 1], "normal,build,dev")
        self.assertEqual(cmd[cmd.index("-f") + 1], "{p}|{f}")
        self.assertEqual(cmd[cmd.index("-p") + 1], "vigil-nodes")
        self.assertEqual(cmd[cmd.index("--target") + 1], "x86_64-pc-qnx")
        self.assertEqual(cmd[-1], "--release")

    def test_every_member_but_the_named_simulator_and_tools_is_checked(self):
        # A member outside NOT_SHIPPED is checked, a library-only one too and one nobody has
        # classified yet; a NOT_SHIPPED member and a dependency outside the workspace are not.
        def pkg(name):
            return {"id": f"{name} 0.1.0 (path+file:///r/code/crates/{name})", "name": name}

        meta = {"packages": [pkg(n) for n in ("vigil-care", "vigil-nodes", "vigil-world", "vigil-new", "serde")],
                "workspace_members": [pkg(n)["id"] for n in ("vigil-care", "vigil-nodes", "vigil-world", "vigil-new")]}
        self.assertEqual(product_packages(meta), ["vigil-care", "vigil-new", "vigil-nodes"])

    def test_a_failing_cargo_is_a_problem_not_a_pass(self):
        # `false` stands for a cargo that cannot resolve the tree: never read as "feature off".
        p = check(shutil.which("false") or "/bin/false", Path("code/Cargo.toml"), ["vigil-nodes"])
        self.assertEqual(len(p), 1)
        self.assertTrue(p[0].startswith("cargo tree failed"), p)


class Resolution(unittest.TestCase):
    """On this workspace, as cargo resolves it: a product crate built as it ships passes,
    and the same crate with a gated feature turned on (here on the command line, as a
    crate enabling it would) fails, naming it."""

    MANIFEST = ROOT / "code/Cargo.toml"

    def setUp(self):
        if not (self.MANIFEST.is_file() and Path(CARGO).exists()):
            self.skipTest("no cargo or no workspace here")

    def names(self, extra: list[str]) -> list[str]:
        return [m.split(":")[0] for m in check(CARGO, self.MANIFEST, ["vigil-nodes"], extra=extra)]

    def test_a_product_crate_as_it_ships_passes(self):
        self.assertEqual(self.names([]), [])

    def test_the_contracts_checkpoint_turned_on_in_a_product_crate_fails(self):
        self.assertEqual(self.names(["--features", "vigil-contract/checkpoint"]), ["vigil-contract/checkpoint"])

    def test_a_product_crates_sim_checkpoint_fails_and_names_what_it_turns_on(self):
        names = self.names(["--features", "sim-checkpoint"])
        self.assertIn("vigil-nodes/sim-checkpoint", names)
        self.assertIn("vigil-care/sim-checkpoint", names)
        self.assertIn("vigil-contract/checkpoint", names)

    def test_a_library_only_product_crate_is_checked_and_a_fault_in_it_is_found(self):
        # vigil-care has no binary: the gate checks it all the same, and its sim-checkpoint
        # turned on (here on the command line, as its own default would) fails, naming it.
        meta = workspace_metadata(CARGO, self.MANIFEST)
        care = next(p for p in meta["packages"] if p["name"] == "vigil-care")
        self.assertFalse(any("bin" in t["kind"] for t in care["targets"]), "vigil-care has no binary")
        self.assertIn("vigil-care", product_packages(meta))
        self.assertEqual(check(CARGO, self.MANIFEST, ["vigil-care"]), [])
        named = [m.split(":")[0] for m in check(CARGO, self.MANIFEST, ["vigil-care"], extra=["--features", "sim-checkpoint"])]
        self.assertEqual(named, ["vigil-care/sim-checkpoint"])

    def test_every_crate_left_out_is_a_member_of_this_workspace(self):
        members = {p["name"] for p in workspace_metadata(CARGO, self.MANIFEST)["packages"]}
        self.assertEqual(sorted(set(NOT_SHIPPED) - members), [])


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--check", action="store_true", help="self-test")
    ap.add_argument("--cargo", default=CARGO)
    ap.add_argument("--manifest", type=Path, default=ROOT / "code/Cargo.toml")
    ap.add_argument("--target")
    ap.add_argument("-p", "--package", action="append", default=[], dest="pkgs")
    ap.add_argument("--workspace", action="store_true",
                    help="every product package (product_packages), each as its own build, as the gate checks them")
    ap.add_argument("extra", nargs="*", help="after --: more cargo tree arguments (features, profile)")
    a = ap.parse_args()
    if a.check:
        suite = unittest.TestSuite([unittest.defaultTestLoader.loadTestsFromTestCase(c) for c in (Tests, Resolution)])
        r = unittest.TextTestRunner(verbosity=0).run(suite)
        counts = f"{r.testsRun} tests, {len(r.skipped)} skipped"
        print(f"check: OK ({counts})" if r.wasSuccessful() else f"check: FAILED ({counts})")
        return 0 if r.wasSuccessful() else 1
    if a.workspace:
        pkgs = product_packages(workspace_metadata(a.cargo, a.manifest))
        failing = 0
        for pkg in pkgs:
            problems = check(a.cargo, a.manifest, [pkg], a.target, a.extra)
            for p in problems:
                print(f"DEP-02 feature-firewall: {p}", file=sys.stderr)
            print(f"feature-firewall: {pkg}: {'FAIL' if problems else 'off'}")
            failing += bool(problems)
        print(f"feature-firewall: {len(pkgs)} product packages checked, {failing} failing "
              f"({len(NOT_SHIPPED)} simulator and tool crates not checked: NOT_SHIPPED)")
        return 1 if failing else 0
    if not a.pkgs:
        ap.error("give the packages the build ships (-p PKG), or --workspace")
    problems = check(a.cargo, a.manifest, a.pkgs, a.target, a.extra)
    for p in problems:
        print(f"DEP-02 feature-firewall: {p}", file=sys.stderr)
    if not problems:
        gates = ", ".join([FEATURE] + [c + "/checkpoint" for c in CHECKPOINT_CRATES])
        print(f"feature-firewall: off in -p {' -p '.join(a.pkgs)}: {gates}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
