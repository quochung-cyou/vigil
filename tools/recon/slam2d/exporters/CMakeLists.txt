# The two trajectory exporters of gate T1 (pbstream_to_tum, posegraph_to_tum),
# built inside the recon-slam2d image against the installed Debian packages'
# own libraries (ros-humble-cartographer's libcartographer.a,
# ros-humble-slam-toolbox's libkartoSlamToolbox.so):
#
#   cmake -S /tools/exporters -B /build && cmake --build /build -j2
#   /build/pbstream_to_tum --self-test && /build/posegraph_to_tum --self-test
cmake_minimum_required(VERSION 3.10)
project(recon_slam2d_exporters CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_BUILD_TYPE Release)

find_package(cartographer REQUIRED)
add_executable(pbstream_to_tum pbstream_to_tum.cc)
target_link_libraries(pbstream_to_tum PUBLIC cartographer)

find_package(rclcpp REQUIRED)
find_package(Eigen3 REQUIRED)
find_package(Boost REQUIRED COMPONENTS serialization thread system)
find_package(TBB REQUIRED)
find_library(KARTO kartoSlamToolbox PATHS /opt/ros/humble/lib REQUIRED)
add_executable(posegraph_to_tum posegraph_to_tum.cc)
target_include_directories(posegraph_to_tum PRIVATE /opt/ros/humble/include ${EIGEN3_INCLUDE_DIRS} ${rclcpp_INCLUDE_DIRS})
target_link_libraries(posegraph_to_tum ${KARTO} ${rclcpp_LIBRARIES} Boost::serialization Boost::thread Boost::system TBB::tbb)
