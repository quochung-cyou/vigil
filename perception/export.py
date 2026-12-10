"""Export the trained VigilNet for the room node.

    ~/tools/venvs/vigil-perception/bin/python perception/export.py \
        --ckpt perception/runs/vigilnet/best.pt --data perception/data --out perception/models

Writes vigilnet_fp32.onnx and vigilnet_int8.onnx (static post-training
quantisation, QDQ: per-channel INT8 weights, INT8 activations calibrated on
val frames), each with a sidecar <model>.json (name, int8, params, MACs) that
vigil-perception reads, and checks both against PyTorch with onnxruntime.

A v2 checkpoint (VigilNet2, `arch` in the checkpoint) exports a fourth
output, `depth`; the INT8 settings are then also judged on depth agreement
with FP32 (share of cells within 5 %), and the sidecar records the depth
head. The checkpoint's sha256 is written to the sidecar.

`--untrained f --backbone <checkpoint>` exports arm F (VigilNetF) before any
training, for the product-path latency comparison only: the sidecar says so.
"""

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch
from onnxruntime.quantization import CalibrationDataReader, CalibrationMethod, QuantFormat, QuantType, quantize_static
from onnxruntime.quantization.shape_inference import quant_pre_process

from dataset import Split
from vigil_net import INPUT_H, INPUT_W, build, count_macs, count_params


class ValReader(CalibrationDataReader):
    def __init__(self, data: str, n: int):
        ds = Split(data, "val")
        idx = np.linspace(0, len(ds) - 1, n).astype(int)
        self.items = iter([{"image": ds[i][0][None].numpy()} for i in idx])

    def get_next(self):
        return next(self.items, None)


def sidecar(path: Path, name: str, int8: bool, params: int, macs: int, extra: dict | None = None):
    body = {"name": name, "int8": int8, "params": params, "macs": macs, **(extra or {})}
    path.with_suffix(".json").write_text(json.dumps(body, indent=1) + "\n")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ckpt", default="perception/runs/vigilnet/best.pt")
    ap.add_argument("--data", default="perception/data")
    ap.add_argument("--out", default="perception/models")
    ap.add_argument("--calib", type=int, default=256)
    ap.add_argument("--untrained", choices=["f"], default=None,
                    help="latency only: export this architecture untrained (arm F: its starting backbone, fresh heads); no checkpoint")
    ap.add_argument("--backbone", type=Path, default=None, help="--untrained f: the OpenMMLab checkpoint its backbone starts from")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    if a.untrained:
        if a.backbone is None:
            raise SystemExit("--untrained f needs --backbone")
        arch = a.untrained
        model = build(arch)
        model.load_backbone(a.backbone)
        provenance = {"untrained": "latency measurement only: the heads are untrained, the outputs mean nothing",
                      "backboneSha256": hashlib.sha256(a.backbone.read_bytes()).hexdigest()}
    else:
        ck = torch.load(a.ckpt, map_location="cpu")
        arch = ck.get("arch", "v1")
        model = build(arch)
        model.load_state_dict(ck["model"])
        provenance = {"checkpointSha256": hashlib.sha256(Path(a.ckpt).read_bytes()).hexdigest()}
    # Arm F (VigilNetF) has v2's outputs, depth included.
    v2 = arch in ("v2", "f")
    model.eval()
    params, macs = count_params(model), count_macs(model)
    title = {"v2": "VigilNet2", "f": "VigilNetF"}.get(arch, "VigilNet")
    extra = {"arch": arch, **provenance}
    if v2:
        extra["depth"] = "log range (m) per stride-2 cell, output 4"
    fp32 = out / "vigilnet_fp32.onnx"
    dummy = torch.zeros(1, 1, INPUT_H, INPUT_W)
    names = ["seg", "posture", "heat"] + (["depth"] if v2 else [])
    torch.onnx.export(model, dummy, fp32, input_names=["image"], output_names=names, opset_version=17, dynamo=False)
    onnx.checker.check_model(onnx.load(fp32))
    sidecar(fp32, f"{title} FP32", False, params, macs, extra)

    pre = out / "vigilnet_pre.onnx"
    quant_pre_process(str(fp32), str(pre))

    # Agreement with the FP32 network on val frames (never test): argmax of
    # segmentation, posture on person cells, and keypoint peak cells.
    ds = Split(a.data, "val")
    idx = np.linspace(len(ds) // 2, len(ds) - 1, 64).astype(int)  # not the calibration frames
    x = np.stack([ds[i][0].numpy() for i in idx])
    with torch.no_grad():
        ref = [t.numpy() for t in model(torch.from_numpy(x))]

    def agreement(path: Path) -> dict:
        sess = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])
        got = [np.concatenate(o) for o in zip(*[sess.run(None, {"image": x[i : i + 1]}) for i in range(len(x))])]
        seg = (got[0].argmax(1) == ref[0].argmax(1)).mean()
        person = ref[0].argmax(1) == 3
        post = (got[1].argmax(1) == ref[1].argmax(1))[person].mean() if person.any() else 1.0
        w = ref[2].shape[-1]
        pg = got[2].reshape(got[2].shape[0], got[2].shape[1], -1).argmax(-1)
        pr = ref[2].reshape(ref[2].shape[0], ref[2].shape[1], -1).argmax(-1)
        heat = (pg == pr).mean()
        near = ((np.abs(pg // w - pr // w) <= 1) & (np.abs(pg % w - pr % w) <= 1)).mean()
        res = {"seg": float(seg), "posture": float(post), "keypoint_peak": float(heat), "keypoint_peak_1cell": float(near)}
        if v2:
            ratio = np.exp(np.abs(got[3] - ref[3]))  # depth outputs are log range
            res["depth_within_5pct"] = float((ratio < 1.05).mean())
        return res

    # The convolutions writing the three outputs, and the first one (on the image).
    g = onnx.load(pre).graph
    outputs = {o.name for o in g.output}
    head_convs = [n.name for n in g.node if n.op_type == "Conv" and set(n.output) & outputs]
    first_conv = [n.name for n in g.node if n.op_type == "Conv" and "image" in n.input]
    if not first_conv:
        # VigilNetF normalises the image before its first convolution: the first Conv in graph order.
        first_conv = [next(n.name for n in g.node if n.op_type == "Conv")]
    # Static PTQ settings tried; the best agreement on val is kept [D].
    candidates = [
        (method, act, sym, excl, label)
        for method in (CalibrationMethod.MinMax, CalibrationMethod.Percentile)
        for act, sym in ((QuantType.QUInt8, False), (QuantType.QInt8, True))
        for excl, label in (
            ([], "all layers INT8"),
            (head_convs, "output convs FP32"),
            (head_convs + first_conv, "first and output convs FP32"),
        )
    ]
    int8 = out / "vigilnet_int8.onnx"
    trial = out / "vigilnet_int8_trial.onnx"
    best, results = None, []
    for method, act, sym, excl, label in candidates:
        quantize_static(
            str(pre),
            str(trial),
            ValReader(a.data, a.calib),
            quant_format=QuantFormat.QDQ,
            per_channel=True,
            activation_type=act,
            weight_type=QuantType.QInt8,
            calibrate_method=method,
            nodes_to_exclude=excl,
            extra_options={"ActivationSymmetric": sym},
        )
        ag = agreement(trial)
        score = ag["seg"] + ag["posture"] + ag["keypoint_peak_1cell"] + ag.get("depth_within_5pct", 0.0)
        name = f"{method.name}, activations {'INT8 symmetric' if sym else 'UINT8 asymmetric'}, {label}"
        results.append({"settings": name, **ag})
        print(f"  {name}: seg {ag['seg']:.4f} posture {ag['posture']:.4f} keypoint peak {ag['keypoint_peak']:.4f} (within 1 cell {ag['keypoint_peak_1cell']:.4f})", flush=True)
        if best is None or score > best[0]:
            best = (score, name)
            trial.replace(int8)
    for p in (pre, trial):
        if p.exists():
            p.unlink()
    sidecar(int8, f"{title} INT8 (static PTQ, QDQ, per-channel weights; {best[1]})", True, params, macs, extra)
    (out / "int8_calibration.json").write_text(json.dumps({"chosen": best[1], "calibration_frames": a.calib, "trials": results}, indent=1) + "\n")

    for path in (fp32, int8):
        ag = agreement(path)
        print(f"{path.name}: {path.stat().st_size / 1e6:.2f} MB, agreement with PyTorch {ag}")
    print(f"params {params:,}  MACs {macs:,}  INT8 settings: {best[1]}")


if __name__ == "__main__":
    main()
