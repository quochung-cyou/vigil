"""ipa_room_segmentation's side of S1, run inside the ROS Noetic container (run.sh).

  python3 -I ipa_container.py decode  --maps DIR --out DIR [--names FILE] [--map-pattern P] [--gt-pattern P]
      (patterns under DIR with {name}; defaults ipa's: {name}.png and {name}_gt_segmentation.png;
      --gt-pattern "" decodes the maps only)
      Every test map of ipa's evaluation and its ground truth read as ipa reads
      them (cv2.imread(path, 0), the grey conversion of cv::imread(path, 0) and
      of cv::imread(path, CV_8U), CV_8U == 0), written as 8-bit PGM with an
      index (source sha256, size, grey-level counts). Ours and ipa's then start
      from the same pixels.
  python3 -I ipa_container.py segment --decoded DIR --out DIR [--algorithms 1,2,3] [--maps a,b | --names FILE]

  --names FILE: another map set drawn as ipa's maps are (<name>.png and
  <name>_gt_segmentation.png in --maps; Amendment 4's CubiCasa5K rasters); default ipa's 40.
  segment also takes --resolution M (the goal's map_resolution; default 0.05) and
  --override ALGO:PARAM=VALUE (one of ipa_maps.ALGORITHMS' settings; Amendment 7's frozen
  morphological limits); both are recorded in runs.json "_settings".
      Each decoded map binarised as ipa's evaluation does (>= 250 free) and sent
      to the running room_segmentation_server (the package's own launch file)
      with the evaluation's goal and its per-algorithm dynamic_reconfigure
      settings (ipa_maps.ALGORITHMS); the returned 32SC1 segmentation is
      written as 16-bit PGM, with the run time and room count in runs.json.
  python3 -I ipa_container.py --self-test

The ROS Python packages are put on sys.path explicitly (-I ignores PYTHONPATH).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

import numpy as np  # noqa: E402

import ipa_maps  # noqa: E402
import pnm  # noqa: E402

ROS_PY = ["/opt/ros/noetic/lib/python3/dist-packages"]
SERVER = "/room_segmentation/room_segmentation_server"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def grey_levels(a: np.ndarray) -> dict[str, int]:
    v, n = np.unique(a, return_counts=True)
    return {str(int(k)): int(c) for k, c in zip(v, n)}


def cmd_decode(args) -> int:
    import cv2

    maps, out = Path(args.maps), Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    index = {"cv2": cv2.__version__, "maps": {}, "gt": {}, "map_pattern": args.map_pattern, "gt_pattern": args.gt_pattern}
    names = ipa_maps.names(args.names)
    for name in names:
        src = maps / args.map_pattern.format(name=name)
        g = cv2.imread(str(src), 0)
        if g is None:
            raise SystemExit(f"cannot read {src}")
        pnm.write(out / f"{name}.pgm", g)
        index["maps"][name] = {"source": str(src.relative_to(maps)), "sha256": sha256(src), "w": g.shape[1], "h": g.shape[0], "grey_levels": grey_levels(g)}
    for plan in (ipa_maps.plans_of(names) if args.gt_pattern else []):
        src = maps / args.gt_pattern.format(name=plan)
        g = cv2.imread(str(src), 0)  # CV_8U == 0 == IMREAD_GRAYSCALE, as computePrecisionRecall's caller
        if g is None:
            raise SystemExit(f"cannot read {src}")
        pnm.write(out / f"{plan}_gt.pgm", g)
        index["gt"][plan] = {"source": str(src.relative_to(maps)), "sha256": sha256(src), "w": g.shape[1], "h": g.shape[0], "grey_levels": grey_levels(g)}
    # A maps-only decode (--gt-pattern "") keeps the index of an earlier decode's ground truths.
    old = out / "index.json"
    if not args.gt_pattern and old.exists():
        index["gt"] = json.loads(old.read_text()).get("gt", {})
    old.write_text(json.dumps(index, indent=1, sort_keys=True))
    print(f"decoded {len(index['maps'])} maps and {len(index['gt'])} ground truths into {out}")
    return 0


def labels_to_pgm16(seg: np.ndarray) -> np.ndarray:
    """A 32SC1 segmentation as 16-bit samples; refuses labels outside 0..65535."""
    seg = np.asarray(seg)
    if seg.size and (int(seg.min()) < 0 or int(seg.max()) > 65535):
        raise ValueError(f"labels {int(seg.min())}..{int(seg.max())} do not fit 16 bits")
    return seg.astype(np.uint16)


def configs(overrides: list[str]) -> dict[int, tuple[str, dict]]:
    """ipa_maps.ALGORITHMS with ALGO:PARAM=VALUE overrides applied (Amendment 7: morphological at the
    limits Amendment 6 froze, 1:room_area_factor_upper_limit_morphological=6.0 ...). A parameter
    the algorithm's own settings do not name is refused, so a typo cannot pass silently."""
    out = {k: (name, dict(cfg)) for k, (name, cfg) in ipa_maps.ALGORITHMS.items()}
    for o in overrides:
        head, _, value = o.partition("=")
        algo, _, param = head.partition(":")
        k = int(algo)
        if k not in out or param not in out[k][1] or param == "room_segmentation_algorithm" or not value:
            raise ValueError(f"override {o!r}: not ALGO:PARAM=VALUE for one of algorithm {algo}'s settings")
        old = out[k][1][param]
        out[k][1][param] = type(old)(float(value)) if isinstance(old, int) else float(value)
    return out


def goal_for(binary: np.ndarray, algorithm: int, resolution_m: float = ipa_maps.MAP_RESOLUTION_M):
    """The evaluation's goal (evaluation_numeric_properties.cpp), with the algorithm also named in it,
    at the maps' resolution (ipa's 0.05 m; Amendment 7's training rasters 0.04 m)."""
    from cv_bridge import CvBridge
    from ipa_building_msgs.msg import MapSegmentationGoal

    goal = MapSegmentationGoal()
    goal.input_map = CvBridge().cv2_to_imgmsg(binary, encoding="mono8")
    goal.map_origin.position.x = 0
    goal.map_origin.position.y = 0
    goal.map_resolution = resolution_m
    goal.return_format_in_meter = False
    goal.return_format_in_pixel = True
    goal.robot_radius = ipa_maps.ROBOT_RADIUS_M
    goal.room_segmentation_algorithm = algorithm
    return goal


def cmd_segment(args) -> int:
    for p in ROS_PY + args.ros_path:
        sys.path.insert(0, p)
    import actionlib
    import dynamic_reconfigure.client
    import rospy
    from cv_bridge import CvBridge
    from ipa_building_msgs.msg import MapSegmentationAction

    decoded, out = Path(args.decoded), Path(args.out)
    algorithms = [int(a) for a in args.algorithms.split(",")]
    names = args.maps.split(",") if args.maps else ipa_maps.names(args.names)
    rospy.init_node("recon_structure_ipa_client", anonymous=True)
    ac = actionlib.SimpleActionClient(SERVER, MapSegmentationAction)
    if not ac.wait_for_server(rospy.Duration(args.timeout_s)):
        raise SystemExit(f"no action server at {SERVER}")
    drc = dynamic_reconfigure.client.Client(SERVER, timeout=args.timeout_s)
    runs_path = out / "runs.json"
    runs = json.loads(runs_path.read_text()) if runs_path.exists() else {}
    algo_cfg = configs(args.override)
    runs["_settings"] = {"resolution_m": args.resolution, "robot_radius_m": ipa_maps.ROBOT_RADIUS_M, "overrides": args.override,
                         "configs": {algo_cfg[k][0]: algo_cfg[k][1] for k in algorithms}}
    for name in names:
        binary = ipa_maps.binarize(pnm.read(decoded / f"{name}.pgm"))
        for k in algorithms:
            algo, config = algo_cfg[k]
            drc.update_configuration(config)
            t0 = time.monotonic()
            ac.send_goal(goal_for(binary, k, args.resolution))
            ok = ac.wait_for_result(rospy.Duration(args.timeout_s))
            runtime = time.monotonic() - t0
            if not ok:
                ac.cancel_goal()
                runs[f"{algo}/{name}"] = {"ok": False, "runtime_s": runtime}
                print(f"{algo} {name}: no result in {args.timeout_s} s", flush=True)
                continue
            res = ac.get_result()
            seg = CvBridge().imgmsg_to_cv2(res.segmented_map, desired_encoding="32SC1")
            (out / algo).mkdir(parents=True, exist_ok=True)
            pnm.write(out / algo / f"{name}.pgm", labels_to_pgm16(seg))
            labels = sorted(int(v) for v in np.unique(seg) if v != 0)
            runs[f"{algo}/{name}"] = {
                "ok": True, "runtime_s": runtime, "rooms": len(res.room_information_in_pixel),
                "labels": len(labels), "max_label": labels[-1] if labels else 0,
            }
            print(f"{algo} {name}: {len(res.room_information_in_pixel)} rooms in {runtime:.1f} s", flush=True)
            runs_path.write_text(json.dumps(runs, indent=1, sort_keys=True))
    return 0


def self_test() -> int:
    import unittest

    class T(unittest.TestCase):
        def test_binarize_is_the_evaluations(self):
            g = np.array([[0, 249, 250, 255]], dtype=np.uint8)
            self.assertEqual(ipa_maps.binarize(g).tolist(), [[0, 0, 255, 255]])

        def test_labels_fit_or_refuse(self):
            self.assertEqual(labels_to_pgm16(np.array([[0, 7, 65280]], dtype=np.int32)).dtype, np.uint16)
            with self.assertRaises(ValueError):
                labels_to_pgm16(np.array([[70000]], dtype=np.int32))
            with self.assertRaises(ValueError):
                labels_to_pgm16(np.array([[-1]], dtype=np.int32))

        def test_furnished_maps_take_their_plans_ground_truth(self):
            self.assertEqual(ipa_maps.plan_of("office_a_furnitures"), "office_a")
            self.assertEqual(ipa_maps.plan_of("lab_ipa"), "lab_ipa")
            self.assertEqual(len(ipa_maps.MAPS), 40)
            self.assertEqual(ipa_maps.names(), ipa_maps.MAPS)

        def test_overrides_change_only_the_named_setting(self):
            c = configs(["1:room_area_factor_upper_limit_morphological=6.0", "1:room_area_factor_lower_limit_morphological=0.2"])
            self.assertEqual(c[1][1]["room_area_factor_upper_limit_morphological"], 6.0)
            self.assertEqual(c[1][1]["room_area_factor_lower_limit_morphological"], 0.2)
            self.assertEqual(c[2], ipa_maps.ALGORITHMS[2])
            self.assertEqual(ipa_maps.ALGORITHMS[1][1]["room_area_factor_upper_limit_morphological"], 47.0)  # untouched
            self.assertEqual(configs(["3:voronoi_neighborhood_index=300"])[3][1]["voronoi_neighborhood_index"], 300)
            for bad in ("1:room_area_factor_upper_limit_distance=6", "9:x=1", "1:room_segmentation_algorithm=2", "1:max_iterations="):
                with self.assertRaises(ValueError):
                    configs([bad])
            self.assertEqual(ipa_maps.plans_of(["a", "a_furnitures", "b"]), ["a", "b"])

    r = unittest.TextTestRunner(verbosity=1).run(unittest.defaultTestLoader.loadTestsFromTestCase(T))
    return 0 if r.wasSuccessful() else 1


def main(argv=None) -> int:
    if argv is None:
        argv = sys.argv[1:]
    if argv == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    d = sub.add_parser("decode")
    d.add_argument("--maps", required=True)
    d.add_argument("--out", required=True)
    d.add_argument("--names", default="", help="a names file (one map per line); default ipa's 40")
    d.add_argument("--map-pattern", default="{name}.png", help="each map's file under --maps (the sim apartments: {name}/map.pgm)")
    d.add_argument("--gt-pattern", default="{name}_gt_segmentation.png", help="each ground truth's file under --maps; empty: maps only")
    s = sub.add_parser("segment")
    s.add_argument("--decoded", required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--algorithms", default="1,2,3")
    s.add_argument("--maps", default="", help="comma-separated names (a subset)")
    s.add_argument("--names", default="", help="a names file (one map per line); default ipa's 40")
    s.add_argument("--timeout-s", type=float, default=3600.0)
    s.add_argument("--resolution", type=float, default=ipa_maps.MAP_RESOLUTION_M, help="the goal's map_resolution, m per pixel")
    s.add_argument("--override", action="append", default=[], help="ALGO:PARAM=VALUE, one of ipa_maps.ALGORITHMS' settings")
    s.add_argument("--ros-path", action="append", default=[], help="extra ROS Python path (the workspace's devel)")
    a = ap.parse_args(argv)
    return {"decode": cmd_decode, "segment": cmd_segment}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
