// ipa's own EvaluationSegmentation::computePrecisionRecall (ipa_room_segmentation
// common/src/evaluation_segmentation.cpp, compiled unchanged beside this file by
// run.sh) on a ground-truth PNG and a 16-bit label PGM: the cross-check of the
// Python port in tools/recon/structure/ipa_rooms.py.
//
//   pr_check GT_PNG LABELS_PGM     one JSON line: recall_micro, precision_micro, recall_macro, precision_macro
//   pr_check --self-test           a hand-computed case
//
// The ground truth is read as ipa's evaluation reads it, cv::imread(path, CV_8U);
// the labels as cv::imread(path, IMREAD_ANYDEPTH) widened to CV_32SC1 (the
// segmented_map the action server returns).
#include <ipa_room_segmentation/evaluation_segmentation.h>

#include <cmath>
#include <cstdio>
#include <string>

static void run(const cv::Mat& gt, const cv::Mat& seg32, double v[4])
{
	cv::Mat gt_color;
	EvaluationSegmentation es;
	double pmi = 0, pma = 0, rmi = 0, rma = 0;
	es.computePrecisionRecall(gt, gt_color, seg32, pmi, pma, rmi, rma, true);
	v[0] = rmi; v[1] = pmi; v[2] = rma; v[3] = pma;
}

static int self_test()
{
	// Two true rooms of 20x20 split by a black line; one segment covers the left
	// room and half the right one, a second the rest of the right one.
	cv::Mat gt = cv::Mat::zeros(22, 43, CV_8UC1);
	gt(cv::Rect(1, 1, 20, 20)).setTo(255);
	gt(cv::Rect(22, 1, 20, 20)).setTo(255);
	cv::Mat seg = cv::Mat::zeros(22, 43, CV_32SC1);
	seg(cv::Rect(1, 1, 31, 20)).setTo(1);   // 400 left + 200 right (+ 20 line pixels)
	seg(cv::Rect(32, 1, 10, 20)).setTo(2);  // 200 right
	double v[4];
	run(gt, seg, v);
	// segment 1: 620 px, best overlap 400; segment 2: 200 px, best 200.
	const double pmi = (400.0 / 620 + 1.0) / 2, pma = 600.0 / 820;
	// room L: best 400/400; room R: best 200/400.
	const double rmi = (1.0 + 0.5) / 2, rma = 600.0 / 800;
	const double want[4] = {rmi, pmi, rma, pma};
	for (int i = 0; i < 4; ++i)
		if (std::fabs(v[i] - want[i]) > 1e-12)
		{
			std::fprintf(stderr, "self-test: value %d is %.15f, want %.15f\n", i, v[i], want[i]);
			return 1;
		}
	std::printf("self-test: OK\n");
	return 0;
}

int main(int argc, char** argv)
{
	if (argc == 2 && std::string(argv[1]) == "--self-test")
		return self_test();
	if (argc != 3)
	{
		std::fprintf(stderr, "usage: pr_check GT_PNG LABELS_PGM | --self-test\n");
		return 2;
	}
	cv::Mat gt = cv::imread(argv[1], CV_8U);
	cv::Mat lab = cv::imread(argv[2], cv::IMREAD_ANYDEPTH);
	if (gt.empty() || lab.empty() || gt.size() != lab.size())
	{
		std::fprintf(stderr, "pr_check: cannot read %s and %s as one size\n", argv[1], argv[2]);
		return 1;
	}
	cv::Mat seg32;
	lab.convertTo(seg32, CV_32SC1);
	double v[4];
	run(gt, seg32, v);
	std::printf("{\"recall_micro\": %.17g, \"precision_micro\": %.17g, \"recall_macro\": %.17g, \"precision_macro\": %.17g}\n", v[0], v[1], v[2], v[3]);
	return 0;
}
