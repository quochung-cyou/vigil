"""Camera and pose conventions of the three RGB-D datasets, quoted from their official sources.

Every value a reader below uses comes from a page or file quoted in SOURCES, with its URL. What
the sources leave open is settled on the data by consistency.py (ground-truth poses against the
depth images) and recorded here as a constant with the result that fixed it; `rgbd_slam.py
check-conventions` re-runs that check and fails if the data disagree with a constant. Values
marked [D] are design choices of this evaluation.

Pose convention used for scoring: a pose is camera-to-world, T_wc (a point p_c in the camera's
optical frame maps to T_wc p_c in the world), and the camera frame is the optical frame of
OpenCV and of both SLAM systems: x right, y down, z forward (fy > 0), right-handed.

ICL-NUIM is the exception among the three. Its TUM-format poses (livingRoom<k>n.gt.freiburg)
are POV-Ray's camera in POV-Ray's left-handed world, and its TUM-compatible PNGs agree with them
only under codes.html's negative fy (ICL_CHECK below: median depth residual 6.7 mm with fy < 0,
44 mm with fy > 0, on kt0). A system that assumes fy > 0 (both do) reconstructs the scene in a
right-handed frame, the mirror image of those numbers, and no rigid alignment undoes a mirror.
The ground truth is therefore scored as GT' = S T S with S = diag(1, -1, 1, 1): the world and the
camera frame mirrored in y together, a proper rigid motion that projects exactly as T does with
fy < 0 (so it is the same ground truth, written for a right-handed optical frame). aligned.tum is
written back in the file's own convention, S T S again, so it can replace the file's poses.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np

# --------------------------------------------------------------------------------------------
# Sources, quoted (fetched 2026-11-14).
# --------------------------------------------------------------------------------------------

NICE_SLAM_COMMIT = "7af15cc33729aa5a8ca052908d96f495e34ab34c"  # cvg/nice-slam master, 2022-08-15
RTABMAP_COMMIT = "63d82184b61550ea55a6a7b0748976551fd303d0"  # introlab/rtabmap master the image was built from (see SOURCES)
ORBSLAM3_COMMIT = "0df83dde1c85c7ab91a0d47de7a29685d046f637"  # UZ-SLAMLab/ORB_SLAM3 tag v1.0-release
PANGOLIN_COMMIT = "dd801d244db3a8e27b7fe8020cd751404aa818fd"  # stevenlovegrove/Pangolin tag v0.6

SOURCES: dict[str, tuple[str, tuple[str, ...]]] = {
    "tum-file-formats": (
        "https://cvg.cit.tum.de/data/datasets/rgbd-dataset/file_formats",
        (
            "The depth images are scaled by a factor of 5000, i.e., a pixel value of 5000 in the depth image "
            "corresponds to a distance of 1 meter from the camera, 10000 to 2 meter distance, etc. A pixel value "
            "of 0 means missing value/no data.",
            "The format of each line is 'timestamp tx ty tz qx qy qz qw'",
            "tx ty tz (3 floats) give the position of the optical center of the color camera with respect to the "
            "world origin as defined by the motion capture system.",
            "qx qy qz qw (4 floats) give the orientation of the optical center of the color camera in form of a "
            "unit quaternion with respect to the world origin as defined by the motion capture system.",
            "Z = depth_image[v,u] / factor; X = (u - cx) * Z / fx; Y = (v - cy) * Z / fy;",
            "Freiburg 2 RGB 520.9 521.0 325.1 249.7 0.2312 -0.7849 -0.0033 -0.0001 0.9172",
            "Note: We recommend to use the ROS default parameter set (i.e., without undistortion), as "
            "undistortion of the pre-registered depth images is not trivial.",
            "Note: We already pre-scaled the depth images of all sequences accordingly, so that no action on your "
            "side is necessary.",
        ),
    ),
    "tum-tools": (
        "https://cvg.cit.tum.de/data/datasets/rgbd-dataset/tools",
        (
            "Based on this association, we align the true and the estimated trajectory using singular value "
            "decomposition.",
            "--max_difference MAX_DIFFERENCE maximally allowed time difference for matching entries (default: 0.02)",
            "In contrast, the RPE is well-suited for measuring the drift of a visual odometry system, for example "
            "the drift per second.",
            "--fixed_delta only consider pose pairs that have a distance of delta delta_unit (e.g., for evaluating "
            "the drift per second/meter/radian)",
            "--delta DELTA delta for evaluation (default: 1.0)",
            "--delta_unit DELTA_UNIT unit of delta (options: 's' for seconds, 'm' for meters, 'rad' for radians, "
            "'f' for frames; default: 's')",
        ),
    ),
    "icl-codes": (
        "https://www.doc.ic.ac.uk/~ahanda/VaFRIC/codes.html",
        (
            "Use the following camera calibration matrix, K 481.20, 0, 319.50 0, -480.00, 239.50 0, 0, 1",
            "Note that the focal length on the y-axis is negative. Your projections will not work properly if you "
            "do not use the negative focal length.",
            "The poses are represented with respect to POVRay world frame of reference, i.e. Tpov_cam and it reads "
            "as pose of camera with respect to POVRay world.",
        ),
    ),
    "icl-dataset": (
        "https://www.doc.ic.ac.uk/~ahanda/VaFRIC/iclnuim.html",
        (
            "All data is compatible with the evaluation tools available for the TUM RGB-D dataset, and if your "
            "system can take TUM RGB-D format PNGs as input, our TUM RGB-D Compatible data will also work (given "
            "the correct camera parameters, provided here, while the TUM RGB-D PNG format is described here).",
            "Living Room 'lr kt0' Number of Images: 1510. Size: 3.3G Frame Rate: 30Hz Total Time: 51 secs",
            "Living Room 'lr kt1' Number of Images: 967. Frame Rate: 30Hz",
            "Living Room 'lr kt2' Number of Images: 882. Frame Rate: 30Hz",
            "Living Room 'lr kt3' Number of Images: 1242. Frame Rate: 30Hz",
        ),
    ),
    "nice-slam-replica-config": (
        f"https://github.com/cvg/nice-slam/blob/{NICE_SLAM_COMMIT}/configs/Replica/replica.yaml",
        ("cam: H: 680 W: 1200 fx: 600.0 fy: 600.0 cx: 599.5 cy: 339.5 png_depth_scale: 6553.5 crop_edge: 0",),
    ),
    "nice-slam-loader": (
        f"https://github.com/cvg/nice-slam/blob/{NICE_SLAM_COMMIT}/src/utils/datasets.py",
        (
            "self.color_paths = sorted(glob.glob(f'{self.input_folder}/results/frame*.jpg'))",
            "self.depth_paths = sorted(glob.glob(f'{self.input_folder}/results/depth*.png'))",
            "c2w = np.array(list(map(float, line.split()))).reshape(4, 4)",
            "c2w[:3, 1] *= -1",
            "c2w[:3, 2] *= -1",
            "depth_data = depth_data.astype(np.float32) / self.png_depth_scale",
        ),
    ),
    "rtabmap-rgbd-dataset": (
        f"https://github.com/introlab/rtabmap/blob/{RTABMAP_COMMIT}/tools/RgbdDataset/main.cpp",
        (
            'containing least rgb_sync and depth_sync folders. These folders contain synchronized images using '
            'associate.py tool (use tool version from https://gist.github.com/matlabbe/484134a2d9da8ad425362c6669824798). '
            'If "groundtruth.txt" is found in the sequence folder, they will be saved in the database.',
            "Transform opticalRotation(0,0,1,0, -1,0,0,0, 0,-1,0,0);",
            "float depthFactor = 5.0f;",
            'else if(sequenceName.find("freiburg2") != std::string::npos) { model = CameraModel(outputName+"_calib", '
            "520.9, 521.0, 325.1, 249.7, opticalRotation, 0, cv::Size(640,480)); }",
            'printf("ERROR: Dataset %s is not supported. Update rgbd_dataset tool to include the right calibration '
            'parameter for this dataset!\\n", sequenceName.c_str());',
            "if(cameraThread.camera()->init(path, outputName+\"_calib\"))",
            'std::string pathTrajectory = output+"/"+outputName+"_poses.txt";',
            'std::string pathErrors = output+"/"+outputName+"_rmse.txt";',
        ),
    ),
    "rtabmap-camera-model-save": (
        f"https://github.com/introlab/rtabmap/blob/{RTABMAP_COMMIT}/corelib/src/CameraModel.cpp",
        (
            "if(!filePath.empty() && (!K_.empty() || !D_.empty() || !R_.empty() || !P_.empty()))",
            'UERROR("Cannot save calibration to \\"%s\\" because it is empty.", filePath.c_str());',
        ),
    ),
    "rtabmap-export-poses": (
        f"https://github.com/introlab/rtabmap/blob/{RTABMAP_COMMIT}/corelib/src/Graph.cpp",
        (
            "int format, // 0=Raw, 1=RGBD-SLAM motion capture (10=without change of coordinate frame, 11=10+ID)",
            "// put the pose in rgbd-slam world reference Transform t( 0, 0, 1, 0, 0, -1, 0, 0, 1, 0, 0, 0); "
            "pose = t.inverse() * pose; t = Transform( 0, 0, 1, 0, -1, 0, 0, 0, 0,-1, 0, 0); "
            "pose = t.inverse() * pose * t;",
            "t = util3d::transformFromXYZCorrespondencesSVD(cloud2, cloud1);",
        ),
    ),
    "rtabmap-filename-stamps": (
        f"https://github.com/introlab/rtabmap/blob/{RTABMAP_COMMIT}/corelib/src/CameraImages.cpp",
        (
            "// format is text_1223445645.12334_text.png or text_122344564512334_text.png",
            "if(stamp > 0.0) { _stamps.push_back(stamp); } else { UERROR(\"Conversion filename to timestamp "
            "failed! (filename=%s)\", iter->c_str()); }",
        ),
    ),
    "rtabmap-intermediate-nodes": (
        f"https://github.com/introlab/rtabmap/blob/{RTABMAP_COMMIT}/corelib/include/rtabmap/core/Parameters.h",
        (
            'RTABMAP_PARAM(Rtabmap, DetectionRate, float, 1, "Detection rate (Hz). RTAB-Map will filter input '
            'images to satisfy this rate.");',
            "RTABMAP_PARAM(Rtabmap, CreateIntermediateNodes, bool, false, uFormat(\"Create intermediate nodes "
            "between loop closure detection. Only used when %s>0.\", kRtabmapDetectionRate().c_str()));",
        ),
    ),
    "orbslam3-rgbd-tum": (
        f"https://github.com/UZ-SLAMLab/ORB_SLAM3/blob/{ORBSLAM3_COMMIT}/Examples/RGB-D/rgbd_tum.cc",
        (
            "Usage: ./rgbd_tum path_to_vocabulary path_to_settings path_to_sequence path_to_association",
            "ORB_SLAM3::System SLAM(argv[1],argv[2],ORB_SLAM3::System::RGBD,true);",
            'SLAM.SaveTrajectoryTUM("CameraTrajectory.txt");',
        ),
    ),
    "orbslam3-tum2": (
        f"https://github.com/UZ-SLAMLab/ORB_SLAM3/blob/{ORBSLAM3_COMMIT}/Examples/RGB-D/TUM2.yaml",
        (
            "Camera1.fx: 520.908620 Camera1.fy: 521.007327 Camera1.cx: 325.141442 Camera1.cy: 249.701764",
            "Camera1.k1: 0.231222 Camera1.k2: -0.784899 Camera1.p1: -0.003257 Camera1.p2: -0.000105 "
            "Camera1.k3: 0.917205",
            "RGBD.DepthMapFactor: 5208.0",
        ),
    ),
    "matlabbe-associate": (
        "https://gist.github.com/matlabbe/484134a2d9da8ad425362c6669824798 (revision 3925df4f)",
        (
            "potential_matches = [(abs(a - (b + offset)), a, b) for a in first_keys for b in second_keys if "
            "abs(a - (b + offset)) < max_difference]",
            "parser.add_argument('--max_difference', help='maximally allowed time difference for matching "
            "entries (default: 0.02)',default=0.02)",
            'shutil.move(" ".join(first_list[a]), "rgb_sync/" + " ".join(first_list[a]).split("/")[1])',
        ),
    ),
}


# --------------------------------------------------------------------------------------------
# Dataset specifications.
# --------------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Intrinsics:
    width: int
    height: int
    fx: float
    fy: float
    cx: float
    cy: float

    def k(self) -> np.ndarray:
        return np.array([[self.fx, 0.0, self.cx], [0.0, self.fy, self.cy], [0.0, 0.0, 1.0]])


@dataclass(frozen=True)
class DatasetSpec:
    key: str  # the dataset directory under data/ (fetch.py's key)
    sequences: tuple[str, ...]
    # The pinhole model the evaluation gives a system that has no published calibration for the
    # data, and that the convention check uses.
    intrinsics: Intrinsics
    intrinsics_source: str
    depth_per_metre: float  # PNG value of 1 m in the dataset's own depth files
    depth_source: str
    # Index-keyed data (no real timestamps): the systems get stamp = STAMP_BASE_S + index / rate_hz.
    rate_hz: float
    rate_source: str
    gt_key: str  # "stamp" (seconds, TUM) or "index" (frame number, ICL-NUIM and Replica)
    # Relative pose error step, in the units of the ground truth's key (seconds or frames).
    rpe_delta: float
    rpe_delta_source: str
    # "right": the file's poses are T_wc of the right-handed optical frame (fy > 0) as they are.
    # "left": they are a left-handed camera in a left-handed world (fy < 0 projects them), scored
    # as S T S, S = diag(1, -1, 1, 1) (module docstring).
    gt_handedness: str = "right"
    # Ground-truth key of frame i is i + gt_index_offset (index-keyed data only).
    gt_index_offset: int = 0
    notes: tuple[str, ...] = field(default_factory=tuple)


# Systems need stamps > 0 (RTAB-Map drops a frame named "0.png", rtabmap-filename-stamps above).
STAMP_BASE_S = 1.0  # [D]

# TUM's association tolerance (tum-tools, --max_difference default), used for rgb-depth pairs and
# for estimate-to-ground-truth association on every dataset.
MAX_DIFFERENCE_S = 0.02

DATASETS: dict[str, DatasetSpec] = {
    "tum": DatasetSpec(
        key="tum",
        sequences=("pioneer_360", "pioneer_slam", "pioneer_slam2", "pioneer_slam3"),
        intrinsics=Intrinsics(640, 480, 520.9, 521.0, 325.1, 249.7),
        intrinsics_source="tum-file-formats: Freiburg 2 RGB (the values rtabmap-rgbd_dataset uses for freiburg2)",
        depth_per_metre=5000.0,
        depth_source="tum-file-formats: scaled by a factor of 5000",
        rate_hz=30.0,
        rate_source="not used: TUM frames carry their own timestamps",
        gt_key="stamp",
        rpe_delta=1.0,
        rpe_delta_source="tum-tools: evaluate_rpe.py --delta default 1.0 with --delta_unit default 's' (drift per second)",
        notes=(
            "Each system gets TUM's frames with its own published Freiburg 2 calibration: rtabmap-rgbd_dataset "
            "picks 520.9/521.0/325.1/249.7 without distortion and depth factor 5000 from the folder name; "
            "ORB-SLAM3's TUM2.yaml has 520.908620/521.007327/325.141442/249.701764 with distortion and "
            "RGBD.DepthMapFactor 5208 (TUM says the depth is pre-scaled already).",
        ),
    ),
    "icl": DatasetSpec(
        key="icl",
        sequences=("kt0", "kt1", "kt2", "kt3"),
        # The systems get |fy| (both need fy > 0); the ground truth is mirrored to match (gt_handedness).
        intrinsics=Intrinsics(640, 480, 481.2, 480.0, 319.5, 239.5),
        intrinsics_source="icl-codes: K = [481.20 0 319.50; 0 -480.00 239.50; 0 0 1]; the systems get fy = +480 and "
                          "the ground truth is mirrored to the right-handed optical frame (ICL_CHECK)",
        depth_per_metre=5000.0,
        depth_source="icl-dataset: TUM RGB-D compatible PNGs (tum-file-formats: factor 5000); confirmed by ICL_CHECK",
        rate_hz=30.0,
        rate_source="icl-dataset: Frame Rate: 30Hz",
        gt_key="index",
        rpe_delta=30.0,
        rpe_delta_source="1 s (tum-tools default) at the dataset's 30 Hz (icl-dataset) = 30 frames",
        gt_handedness="left",
        # associations.txt numbers the images from 0, gt.freiburg its poses from 1; image k has the
        # pose numbered k (the TUM tools' association by equal stamps), image 0 none (ICL_CHECK).
        gt_index_offset=0,
    ),
    "replica-renders": DatasetSpec(
        key="replica-renders",
        sequences=("room0", "room1", "room2", "office0", "office1", "office2", "office3", "office4"),
        intrinsics=Intrinsics(1200, 680, 600.0, 600.0, 599.5, 339.5),
        intrinsics_source="nice-slam-replica-config: H 680, W 1200, fx = fy = 600.0, cx 599.5, cy 339.5",
        depth_per_metre=6553.5,
        depth_source="nice-slam-replica-config: png_depth_scale 6553.5 (nice-slam-loader divides by it)",
        rate_hz=30.0,
        rate_source="[D] the renders have no frame rate; 30 Hz, as the other two datasets",
        gt_key="index",
        rpe_delta=30.0,
        rpe_delta_source="[D] 30 frames (1 s at the assumed 30 Hz)",
        notes=(
            "traj.txt holds one row-major 4x4 camera-to-world per line; NICE-SLAM negates its y and z columns "
            "to reach its own OpenGL-style camera, so as read it is the optical frame (settled by REPLICA_CHECK).",
        ),
    ),
}


# What `rgbd_slam.py check-conventions` found on the data (2026-11-14; 24 frame pairs 15 frames
# apart per sequence, every 8th pixel): the hypothesis with the lowest median depth residual,
# the runner-up, and the same pose kind and offset with the other sign of fy. Full tables in
# work/rgbdslam/conventions/<dataset>_<sequence>.json.
CHECKS: dict[str, str] = {
    "ICL_CHECK": "fy<0, camera-to-world, image k has pose k, on all four: kt0 6.7 mm (offset +1: 7.3, fy>0: 44.2); "
                 "kt1 8.1 (offset -1: 9.2, fy>0: 41.8); kt2 9.8 (offset -1: 12.2, fy>0: 41.5); "
                 "kt3 6.8 (offset +1: 8.1, fy>0: 22.4)",
    "TUM_CHECK": "fy>0, camera-to-world (tum-file-formats), on all four: pioneer_360 49.0 mm (fy<0: 131.5); "
                 "pioneer_slam 24.9 (66.8); pioneer_slam2 32.9 (67.1); pioneer_slam3 21.3 (41.9)",
    "REPLICA_CHECK": "fy>0, camera-to-world, line i of traj.txt is frame i, on all eight: room0 1.0 mm (offset -1: 4.5, "
                     "fy<0: 66.6); room1 0.7 (4.3, 75.3); room2 0.7 (3.7, 94.4); office0 0.6 (4.3, 65.2); "
                     "office1 0.5 (2.4, 49.4); office2 0.7 (4.6, 123.3); office3 0.9 (6.2, 85.8); "
                     "office4 0.7 (6.1, 106.3)",
}


def spec(dataset: str) -> DatasetSpec:
    if dataset not in DATASETS:
        raise SystemExit(f"unknown dataset {dataset!r}; known: {', '.join(DATASETS)}")
    return DATASETS[dataset]


MIRROR_Y = np.diag([1.0, -1.0, 1.0, 1.0])


def to_optical(ds: DatasetSpec, t: np.ndarray) -> np.ndarray:
    """A ground-truth pose as read -> T_wc of the right-handed optical frame (module docstring)."""
    return MIRROR_Y @ t @ MIRROR_Y if ds.gt_handedness == "left" else t


def from_optical(ds: DatasetSpec, t: np.ndarray) -> np.ndarray:
    """The inverse of to_optical (S is its own inverse): a scored pose back in the file's convention."""
    return MIRROR_Y @ t @ MIRROR_Y if ds.gt_handedness == "left" else t


def expected_check(ds: DatasetSpec) -> tuple[int, str, int]:
    """The (fy sign, pose kind, offset) the convention check must find on the raw file."""
    return (-1 if ds.gt_handedness == "left" else 1), "c2w", ds.gt_index_offset


def sequence_dir_name(dataset: str, sequence: str) -> str:
    """The name of a sequence's input view: rtabmap-rgbd_dataset picks its calibration from this
    name (rtabmap-rgbd-dataset), so TUM's keeps "freiburg2" and no other may contain "freiburg"."""
    if dataset == "tum":
        return f"rgbd_dataset_freiburg2_{sequence}"
    name = f"{dataset.replace('-', '_')}_{sequence}"
    assert "freiburg" not in name
    return name
