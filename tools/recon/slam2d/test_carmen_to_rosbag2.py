"""Self-test of carmen_to_rosbag2.py on a hand-written export (no dataset).

    python -I tools/recon/slam2d/test_carmen_to_rosbag2.py      (host: the message plan)
    python3 test_carmen_to_rosbag2.py                            (recon-slam2d image: also the bag round trip)
"""

import importlib.util
import json
import math
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import carmen_to_rosbag2 as C  # noqa: E402

HAVE_ROS = importlib.util.find_spec("rosbag2_py") is not None


def export_file(d: str) -> str:
    """Two FLASER scans of 3 rays as vigil_slam_log export writes them, an ODOM between."""
    path = os.path.join(d, "x.export.jsonl")
    rows = [
        {"kind": "header", "format": C.EXPORT_FORMAT, "log": "x.clf", "sha256": "00", "laser_tag": "FLASER"},
        {"kind": "laser", "tag": "FLASER", "t": 976052857.33753, "angle_min": -math.pi / 2, "angle_increment": math.pi / 2, "fov": math.pi,
         "range_max": 80.0, "ranges": [1.5, 81.91, 2.0], "robot": [1.0, 2.0, 0.5], "laser": [1.0, 2.0, 0.5], "laser_in_base": [-0.04, 0.0, 0.0]},
        {"kind": "odom", "t": 976052857.4, "pose": [1.1, 2.0, 0.5]},
        {"kind": "laser", "tag": "FLASER", "t": 976052857.537529, "angle_min": -math.pi / 2, "angle_increment": math.pi / 2, "fov": math.pi,
         "range_max": 80.0, "ranges": [1.4, 3.0, 2.1], "robot": [1.2, 2.0, 0.6], "laser": [1.2, 2.0, 0.6], "laser_in_base": [-0.04, 0.0, 0.0]},
    ]
    with open(path, "w") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")
    return path


class Plan(unittest.TestCase):
    def test_stamps_are_whole_microseconds(self):
        self.assertEqual(C.stamp(976052857.33753), (976052857, 337530000))
        self.assertEqual(C.stamp(70.2899), (70, 289900000))
        self.assertEqual(C.stamp(1.9999996), (2, 0))

    def test_yaw_quaternion(self):
        x, y, z, w = C.yaw_quaternion(math.pi / 2)
        self.assertEqual((x, y), (0.0, 0.0))
        self.assertAlmostEqual(2 * math.atan2(z, w), math.pi / 2)

    def test_tf_then_scan_per_laser_message(self):
        with tempfile.TemporaryDirectory() as d:
            header, lasers = C.read_export(export_file(d))
        self.assertEqual(len(lasers), 2)  # the ODOM line is not a scan
        msgs = list(C.messages(lasers))
        self.assertEqual([m[0] for m in msgs], [C.TF_TOPIC, C.SCAN_TOPIC] * 2)
        self.assertEqual(msgs[0][1], msgs[1][1])
        self.assertEqual(msgs[1][1], 976052857_337530000)
        self.assertEqual(msgs[3][2]["stamp"], (976052857, 537529000))
        tf = msgs[0][2]
        self.assertEqual([(t["parent"], t["child"]) for t in tf], [("odom", "base_footprint"), ("base_footprint", "horizontal_laser_link")])
        self.assertEqual(tf[0]["xyz"], (1.0, 2.0, 0.0))
        self.assertEqual(tf[1]["xyz"], (-0.04, 0.0, 0.0))
        scan = msgs[1][2]
        self.assertAlmostEqual(scan["angle_max"], math.pi / 2)
        self.assertEqual((scan["range_min"], scan["range_max"], scan["time_increment"]), (0.0, 80.0, 0.0))
        self.assertEqual(scan["ranges"], [1.5, 81.91, 2.0])  # as logged; 81.91 > range_max is ROS's "no return"

    def test_odom_only_when_asked(self):
        with tempfile.TemporaryDirectory() as d:
            _, lasers = C.read_export(export_file(d))
        msgs = list(C.messages(lasers, with_odom=True))
        self.assertEqual([m[0] for m in msgs], [C.TF_TOPIC, C.ODOM_TOPIC, C.SCAN_TOPIC] * 2)
        self.assertEqual(msgs[1][2], msgs[0][2][0])  # the same odometry pose as the tf
        self.assertNotIn(C.ODOM_TOPIC, C.topic_types(False))

    def test_rejects_other_files(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "bad.jsonl")
            with open(p, "w") as f:
                f.write(json.dumps({"kind": "header", "format": "other"}) + "\n")
            with self.assertRaises(ValueError):
                C.read_export(p)


@unittest.skipUnless(HAVE_ROS, "rosbag2_py not importable (run inside the recon-slam2d image)")
class BagRoundTrip(unittest.TestCase):
    def test_write_and_read_back(self):
        import rosbag2_py
        from rclpy.serialization import deserialize_message
        from sensor_msgs.msg import LaserScan
        from tf2_msgs.msg import TFMessage

        with tempfile.TemporaryDirectory() as d:
            _, lasers = C.read_export(export_file(d))
            bag = os.path.join(d, "bag")
            self.assertEqual(C.write_bag(lasers, bag), 4)
            r = rosbag2_py.SequentialReader()
            r.open(rosbag2_py.StorageOptions(uri=bag, storage_id="sqlite3"), rosbag2_py.ConverterOptions("cdr", "cdr"))
            types = {t.name: t.type for t in r.get_all_topics_and_types()}
            self.assertEqual(types, C.TOPIC_TYPES)
            got = []
            while r.has_next():
                topic, data, t_ns = r.read_next()
                got.append((topic, deserialize_message(data, LaserScan if topic == C.SCAN_TOPIC else TFMessage), t_ns))
        self.assertEqual([g[0] for g in got], [C.TF_TOPIC, C.SCAN_TOPIC] * 2)
        scan = got[1][1]
        self.assertEqual((scan.header.stamp.sec, scan.header.stamp.nanosec, scan.header.frame_id), (976052857, 337530000, "horizontal_laser_link"))
        self.assertEqual(len(scan.ranges), 3)
        self.assertAlmostEqual(scan.ranges[1], 81.91, places=4)
        self.assertAlmostEqual(scan.angle_max, math.pi / 2, places=6)
        tf = got[2][1].transforms[0]
        self.assertEqual((tf.header.frame_id, tf.child_frame_id), ("odom", "base_footprint"))
        self.assertAlmostEqual(2 * math.atan2(tf.transform.rotation.z, tf.transform.rotation.w), 0.6)
        self.assertEqual(got[3][2], 976052857_537529000)

    def test_odom_round_trip(self):
        import rosbag2_py
        from nav_msgs.msg import Odometry
        from rclpy.serialization import deserialize_message

        with tempfile.TemporaryDirectory() as d:
            _, lasers = C.read_export(export_file(d))
            bag = os.path.join(d, "bag")
            self.assertEqual(C.write_bag(lasers, bag, with_odom=True), 6)
            r = rosbag2_py.SequentialReader()
            r.open(rosbag2_py.StorageOptions(uri=bag, storage_id="sqlite3"), rosbag2_py.ConverterOptions("cdr", "cdr"))
            odom = []
            while r.has_next():
                topic, data, _ = r.read_next()
                if topic == C.ODOM_TOPIC:
                    odom.append(deserialize_message(data, Odometry))
        self.assertEqual(len(odom), 2)
        self.assertEqual((odom[1].header.frame_id, odom[1].child_frame_id), ("odom", "base_footprint"))
        self.assertAlmostEqual(odom[1].pose.pose.position.x, 1.2)


if __name__ == "__main__":
    unittest.main()
