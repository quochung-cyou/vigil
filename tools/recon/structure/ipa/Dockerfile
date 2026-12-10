# ipa_room_segmentation's build and run environment: the official ROS Noetic image
# (Docker Official Image "ros", tag noetic, pinned by digest) plus the package's
# declared dependencies (its package.xml: actionlib, boost, cv_bridge,
# dynamic_reconfigure, ipa_building_msgs, libdlib, libopencv-dev, nav_msgs, opengm,
# roscpp, roslib, sensor_msgs) from the ROS 1 snapshot repository the image is
# configured with. The source is not copied in: run.sh mounts the pinned clone
# read-only and builds it into a workspace outside the source.
FROM ros:noetic@sha256:72b8bc59035dc0a5b8e07aae28c16caa84192971d72d207c72ed734fb1d5e97d
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential \
      libboost-filesystem-dev libboost-system-dev libboost-thread-dev \
      libopencv-dev python3-numpy python3-opencv \
      ros-noetic-cv-bridge ros-noetic-libdlib ros-noetic-opengm \
      ros-noetic-nav-msgs ros-noetic-sensor-msgs ros-noetic-geometry-msgs \
      ros-noetic-actionlib ros-noetic-actionlib-msgs ros-noetic-dynamic-reconfigure \
      ros-noetic-roslib ros-noetic-message-generation ros-noetic-message-runtime \
 && rm -rf /var/lib/apt/lists/*
