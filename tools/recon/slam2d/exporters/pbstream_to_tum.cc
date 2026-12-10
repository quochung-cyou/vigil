// The final trajectory of a Cartographer run as TUM text, for gate T1's scorer
// (tools/recon/slam2d/relations.py).
//
//   pbstream_to_tum STATE.pbstream OUT.tum     every trajectory node of trajectory 0
//   pbstream_to_tum --self-test                writes a pbstream, reads it back
//
// The state file is what cartographer_offline_node -save_state_filename writes after
// its final optimisation (offline_node.cpp: FinishTrajectory, RunFinalOptimization,
// SerializeState). It is read with Cartographer's own reader,
// io::DeserializePoseGraphFromFile, as its relations tool reads it
// (ground_truth/compute_relations_metrics_main.cc). Each node: its time
// (mapping/proto/trajectory.proto: "int64 timestamp", universal 100 ns ticks) and
// its pose ("Transform from tracking to global map frame", i.e. the tracking frame:
// base_footprint in pr2.lua). Times are written as Unix seconds with all seven
// decimals of the ticks, so nothing is rounded.

#include <cinttypes>
#include <cmath>
#include <cstdio>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>

#include "cartographer/common/time.h"
#include "cartographer/io/proto_stream.h"
#include "cartographer/io/proto_stream_deserializer.h"
#include "cartographer/mapping/proto/pose_graph.pb.h"
#include "cartographer/mapping/proto/serialization.pb.h"
#include "cartographer/mapping/proto/trajectory_builder_options.pb.h"

namespace {

constexpr int64_t kTicksPerSecond = 10000000;

std::string UnixSeconds(int64_t universal_ticks) {
  const int64_t ticks = universal_ticks - cartographer::common::kUtsEpochOffsetFromUnixEpochInSeconds * kTicksPerSecond;
  char buf[64];
  std::snprintf(buf, sizeof buf, "%" PRId64 ".%07" PRId64, ticks / kTicksPerSecond, ticks % kTicksPerSecond);
  return buf;
}

std::string Tum(const cartographer::mapping::proto::PoseGraph& graph) {
  std::ostringstream out;
  out.precision(12);
  out << std::fixed;
  const auto& trajectory = graph.trajectory(0);
  for (const auto& node : trajectory.node()) {
    const auto& p = node.pose();
    out << UnixSeconds(node.timestamp()) << ' ' << p.translation().x() << ' ' << p.translation().y() << ' ' << p.translation().z() << ' '
        << p.rotation().x() << ' ' << p.rotation().y() << ' ' << p.rotation().z() << ' ' << p.rotation().w() << '\n';
  }
  return out.str();
}

int SelfTest() {
  namespace proto = cartographer::mapping::proto;
  const std::string path = "/tmp/pbstream_to_tum_selftest.pbstream";
  {
    cartographer::io::ProtoStreamWriter writer(path);
    proto::SerializationHeader header;
    header.set_format_version(2);  // io/internal/mapping_state_serialization.h: kMappingStateSerializationFormatVersion = 2
    writer.WriteProto(header);
    proto::SerializedData graph;
    auto* trajectory = graph.mutable_pose_graph()->add_trajectory();
    trajectory->set_trajectory_id(0);
    const int64_t t0 = (976052857 + cartographer::common::kUtsEpochOffsetFromUnixEpochInSeconds) * kTicksPerSecond + 3375300;
    for (int i = 0; i < 2; ++i) {
      auto* node = trajectory->add_node();
      node->set_node_index(i);
      node->set_timestamp(t0 + i * 2000001);
      auto* pose = node->mutable_pose();
      pose->mutable_translation()->set_x(1.0 + i);
      pose->mutable_translation()->set_y(-2.0);
      pose->mutable_translation()->set_z(0.0);
      pose->mutable_rotation()->set_x(0.0);
      pose->mutable_rotation()->set_y(0.0);
      pose->mutable_rotation()->set_z(0.5);
      pose->mutable_rotation()->set_w(std::sqrt(0.75));
    }
    writer.WriteProto(graph);
    proto::SerializedData options;
    options.mutable_all_trajectory_builder_options()->add_options_with_sensor_ids();
    writer.WriteProto(options);
    if (!writer.Close()) {
      std::cerr << "self-test: could not write " << path << "\n";
      return 1;
    }
  }
  const std::string got = Tum(cartographer::io::DeserializePoseGraphFromFile(path));
  const std::string want =
      "976052857.3375300 1.000000000000 -2.000000000000 0.000000000000 0.000000000000 0.000000000000 0.500000000000 0.866025403784\n"
      "976052857.5375301 2.000000000000 -2.000000000000 0.000000000000 0.000000000000 0.000000000000 0.500000000000 0.866025403784\n";
  std::remove(path.c_str());
  if (got != want) {
    std::cerr << "self-test FAILED\ngot:\n" << got << "want:\n" << want;
    return 1;
  }
  std::cout << "pbstream_to_tum self-test: OK\n";
  return 0;
}

}  // namespace

int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "--self-test") return SelfTest();
  if (argc != 3) {
    std::cerr << "usage: pbstream_to_tum STATE.pbstream OUT.tum | --self-test\n";
    return 2;
  }
  const auto graph = cartographer::io::DeserializePoseGraphFromFile(argv[1]);
  if (graph.trajectory_size() != 1) {
    std::cerr << argv[1] << ": " << graph.trajectory_size() << " trajectories, expected 1\n";
    return 1;
  }
  std::ofstream(argv[2]) << Tum(graph);
  std::cout << argv[1] << ": " << graph.trajectory(0).node_size() << " nodes -> " << argv[2] << "\n";
  return 0;
}
