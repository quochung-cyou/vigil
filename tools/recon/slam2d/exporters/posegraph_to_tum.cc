// The final trajectory of a slam_toolbox run as TUM text, for gate T1's scorer
// (tools/recon/slam2d/relations.py).
//
//   posegraph_to_tum MAP.posegraph OUT.tum     every scan in slam_toolbox's graph
//   posegraph_to_tum --self-test               a small graph saved, loaded and exported
//
// MAP.posegraph is what slam_toolbox's /slam_toolbox/serialize_map service writes
// (slam_toolbox serialization.hpp: mapper.SaveToFile(filename + ".posegraph")): the
// karto Mapper, boost binary archive. It is loaded with karto's own
// Mapper::LoadFromFile (lib/karto_sdk, libkartoSlamToolbox.so of the same package),
// and every processed scan (Mapper::GetAllProcessedScans) is written with its time
// (LocalizedRangeScan::GetTime, set from the scan's header stamp,
// slam_toolbox_common.cpp: "range_scan->SetTime(rclcpp::Time(scan->header.stamp).nanoseconds()/1.e9)")
// and its corrected pose (GetCorrectedPose: the robot pose, base_frame, after the
// graph's last optimisation; karto updates every scan's corrected pose when a loop
// closes, MapperGraph::CorrectPoses).

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

#include "karto_sdk/Mapper.h"

namespace {

std::string Tum(const karto::Mapper& mapper) {
  karto::LocalizedRangeScanVector scans = mapper.GetAllProcessedScans();
  std::stable_sort(scans.begin(), scans.end(), [](karto::LocalizedRangeScan* a, karto::LocalizedRangeScan* b) { return a->GetTime() < b->GetTime(); });
  std::ostringstream out;
  for (karto::LocalizedRangeScan* s : scans) {
    const karto::Pose2& p = s->GetCorrectedPose();
    char buf[256];
    std::snprintf(buf, sizeof buf, "%.9f %.12f %.12f 0 0 0 %.12f %.12f\n", s->GetTime(), p.GetX(), p.GetY(), std::sin(0.5 * p.GetHeading()),
                  std::cos(0.5 * p.GetHeading()));
    out << buf;
  }
  return out.str();
}

int SelfTest() {
  const std::string path = "/tmp/posegraph_to_tum_selftest.posegraph";
  karto::Dataset dataset;
  karto::LaserRangeFinder* laser = karto::LaserRangeFinder::CreateLaserRangeFinder(karto::LaserRangeFinder_Custom, karto::Name("selftest_laser"));
  laser->SetOffsetPose(karto::Pose2(-0.04, 0.0, 0.0));
  laser->SetMinimumRange(0.0);
  laser->SetMaximumRange(20.0);
  laser->SetMinimumAngle(-M_PI / 2);
  laser->SetMaximumAngle(M_PI / 2);
  laser->SetAngularResolution(M_PI / 180);
  laser->SetRangeThreshold(20.0);
  dataset.Add(laser, true);
  karto::Mapper mapper;
  mapper.setParamDoLoopClosing(false);
  // A corridor 2 m wide, the robot driving along it 0.6 m per scan.
  for (int k = 0; k < 4; ++k) {
    karto::RangeReadingsVector readings;
    for (int i = 0; i <= 180; ++i) {
      const double a = -M_PI / 2 + i * M_PI / 180;
      readings.push_back(std::min(19.0, 1.0 / std::max(1e-3, std::fabs(std::sin(a)))));
    }
    auto* scan = new karto::LocalizedRangeScan(laser->GetName(), readings);
    const karto::Pose2 odom(0.6 * k, 0.0, 0.0);
    scan->SetOdometricPose(odom);
    scan->SetCorrectedPose(odom);
    scan->SetTime(976052857.33753 + 0.5 * k);
    if (!mapper.Process(scan)) {
      std::cerr << "self-test: karto did not take scan " << k << "\n";
      return 1;
    }
    dataset.Add(scan);
  }
  const std::string before = Tum(mapper);
  mapper.SaveToFile(path);
  karto::Mapper loaded;
  loaded.LoadFromFile(path);
  const std::string after = Tum(loaded);
  std::remove(path.c_str());
  int lines = static_cast<int>(std::count(after.begin(), after.end(), '\n'));
  if (after != before || lines != 4 || after.rfind("976052857.337530", 0) != 0) {
    std::cerr << "self-test FAILED (" << lines << " lines)\nbefore:\n" << before << "after:\n" << after;
    return 1;
  }
  std::cout << "posegraph_to_tum self-test: OK\n" << after;
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "--self-test") return SelfTest();
  if (argc != 3) {
    std::cerr << "usage: posegraph_to_tum MAP.posegraph OUT.tum | --self-test\n";
    return 2;
  }
  karto::Mapper mapper;
  mapper.LoadFromFile(argv[1]);
  const std::string tum = Tum(mapper);
  std::ofstream(argv[2]) << tum;
  std::cout << argv[1] << ": " << std::count(tum.begin(), tum.end(), '\n') << " scans -> " << argv[2] << "\n";
  return 0;
}
