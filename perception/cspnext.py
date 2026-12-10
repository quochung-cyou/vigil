"""CSPNeXt, the backbone of OpenMMLab's RTMDet and RTMPose, in plain PyTorch.

A port of mmdet/models/backbones/cspnext.py, mmdet/models/layers/csp_layer.py,
se_layer.py (ChannelAttention) and csp_darknet.py (SPPBottleneck), with mmcv's
ConvModule and DepthwiseSeparableConvModule as plain modules, keeping their
parameter names so OpenMMLab's released weights load strictly. OpenMMLab code,
Apache License 2.0 (github.com/open-mmlab/mmdetection LICENSE).

Arm F of docs/results/perception_realdata_preregistration.md starts from the
backbone of RTMPose-m Body7 (tools/perception/arms/models.json "f-start"):
CSPNeXt P5, deepen 0.67, widen 0.75, expand 0.5, channel attention, BN, SiLU
(rtmpose-m_8xb256-420e_coco-256x192.py). `forward` returns every stage
(strides 2, 4, 8, 16, 32), which VigilNet2's decoder reads.

`--check` compares this port, with the released weights, against OpenMMLab's
own ONNX export of the same model (the backbone's output tensor inside it).
"""

import argparse
import sys
from pathlib import Path

import torch
import torch.nn as nn

# P5: in, out, blocks, add_identity, use_spp (mmdet CSPNeXt.arch_settings).
P5 = [[64, 128, 3, True, False], [128, 256, 6, True, False], [256, 512, 6, True, False], [512, 1024, 3, False, True]]
# RTMPose's backbone norm is SyncBN with mmcv's defaults (momentum 0.1, eps 1e-5).
BN_EPS, BN_MOMENTUM = 1e-5, 0.1


class ConvModule(nn.Module):
    """mmcv ConvModule: conv (no bias, a norm follows), bn, SiLU (`activate`)."""

    def __init__(self, cin: int, cout: int, k: int, stride: int = 1, padding: int = 0, groups: int = 1, act: bool = True):
        super().__init__()
        self.conv = nn.Conv2d(cin, cout, k, stride, padding, groups=groups, bias=False)
        self.bn = nn.BatchNorm2d(cout, eps=BN_EPS, momentum=BN_MOMENTUM)
        self.activate = nn.SiLU(inplace=True) if act else nn.Identity()

    def forward(self, x):
        return self.activate(self.bn(self.conv(x)))


class DepthwiseSeparableConvModule(nn.Module):
    def __init__(self, cin: int, cout: int, k: int, stride: int = 1, padding: int = 0):
        super().__init__()
        self.depthwise_conv = ConvModule(cin, cin, k, stride, padding, groups=cin)
        self.pointwise_conv = ConvModule(cin, cout, 1)

    def forward(self, x):
        return self.pointwise_conv(self.depthwise_conv(x))


class CSPNeXtBlock(nn.Module):
    def __init__(self, cin: int, cout: int, expansion: float = 0.5, add_identity: bool = True, kernel_size: int = 5):
        super().__init__()
        hidden = int(cout * expansion)
        self.conv1 = ConvModule(cin, hidden, 3, 1, 1)
        self.conv2 = DepthwiseSeparableConvModule(hidden, cout, kernel_size, 1, kernel_size // 2)
        self.add_identity = add_identity and cin == cout

    def forward(self, x):
        out = self.conv2(self.conv1(x))
        return out + x if self.add_identity else out


class ChannelAttention(nn.Module):
    def __init__(self, channels: int):
        super().__init__()
        self.global_avgpool = nn.AdaptiveAvgPool2d(1)
        self.fc = nn.Conv2d(channels, channels, 1, 1, 0, bias=True)
        self.act = nn.Hardsigmoid(inplace=True)

    def forward(self, x):
        return x * self.act(self.fc(self.global_avgpool(x)))


class CSPLayer(nn.Module):
    def __init__(self, cin: int, cout: int, expand_ratio: float, num_blocks: int, add_identity: bool, channel_attention: bool):
        super().__init__()
        mid = int(cout * expand_ratio)
        self.channel_attention = channel_attention
        self.main_conv = ConvModule(cin, mid, 1)
        self.short_conv = ConvModule(cin, mid, 1)
        self.final_conv = ConvModule(2 * mid, cout, 1)
        self.blocks = nn.Sequential(*[CSPNeXtBlock(mid, mid, 1.0, add_identity) for _ in range(num_blocks)])
        if channel_attention:
            self.attention = ChannelAttention(2 * mid)

    def forward(self, x):
        x_final = torch.cat((self.blocks(self.main_conv(x)), self.short_conv(x)), dim=1)
        if self.channel_attention:
            x_final = self.attention(x_final)
        return self.final_conv(x_final)


class SPPBottleneck(nn.Module):
    def __init__(self, cin: int, cout: int, kernel_sizes=(5, 9, 13)):
        super().__init__()
        mid = cin // 2
        self.conv1 = ConvModule(cin, mid, 1)
        self.poolings = nn.ModuleList([nn.MaxPool2d(k, 1, k // 2) for k in kernel_sizes])
        self.conv2 = ConvModule(mid * (len(kernel_sizes) + 1), cout, 1)

    def forward(self, x):
        x = self.conv1(x)
        return self.conv2(torch.cat([x] + [p(x) for p in self.poolings], dim=1))


class CSPNeXt(nn.Module):
    def __init__(self, deepen_factor: float = 0.67, widen_factor: float = 0.75, expand_ratio: float = 0.5, channel_attention: bool = True):
        super().__init__()
        s0 = P5[0][0]
        self.stem = nn.Sequential(
            ConvModule(3, int(s0 * widen_factor // 2), 3, 2, 1),
            ConvModule(int(s0 * widen_factor // 2), int(s0 * widen_factor // 2), 3, 1, 1),
            ConvModule(int(s0 * widen_factor // 2), int(s0 * widen_factor), 3, 1, 1),
        )
        self.channels = [int(s0 * widen_factor)]
        for i, (cin, cout, n, add_identity, use_spp) in enumerate(P5):
            cin, cout = int(cin * widen_factor), int(cout * widen_factor)
            stage = [ConvModule(cin, cout, 3, 2, 1)]
            if use_spp:
                stage.append(SPPBottleneck(cout, cout))
            stage.append(CSPLayer(cout, cout, expand_ratio, max(round(n * deepen_factor), 1), add_identity, channel_attention))
            self.add_module(f"stage{i + 1}", nn.Sequential(*stage))
            self.channels.append(cout)

    def forward(self, x):
        """Every stage's output: strides 2 (the stem), 4, 8, 16, 32."""
        outs = [self.stem(x)]
        for i in range(1, 5):
            outs.append(getattr(self, f"stage{i}")(outs[-1]))
        return outs


def load_checkpoint_state(path: Path) -> dict:
    """An OpenMMLab checkpoint's state_dict, unpickled with weights_only (no code runs):
    only numpy's array and dtype reconstructors are allowed, which its 'meta' needs."""
    import numpy as np

    dts = [type(np.dtype(t)) for t in ("float64", "float32", "int64", "int32", "uint8", "bool")]
    allowed = [(np._core.multiarray._reconstruct, "numpy.core.multiarray._reconstruct"), (np.ndarray, "numpy.ndarray"), (np.dtype, "numpy.dtype")]
    allowed += [(d, f"numpy.dtypes.{d.__name__}") for d in dts] + dts
    with torch.serialization.safe_globals(allowed):
        ck = torch.load(path, map_location="cpu", weights_only=True)
    return ck["state_dict"]


def load_backbone(m: CSPNeXt, path: Path) -> None:
    """The checkpoint's backbone.* weights into m, strictly (every key, every shape)."""
    sd = load_checkpoint_state(path)
    bb = {k[len("backbone."):]: v for k, v in sd.items() if k.startswith("backbone.")}
    m.load_state_dict(bb, strict=True)


def check(pth: Path, onnx_path: Path) -> int:
    """The port with the released weights against OpenMMLab's ONNX export of the same model:
    the input of the head's first layer (its 7 x 7 conv to the 17 joints) is the backbone's
    output; both see the same normalised 256 x 192 input."""
    import numpy as np
    import onnx
    import onnxruntime as ort

    m = CSPNeXt().eval()
    load_backbone(m, pth)
    g = onnx.load(str(onnx_path))
    head = [n for n in g.graph.node if n.op_type == "Conv" and any(a.name == "kernel_shape" and list(a.ints) == [7, 7] for a in n.attribute)]
    if len(head) != 1:
        print(f"expected one 7x7 head conv in the ONNX graph, found {len(head)}", file=sys.stderr)
        return 1
    feat = head[0].input[0]
    g.graph.output.append(onnx.helper.make_tensor_value_info(feat, onnx.TensorProto.FLOAT, None))
    sess = ort.InferenceSession(g.SerializeToString(), providers=["CPUExecutionProvider"])
    rng = np.random.default_rng(0)
    x = rng.standard_normal((1, 3, 256, 192)).astype(np.float32)
    ref = sess.run([feat], {sess.get_inputs()[0].name: x})[0]
    with torch.inference_mode():
        got = m(torch.from_numpy(x))[-1].numpy()
    err = float(np.abs(got - ref).max())
    scale = float(np.abs(ref).max())
    print(f"backbone output {got.shape} vs ONNX {ref.shape}: max |diff| {err:.3g} (max |ref| {scale:.3g})")
    return 0 if got.shape == ref.shape and err <= 1e-3 * max(scale, 1.0) else 1


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--pth", type=Path, required=True)
    ap.add_argument("--onnx", type=Path, required=True)
    a = ap.parse_args(argv)
    return check(a.pth, a.onnx) if a.check else 0


if __name__ == "__main__":
    sys.exit(main())
