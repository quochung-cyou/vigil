"""VigilNet: the room node's camera model.

Input  1x1x192x320, the camera's 8-bit IR image scaled to 0-1 and padded with
       6 black rows above and below (code/crates/vigil-perception/src/spec.rs).
Output three stride-4 logit maps (48x80): seg (6 classes), posture (8 classes,
       meaningful on person cells) and heat (14 keypoint heatmaps).
       VigilNet2 (v2) adds a fourth, stride-2 map (96x160): depth, the log of
       the metric range along each cell's ray.

Plain 3x3 conv + BN + ReLU, nearest upsampling and additions only, so the
network quantises cleanly to INT8 and runs in tract on the room node CPU.
"""

import torch
from torch import nn

SEG_CLASSES = ["background", "bed", "furniture", "person", "walker", "robot"]
# v2 segments the whole room for its point cloud: v1's indices kept (v1's
# background is the floor), walls and chairs appended (vigil-perception spec.rs).
SEG_CLASSES_V2 = ["floor", "bed", "furniture", "person", "walker", "robot", "wall", "chair"]
POSTURES = [
    "LyingInBed",
    "SittingInBed",
    "SittingOnBedEdge",
    "Standing",
    "Walking",
    "SittingInChair",
    "LyingOnFloor",
    "SittingOnFloor",
]
KEYPOINTS = [
    "head",
    "neck",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
    "left_hip",
    "right_hip",
    "left_knee",
    "right_knee",
    "left_ankle",
    "right_ankle",
]
CAMERA_H, CAMERA_W, PAD_TOP, STRIDE = 180, 320, 6, 4
INPUT_H, INPUT_W = CAMERA_H + 2 * PAD_TOP, CAMERA_W
GRID_H, GRID_W = INPUT_H // STRIDE, INPUT_W // STRIDE


def cbr(cin: int, cout: int, stride: int = 1) -> nn.Sequential:
    return nn.Sequential(
        nn.Conv2d(cin, cout, 3, stride, 1, bias=False),
        nn.BatchNorm2d(cout),
        nn.ReLU(inplace=True),
    )


class Head(nn.Sequential):
    def __init__(self, cin: int, cout: int, hidden: int = 32):
        super().__init__(cbr(cin, hidden), nn.Conv2d(hidden, cout, 1))


class VigilNet(nn.Module):
    def __init__(self, width: int = 1):
        super().__init__()
        c = [16 * width, 32 * width, 64 * width, 96 * width, 128 * width]
        self.stem = nn.Sequential(cbr(1, c[0], 2), cbr(c[0], c[0]))  # /2
        self.e1 = nn.Sequential(cbr(c[0], c[1], 2), cbr(c[1], c[1]))  # /4
        self.e2 = nn.Sequential(cbr(c[1], c[2], 2), cbr(c[2], c[2]))  # /8
        self.e3 = nn.Sequential(cbr(c[2], c[3], 2), cbr(c[3], c[3]))  # /16
        self.e4 = nn.Sequential(cbr(c[3], c[4], 2), cbr(c[4], c[4]), cbr(c[4], c[4]))  # /32
        d = 64 * width
        self.lat4 = nn.Conv2d(c[4], d, 1)
        self.lat3 = nn.Conv2d(c[3], d, 1)
        self.lat2 = nn.Conv2d(c[2], d, 1)
        self.lat1 = nn.Conv2d(c[1], d, 1)
        self.up = nn.Upsample(scale_factor=2, mode="nearest")
        self.f3 = cbr(d, d)
        self.f2 = cbr(d, d)
        self.f1 = cbr(d, d)
        self.seg = Head(d, len(SEG_CLASSES))
        self.posture = Head(d, len(POSTURES))
        self.heat = Head(d, len(KEYPOINTS))
        # Heatmap logits start low: almost every cell is background.
        nn.init.constant_(self.heat[-1].bias, -4.0)

    def forward(self, x: torch.Tensor):
        x1 = self.e1(self.stem(x))
        x2 = self.e2(x1)
        x3 = self.e3(x2)
        x4 = self.e4(x3)
        p = self.lat4(x4)
        p = self.f3(self.up(p) + self.lat3(x3))
        p = self.f2(self.up(p) + self.lat2(x2))
        p = self.f1(self.up(p) + self.lat1(x1))
        return self.seg(p), self.posture(p), self.heat(p)


DEPTH_STRIDE = 2
DEPTH_H, DEPTH_W = INPUT_H // DEPTH_STRIDE, INPUT_W // DEPTH_STRIDE
# Ranges the depth head can express, m [D]: the nearest surface a ceiling
# camera sees (a standing head) to the far corner of a large room.
DEPTH_MIN_M, DEPTH_MAX_M = 0.2, 12.0


class VigilNet2(VigilNet):
    """VigilNet plus a metric depth head (PLAN.md perception: "fisheye frame →
    metric depth, segmentation, ... per-person 3D pose"), segmenting the
    room's eight v2 classes (SEG_CLASSES_V2).

    The fourth output, `depth` (1 x DEPTH_H x DEPTH_W, stride 2), is the
    natural log of the range in metres from the lens along each cell's ray
    (range = exp(depth)); with the camera calibration every cell becomes a
    3D point. The head reads the stride-4 decoder features, upsampled, plus
    the stem's stride-2 features for edges, with the same plain
    conv/BN/ReLU/nearest-upsample/add operations as the rest."""

    def __init__(self, width: int = 1):
        super().__init__(width)
        c0, d = 16 * width, 64 * width
        h = 16 * width
        self.seg = Head(d, len(SEG_CLASSES_V2))
        self.depth_lat = nn.Conv2d(d, h, 1)
        self.depth_skip = nn.Conv2d(c0, h, 1)
        self.depth_fuse = cbr(h, h)
        self.depth = nn.Conv2d(h, 1, 1)
        # Start at the middle of the room's ranges (log of ~2.5 m).
        nn.init.constant_(self.depth.bias, 0.9)

    def forward(self, x: torch.Tensor):
        x0 = self.stem(x)
        x1 = self.e1(x0)
        x2 = self.e2(x1)
        x3 = self.e3(x2)
        x4 = self.e4(x3)
        p = self.lat4(x4)
        p = self.f3(self.up(p) + self.lat3(x3))
        p = self.f2(self.up(p) + self.lat2(x2))
        p = self.f1(self.up(p) + self.lat1(x1))
        q = self.depth_fuse(self.up(self.depth_lat(p)) + self.depth_skip(x0))
        return self.seg(p), self.posture(p), self.heat(p), self.depth(q)


class VigilNetF(nn.Module):
    """Arm F of docs/results/perception_realdata_preregistration.md: VigilNet2's
    decoder, heads and output contract on OpenMMLab's CSPNeXt-m backbone
    (perception/cspnext.py), which starts from RTMPose-m Body7's released
    weights (`load_backbone`).

    The input stays VigilNet's (1 x INPUT_H x INPUT_W, the padded grey frame
    / 255), so the product runs it unchanged; inside, grey becomes the three
    equal channels the backbone was trained on, normalised as RTMPose's
    pipeline does (mean and std in 0-255 units). The neck is VigilNet2's own:
    the same lateral 1 x 1 convolutions, nearest upsampling and fusion convs,
    reading the backbone's stride 4, 8, 16 and 32 stages, and its depth head
    the stem's stride-2 features."""

    MEAN = (123.675, 116.28, 103.53)
    STD = (58.395, 57.12, 57.375)

    def __init__(self, width: int = 1):
        super().__init__()
        from cspnext import CSPNeXt

        self.backbone = CSPNeXt()
        c = self.backbone.channels  # stem, stage1..4: 48, 96, 192, 384, 768
        d, h = 64 * width, 16 * width
        self.register_buffer("mean", torch.tensor(self.MEAN).view(1, 3, 1, 1))
        self.register_buffer("std", torch.tensor(self.STD).view(1, 3, 1, 1))
        self.lat4 = nn.Conv2d(c[4], d, 1)
        self.lat3 = nn.Conv2d(c[3], d, 1)
        self.lat2 = nn.Conv2d(c[2], d, 1)
        self.lat1 = nn.Conv2d(c[1], d, 1)
        self.up = nn.Upsample(scale_factor=2, mode="nearest")
        self.f3 = cbr(d, d)
        self.f2 = cbr(d, d)
        self.f1 = cbr(d, d)
        self.seg = Head(d, len(SEG_CLASSES_V2))
        self.posture = Head(d, len(POSTURES))
        self.heat = Head(d, len(KEYPOINTS))
        nn.init.constant_(self.heat[-1].bias, -4.0)
        self.depth_lat = nn.Conv2d(d, h, 1)
        self.depth_skip = nn.Conv2d(c[0], h, 1)
        self.depth_fuse = cbr(h, h)
        self.depth = nn.Conv2d(h, 1, 1)
        nn.init.constant_(self.depth.bias, 0.9)

    def load_backbone(self, path) -> None:
        from cspnext import load_backbone

        load_backbone(self.backbone, path)

    def forward(self, x: torch.Tensor):
        x = ((x * 255.0).expand(-1, 3, -1, -1) - self.mean) / self.std
        x0, x1, x2, x3, x4 = self.backbone(x)
        p = self.lat4(x4)
        p = self.f3(self.up(p) + self.lat3(x3))
        p = self.f2(self.up(p) + self.lat2(x2))
        p = self.f1(self.up(p) + self.lat1(x1))
        q = self.depth_fuse(self.up(self.depth_lat(p)) + self.depth_skip(x0))
        return self.seg(p), self.posture(p), self.heat(p), self.depth(q)


def build(arch: str) -> nn.Module:
    return {"v1": VigilNet, "v2": VigilNet2, "f": VigilNetF}[arch]()


def count_params(m: nn.Module) -> int:
    return sum(p.numel() for p in m.parameters())


def count_macs(m: nn.Module) -> int:
    """Multiply-accumulates of one forward pass at the deployed input size (convolutions)."""
    macs = 0

    def hook(mod, inp, out):
        nonlocal macs
        if isinstance(mod, nn.Conv2d):
            k = mod.kernel_size[0] * mod.kernel_size[1] * (mod.in_channels // mod.groups)
            macs += out.numel() * k

    hs = [mod.register_forward_hook(hook) for mod in m.modules() if isinstance(mod, nn.Conv2d)]
    with torch.no_grad():
        m.eval()(torch.zeros(1, 1, INPUT_H, INPUT_W))
    for h in hs:
        h.remove()
    return macs


def check() -> None:
    """Self-test: output shapes of both architectures and their cost."""
    x = torch.zeros(2, 1, INPUT_H, INPUT_W)
    for arch in ("v1", "v2", "f"):
        m = build(arch).eval()
        with torch.no_grad():
            out = m(x)
        n_seg = len(SEG_CLASSES if arch == "v1" else SEG_CLASSES_V2)
        want = [(2, n_seg, GRID_H, GRID_W), (2, len(POSTURES), GRID_H, GRID_W), (2, len(KEYPOINTS), GRID_H, GRID_W)]
        if arch != "v1":
            want.append((2, 1, DEPTH_H, DEPTH_W))
        got = [tuple(o.shape) for o in out]
        assert got == want, f"{arch}: outputs {got}, expected {want}"
        print(f"{arch}: outputs {got}  params {count_params(m):,}  MACs {count_macs(m):,}")
    # v2 = v1 + the depth head, a wider segmentation head: the other layers keep v1's names.
    v1, v2 = build("v1").state_dict(), build("v2").state_dict()
    assert set(v1) <= set(v2), "v2 renames v1 layers"
    assert SEG_CLASSES_V2[1:6] == SEG_CLASSES[1:6], "v2 moved a v1 class"
    # F keeps v2's decoder and heads, name for name and shape for shape: only the encoder
    # and the 1 x 1 laterals reading it (their input widths) differ.
    f = build("f").state_dict()
    enc = ("stem.", "e1.", "e2.", "e3.", "e4.", "lat", "depth_skip.")
    v2_rest = {k: tuple(t.shape) for k, t in v2.items() if not k.startswith(enc)}
    differ = [k for k, s in v2_rest.items() if k not in f or tuple(f[k].shape) != s]
    assert not differ, f"f differs from v2 outside the encoder: {differ}"
    print("check: OK")


if __name__ == "__main__":
    import sys

    if sys.argv[1:] == ["--check"]:
        check()
    else:
        print("usage: vigil_net.py --check")
        sys.exit(2)
