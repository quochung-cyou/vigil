"""Run a VigilNet ONNX model (onnxruntime, CPU) on a frame set and keep its raw heads.

Diagnosis only: the product runs the model in Rust with tract (vigil-perception
model.rs) and decodes people there (decode.rs). This keeps the network's own
per-cell outputs, which need no decoder:
- seg: per-cell class probabilities (softmax), float16, N x C x 48 x 80;
- posture: per-cell posture probabilities (softmax), float16, N x 8 x 48 x 80;
- heat: keypoint heatmaps (sigmoid), float16, N x 14 x 48 x 80;
- depth (v2 models): log range, float16, N x 96 x 160.

    python -I infer.py --model M.onnx --set DIR --out OUT.npz [--steps 6 | --all | --sample K --seed S] [--threads 2]
    python -I infer.py --model M.onnx --describe
OUT must lie below perception/real/ or code/target-*/ (safe_out.py, RV.5): the
per-cell maps of a real set are images made from its frames.
"""

import argparse
import hashlib
import os
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import frames as fr  # noqa: E402  (sets OMP_NUM_THREADS before numpy)
import numpy as np  # noqa: E402
import safe_out  # noqa: E402


def softmax(x: np.ndarray, axis: int) -> np.ndarray:
    e = np.exp(x - x.max(axis=axis, keepdims=True))
    return e / e.sum(axis=axis, keepdims=True)


def sigmoid(x: np.ndarray) -> np.ndarray:
    return 1.0 / (1.0 + np.exp(-x))


def session(model: Path, threads: int):
    import onnxruntime as ort

    so = ort.SessionOptions()
    so.intra_op_num_threads = threads
    so.inter_op_num_threads = 1
    so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
    return ort.InferenceSession(str(model), so, providers=["CPUExecutionProvider"])


def heads(outs: list[np.ndarray]) -> dict[str, np.ndarray]:
    """The model's outputs in spec order (seg, posture, heat[, depth]) -> probabilities."""
    seg, post, heat = outs[0][0], outs[1][0], outs[2][0]
    d = {"seg": softmax(seg, 0), "posture": softmax(post, 0), "heat": sigmoid(heat)}
    if len(outs) > 3:
        d["depth"] = outs[3][0].reshape(outs[3].shape[-2], outs[3].shape[-1])
    return d


def pick(s, a) -> list[int]:
    if a.all:
        return list(range(len(s)))
    if a.sample:
        rng = np.random.default_rng(a.seed)
        return sorted(rng.choice(len(s), size=min(a.sample, len(s)), replace=False).tolist())
    if isinstance(s, fr.RealSet):
        return s.steps(a.steps)
    raise SystemExit("a rendered split needs --all or --sample")


def sha256(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--model", type=Path, required=True)
    ap.add_argument("--set", type=Path)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--steps", type=int, default=6)
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--sample", type=int, default=0)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--threads", type=int, default=2)
    ap.add_argument("--describe", action="store_true")
    a = ap.parse_args(argv)
    if a.out is not None:
        safe_out.check(a.out)
    sess = session(a.model, a.threads)
    if a.describe:
        for o in sess.get_inputs():
            print("input", o.name, o.shape, o.type)
        for o in sess.get_outputs():
            print("output", o.name, o.shape, o.type)
        return 0
    if a.set is None or a.out is None:
        raise SystemExit("--set and --out are required")
    if a.out.exists():
        raise SystemExit(f"{a.out} exists")
    s = fr.open_set(a.set)
    idx = pick(s, a)
    name = sess.get_inputs()[0].name
    acc: dict[str, list] = {}
    t0 = time.time()
    for k, i in enumerate(idx):
        h = heads(sess.run(None, {name: fr.input_tensor(np.asarray(s.images[i]))}))
        for key, v in h.items():
            acc.setdefault(key, []).append(v.astype(np.float16))
        if k % 100 == 0:
            print(f"{k}/{len(idx)} {time.time() - t0:.0f}s", flush=True)
    np.savez_compressed(
        a.out,
        index=np.asarray(idx, np.int64),
        model_sha256=np.asarray(sha256(a.model)),
        set_root=np.asarray(str(a.set.resolve())),
        **{k: np.stack(v) for k, v in acc.items()},
    )
    print(f"{a.out}: {len(idx)} frames, {time.time() - t0:.0f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
