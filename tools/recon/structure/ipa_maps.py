"""The ipa_room_segmentation test maps and the settings of ipa's own evaluation.

Source: github.com/ipa320/ipa_coverage_planning at the commit pinned in
IPA_COMMIT, file ipa_room_segmentation/ros/src/evaluation_numeric_properties.cpp
(the package's evaluation of every algorithm against the ground truth):

    double map_resolution = 0.05;
    ...
    map_names.push_back("lab_ipa");          (20 floor plans)
    ...
    map_names.push_back("lab_ipa_furnitures");   (the same 20 with furniture)
    ...
    if (map.at<unsigned char>(y, x) >= 250) map.at<unsigned char>(y, x) = 255;
    else map.at<unsigned char>(y, x) = 0;
    ...
    goal.map_resolution = map_resolution; ... goal.robot_radius = 0.3;
    ...
    std::string gt_image_filename = ... + "/common/files/test_maps/" + map_name_basic + "_gt_segmentation.png";
    cv::Mat gt_map = cv::imread(gt_image_filename.c_str(),CV_8U);

and the per-algorithm settings it sends by dynamic_reconfigure (ALGORITHMS).
A furnished map is scored against its floor plan's ground truth
(map_name_basic: the name before "_furnitures").

Which maps this evaluation scores [D, fixed before any scoring]: all 40 that
ipa's own evaluation scores, the 20 plans and the 20 furnished; the room
gate is the mean over the 40, with the plan and furnished means beside it.
"""
from __future__ import annotations

IPA_REPO = "https://github.com/ipa320/ipa_coverage_planning"
IPA_COMMIT = "986c18384ed884dadd3bc857cd0c47c13b7d4716"  # noetic_dev, 2025-11-20
TEST_MAPS = "ipa_room_segmentation/common/files/test_maps"

MAP_RESOLUTION_M = 0.05
ROBOT_RADIUS_M = 0.3
FREE_MIN = 250  # ">= 250 -> 255 (free), else 0"
# The product's "occupied pixels" [D]: ipa reads every non-free pixel as an obstacle, so it has
# no unknown; the test maps carry the whole grey range (the scanned ones 205, ROS map_saver's
# unknown). Occupied is read as ROS map_server reads an occupancy image: occ = (255 - v) / 255,
# occupied when occ > occupied_thresh = 0.65, the value map_saver writes in every map's YAML
# (github.com/ros-planning/navigation, noetic-devel, map_server/src/image_loader.cpp
# "occ = (255 - color_avg) / 255.0; ... if(occ > occ_th)", map_saver.cpp "occupied_thresh: 0.65"),
# i.e. v <= 89. Every other non-free pixel is Unknown. The labels depend on the free set and the
# plan rotation only (structure.rs tests Cell::Free throughout segment_rooms); the occupied pixels
# are the keyframe points, so this choice reaches the labels only through dominant_direction.
OCCUPIED_MAX = 89
GT_THRESHOLD = 250  # computePrecisionRecall: cv::threshold(gt_map, bw_map, 250, 255, THRESH_BINARY), i.e. > 250

PLANS = [
    "lab_ipa", "lab_c_scan", "Freiburg52_scan", "Freiburg79_scan", "lab_b_scan",
    "lab_intel", "Freiburg101_scan", "lab_d_scan", "lab_f_scan", "lab_a_scan",
    "NLB", "office_a", "office_b", "office_c", "office_d",
    "office_e", "office_f", "office_g", "office_h", "office_i",
]
MAPS = PLANS + [p + "_furnitures" for p in PLANS]

# evaluation_numeric_properties.cpp, the drc.setConfig calls per algorithm.
ALGORITHMS = {
    1: ("morphological", {
        "room_segmentation_algorithm": 1,
        "room_area_factor_lower_limit_morphological": 0.8,
        "room_area_factor_upper_limit_morphological": 47.0,
    }),
    2: ("distance", {
        "room_segmentation_algorithm": 2,
        "room_area_factor_lower_limit_distance": 0.35,
        "room_area_factor_upper_limit_distance": 163.0,
    }),
    3: ("voronoi", {
        "room_segmentation_algorithm": 3,
        "room_area_factor_lower_limit_voronoi": 0.1,
        "room_area_factor_upper_limit_voronoi": 1000000.0,
        "voronoi_neighborhood_index": 280,
        "max_iterations": 150,
        "min_critical_point_distance_factor": 0.5,
        "max_area_for_merging": 12.5,
    }),
}


def names(path: str = "") -> list[str]:
    """A map set's names: one per line in `path` (another set drawn as ipa's maps are drawn, a
    <name>.png and a <name>_gt_segmentation.png each: Amendment 4's CubiCasa5K rasters), or ipa's
    40 when no file is given."""
    if not path:
        return list(MAPS)
    from pathlib import Path

    out = [s.strip() for s in Path(path).read_text().split() if s.strip()]
    if len(set(out)) != len(out):
        raise ValueError(f"{path}: a name appears twice")
    return out


def plans_of(names_: list[str]) -> list[str]:
    """The ground truths a set of maps needs (a furnished map shares its plan's), in order."""
    seen: list[str] = []
    for n in names_:
        if plan_of(n) not in seen:
            seen.append(plan_of(n))
    return seen


def plan_of(name: str) -> str:
    """The floor plan whose ground truth scores this map."""
    pos = name.find("_furnitures")
    return name if pos < 0 else name[:pos]


def binarize(gray):
    """ipa's evaluation input: >= 250 is free (255), everything else occupied (0)."""
    import numpy as np

    return np.where(np.asarray(gray) >= FREE_MIN, 255, 0).astype(np.uint8)


if __name__ == "__main__":
    import sys

    if sys.argv[1:] != ["--list"]:
        sys.exit("usage: ipa_maps.py --list")
    print(" ".join(MAPS))
