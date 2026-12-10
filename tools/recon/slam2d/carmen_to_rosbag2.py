"""A CARMEN log as a rosbag2, for the T1 baselines (Cartographer, slam_toolbox).

The log is read through the product's own adapter, `vigil_slam_log export`
(code/crates/vigil-mapping-lab/src/bin/vigil_slam_log.rs, which quotes the CARMEN
sources for every field), so the baselines get the scans and odometry the
product gets. One bag per log, the same bag for both baselines:

- `/scan`, sensor_msgs/msg/LaserScan, frame `horizontal_laser_link`, one per laser
  message, stamped with its ipc timestamp: angle_min (CARMEN's start angle plus
  the laser's heading on the robot), angle_increment, angle_max = angle_min +
  (n - 1) increment, range_min 0, range_max CARMEN's maximum_range (80 m for
  FLASER), the ranges as logged (a return above range_max is invalid, the ROS
  convention for no return), time_increment and scan_time 0 [D: CARMEN gives one
  time per scan and no ray timing];
- `/tf`, tf2_msgs/msg/TFMessage at every laser stamp, just before its scan:
  odom -> base_footprint (the laser message's odometry pose, the odometry the
  product is fed) and base_footprint -> horizontal_laser_link (the laser's mount,
  robot_pose^-1 + laser_pose);
- with --with-odom only (the ungated Cartographer sensitivity run with
  use_odometry = true; the gated runs use bags without it): `/odom`,
  nav_msgs/msg/Odometry, that same odometry pose at each laser stamp, frame odom,
  child base_footprint.

Frame names [D]: base_footprint is slam_toolbox's published base_frame
(mapper_params_offline.yaml) and Cartographer pr2.lua's tracking_frame;
horizontal_laser_link is the laser frame of Cartographer's own 2-D examples.

Message times in the bag are the header stamps. CARMEN timestamps have six
decimals, so each is rounded to whole microseconds before it becomes
(sec, nanosec).

    python3 carmen_to_rosbag2.py --export aces.export.jsonl --out bags/aces    (in the recon-slam2d image)
    python3 -I test_carmen_to_rosbag2.py                                        (self-test; the bag round trip needs ROS 2)
"""

from __future__ import annotations

import argparse
import json
import math
import sys

EXPORT_FORMAT = "vigil-slamlog-export/1"
ODOM_FRAME = "odom"
BASE_FRAME = "base_footprint"
LASER_FRAME = "horizontal_laser_link"
SCAN_TOPIC = "/scan"
TF_TOPIC = "/tf"
ODOM_TOPIC = "/odom"


def stamp(t: float) -> tuple[int, int]:
    """(sec, nanosec) of a CARMEN time, rounded to the microsecond."""
    sec = math.floor(t)
    usec = round((t - sec) * 1e6)
    if usec >= 1_000_000:
        sec, usec = sec + 1, usec - 1_000_000
    return int(sec), int(usec) * 1000


def yaw_quaternion(th: float) -> tuple[float, float, float, float]:
    """(x, y, z, w) of a rotation by th about z."""
    return (0.0, 0.0, math.sin(0.5 * th), math.cos(0.5 * th))


def transform(t: float, parent: str, child: str, pose) -> dict:
    x, y, th = pose
    return {"stamp": stamp(t), "parent": parent, "child": child, "xyz": (float(x), float(y), 0.0), "q": yaw_quaternion(float(th))}


def read_export(path: str) -> tuple[dict, list[dict]]:
    """The export's header and its laser messages, in log order."""
    with open(path) as f:
        header = json.loads(f.readline())
        if header.get("format") != EXPORT_FORMAT:
            raise ValueError(f"{path}: not a vigil_slam_log export (format {header.get('format')!r})")
        lasers = [m for m in map(json.loads, f) if m["kind"] == "laser"]
    if not lasers:
        raise ValueError(f"{path}: no laser messages")
    return header, lasers


def messages(lasers: list[dict], with_odom: bool = False):
    """(topic, time ns, message fields) in bag order: each laser's /tf (and /odom), then its /scan."""
    for m in lasers:
        sec, nsec = stamp(m["t"])
        t_ns = sec * 1_000_000_000 + nsec
        n = len(m["ranges"])
        yield TF_TOPIC, t_ns, [transform(m["t"], ODOM_FRAME, BASE_FRAME, m["robot"]), transform(m["t"], BASE_FRAME, LASER_FRAME, m["laser_in_base"])]
        if with_odom:
            yield ODOM_TOPIC, t_ns, transform(m["t"], ODOM_FRAME, BASE_FRAME, m["robot"])
        yield SCAN_TOPIC, t_ns, {
            "stamp": (sec, nsec),
            "frame": LASER_FRAME,
            "angle_min": m["angle_min"],
            "angle_increment": m["angle_increment"],
            "angle_max": m["angle_min"] + (n - 1) * m["angle_increment"],
            "time_increment": 0.0,
            "scan_time": 0.0,
            "range_min": 0.0,
            "range_max": m["range_max"],
            "ranges": [float(r) for r in m["ranges"]],
        }


def to_ros(topic: str, fields):
    """The ROS 2 message for one entry of `messages` (imports ROS lazily)."""
    from geometry_msgs.msg import TransformStamped
    from nav_msgs.msg import Odometry
    from sensor_msgs.msg import LaserScan
    from tf2_msgs.msg import TFMessage

    if topic == ODOM_TOPIC:
        o = Odometry()
        o.header.stamp.sec, o.header.stamp.nanosec = fields["stamp"]
        o.header.frame_id, o.child_frame_id = fields["parent"], fields["child"]
        o.pose.pose.position.x, o.pose.pose.position.y, o.pose.pose.position.z = fields["xyz"]
        q = o.pose.pose.orientation
        q.x, q.y, q.z, q.w = fields["q"]
        return o
    if topic == SCAN_TOPIC:
        s = LaserScan()
        s.header.stamp.sec, s.header.stamp.nanosec = fields["stamp"]
        s.header.frame_id = fields["frame"]
        for k in ("angle_min", "angle_increment", "angle_max", "time_increment", "scan_time", "range_min", "range_max"):
            setattr(s, k, float(fields[k]))
        s.ranges = fields["ranges"]
        return s
    msg = TFMessage()
    for tr in fields:
        ts = TransformStamped()
        ts.header.stamp.sec, ts.header.stamp.nanosec = tr["stamp"]
        ts.header.frame_id, ts.child_frame_id = tr["parent"], tr["child"]
        ts.transform.translation.x, ts.transform.translation.y, ts.transform.translation.z = tr["xyz"]
        q = ts.transform.rotation
        q.x, q.y, q.z, q.w = tr["q"]
        msg.transforms.append(ts)
    return msg


TOPIC_TYPES = {SCAN_TOPIC: "sensor_msgs/msg/LaserScan", TF_TOPIC: "tf2_msgs/msg/TFMessage"}
ODOM_TYPE = "nav_msgs/msg/Odometry"


def topic_types(with_odom: bool) -> dict:
    return {**TOPIC_TYPES, ODOM_TOPIC: ODOM_TYPE} if with_odom else dict(TOPIC_TYPES)


def write_bag(lasers: list[dict], out: str, with_odom: bool = False) -> int:
    """Write the bag (sqlite3, cdr) at `out` (a new directory); returns the message count."""
    import rosbag2_py
    from rclpy.serialization import serialize_message

    writer = rosbag2_py.SequentialWriter()
    writer.open(rosbag2_py.StorageOptions(uri=out, storage_id="sqlite3"), rosbag2_py.ConverterOptions("cdr", "cdr"))
    for name, kind in topic_types(with_odom).items():
        writer.create_topic(rosbag2_py.TopicMetadata(name=name, type=kind, serialization_format="cdr"))
    count = 0
    for topic, t_ns, fields in messages(lasers, with_odom):
        writer.write(topic, serialize_message(to_ros(topic, fields)), t_ns)
        count += 1
    del writer  # closes the bag
    return count


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--export", required=True, help="vigil_slam_log export (JSON lines)")
    p.add_argument("--out", required=True, help="bag directory to create")
    p.add_argument("--with-odom", action="store_true", help="also /odom (the ungated Cartographer odometry variant only)")
    a = p.parse_args(argv)
    header, lasers = read_export(a.export)
    n = write_bag(lasers, a.out, a.with_odom)
    print(json.dumps({"bag": a.out, "messages": n, "scans": len(lasers), "odom_topic": a.with_odom, "log": header.get("log"), "log_sha256": header.get("sha256")}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
