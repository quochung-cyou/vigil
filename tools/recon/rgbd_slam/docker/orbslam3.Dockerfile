# ORB-SLAM3 v1.0 (C. Campos et al., "ORB-SLAM3: An Accurate Open-Source Library for Visual,
# Visual-Inertial and Multi-Map SLAM", IEEE T-RO 37(6), 2021; GPLv3), built from source in the
# official Ubuntu 22.04 image, for its RGB-D example `rgbd_tum`.
#
# Build context: code/target-recon/src/rgbdslam, holding two clones at pinned commits that
# tools/recon/rgbd_slam/systems.py (build_orbslam3) checks before it builds:
#   ORB_SLAM3  0df83dde1c85c7ab91a0d47de7a29685d046f637  (tag v1.0-release, github.com/UZ-SLAMLab/ORB_SLAM3)
#   Pangolin   dd801d244db3a8e27b7fe8020cd751404aa818fd  (tag v0.6, github.com/stevenlovegrove/Pangolin)
#
# The steps are ORB_SLAM3's build.sh (README section 3) with three changes, all about the build
# only: -march=native is dropped (see below), every make runs with -j2 under nice 19 (this
# evaluation's CPU budget; build.sh uses "make -j" and "make -j4"), and Sophus is configured
# without its tests and examples (ORB-SLAM3 uses Sophus's headers only; its tests build with
# -Werror); of the examples only rgbd_tum is built. Ubuntu 22.04 gives OpenCV 4.5.4, which
# CMakeLists.txt's find_package(OpenCV 4.4) accepts.
#
# rgbd_tum opens Pangolin's viewer (System(..., true) in rgbd_tum.cc); the container runs it
# under xvfb-run with Mesa's software renderer, so the example runs unmodified.
FROM ubuntu:22.04@sha256:74b12b11ffa550fba1929ad4d8d16533c34f6612728469671afba1b03b66881c

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential cmake pkg-config ca-certificates \
      libeigen3-dev libopencv-dev libboost-serialization-dev libssl-dev \
      libglew-dev libgl1-mesa-dev libegl1-mesa-dev libgl1-mesa-dri \
      xvfb xauth \
    && rm -rf /var/lib/apt/lists/*

COPY Pangolin /opt/Pangolin
RUN cd /opt/Pangolin && mkdir build && cd build \
    && cmake .. -DCMAKE_BUILD_TYPE=Release \
         -DBUILD_TESTS=OFF -DBUILD_TOOLS=OFF -DBUILD_EXAMPLES=OFF \
         -DBUILD_PANGOLIN_PYTHON=OFF -DBUILD_PYPANGOLIN_MODULE=OFF \
         -DBUILD_PANGOLIN_VIDEO=OFF -DBUILD_PANGOLIN_FFMPEG=OFF \
    && nice -n 19 make -j2 && make install && ldconfig

COPY ORB_SLAM3 /opt/ORB_SLAM3
# Build flags only, no source change: -march=native is dropped from ORB_SLAM3's, g2o's and DBoW2's
# CMakeLists.txt. Built with it, rgbd_tum aborted ("double free or corruption (out)") right after
# "New Map created" on ICL-NUIM kt0 (2026-11-14). The host CPU (AMD EPYC 7R13) has AVX2, so with
# -march=native Eigen needs 32-byte alignment for fixed-size members, which plain new under
# -std=c++11 does not give; the default x86-64 target (SSE2, 16 bytes) is what malloc aligns to.
RUN cd /opt/ORB_SLAM3 && sed -i 's/ -march=native//g' CMakeLists.txt Thirdparty/g2o/CMakeLists.txt Thirdparty/DBoW2/CMakeLists.txt \
    && ! grep -n "march=native" CMakeLists.txt Thirdparty/g2o/CMakeLists.txt Thirdparty/DBoW2/CMakeLists.txt
RUN cd /opt/ORB_SLAM3/Thirdparty/DBoW2 && mkdir build && cd build \
    && cmake .. -DCMAKE_BUILD_TYPE=Release && nice -n 19 make -j2
RUN cd /opt/ORB_SLAM3/Thirdparty/g2o && mkdir build && cd build \
    && cmake .. -DCMAKE_BUILD_TYPE=Release && nice -n 19 make -j2
RUN cd /opt/ORB_SLAM3/Thirdparty/Sophus && mkdir build && cd build \
    && cmake .. -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTS=OFF -DBUILD_EXAMPLES=OFF && nice -n 19 make -j2
RUN cd /opt/ORB_SLAM3/Vocabulary && tar -xf ORBvoc.txt.tar.gz
RUN cd /opt/ORB_SLAM3 && mkdir build && cd build \
    && cmake .. -DCMAKE_BUILD_TYPE=Release && nice -n 19 make -j2 rgbd_tum

WORKDIR /work
