# The T1 baselines of the onboarding-map evaluation
# (docs/results/recon_eval_preregistration.md, section 4 T1): Cartographer and
# slam_toolbox from the official ROS 2 Humble image, as Debian packages of the
# ROS 2 Humble distribution (no source build, no patches).
#
#   docker build -t recon-slam2d:humble tools/recon/slam2d
#
# The base image is pinned by the digest pulled on 2026-11-14 (docker.io/library/ros:humble).
# The apt package versions installed are written to /recon-slam2d-versions.txt,
# so every run can record them (run_baselines.sh copies it into each run's directory).
FROM ros:humble@sha256:d9f14e84747bea639a65e00cf871d2c68ae55385d2acf6239614de0cadb41dcc

RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ros-humble-cartographer-ros \
      ros-humble-slam-toolbox \
      ros-humble-rosbag2-storage-default-plugins \
      ros-humble-ros2bag \
      libboost-serialization-dev \
      cmake build-essential \
 && dpkg-query -W -f '${Package} ${Version}\n' \
      'ros-humble-cartographer*' 'ros-humble-slam-toolbox' 'ros-humble-rosbag2*' 'ros-humble-ros2bag' \
      > /recon-slam2d-versions.txt
