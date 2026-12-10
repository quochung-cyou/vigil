"""Binary PGM (Netpbm P5) images, 8- and 16-bit, as numpy arrays.

The one image format the recon structure tools exchange: the product's room
bin (vigil_recon_rooms) has no image crate, and PGM is a header and raw
samples. Netpbm's definition (netpbm.sourceforge.net/doc/pgm.html): "P5",
whitespace, width, whitespace, height, whitespace, maxval, one whitespace
character, then the raster; "Each gray value is ... 1 byte if maxval < 256,
otherwise 2 bytes. The most significant byte is first."

Only numpy is needed, so the same module runs on the host and inside the
ROS container (tools/recon/structure/ipa).
"""
from __future__ import annotations

from pathlib import Path

import numpy as np


def _token(buf: bytes, i: int) -> tuple[bytes, int]:
    """The next whitespace-separated header token from offset i (skipping '#' comments)."""
    n = len(buf)
    while i < n:
        c = buf[i:i + 1]
        if c == b"#":
            while i < n and buf[i:i + 1] not in (b"\n", b"\r"):
                i += 1
        elif c.isspace():
            i += 1
        else:
            break
    j = i
    while j < n and not buf[j:j + 1].isspace() and buf[j:j + 1] != b"#":
        j += 1
    if j == i:
        raise ValueError("PGM header ends early")
    return buf[i:j], j


def decode(buf: bytes) -> np.ndarray:
    """A P5 image as a (h, w) uint8 (maxval < 256) or uint16 array."""
    magic, i = _token(buf, 0)
    if magic != b"P5":
        raise ValueError(f"not a binary PGM (magic {magic!r})")
    w_s, i = _token(buf, i)
    h_s, i = _token(buf, i)
    m_s, i = _token(buf, i)
    w, h, maxval = int(w_s), int(h_s), int(m_s)
    if not (0 < maxval < 65536) or w <= 0 or h <= 0:
        raise ValueError(f"bad PGM header {w}x{h} maxval {maxval}")
    if not buf[i:i + 1].isspace():
        raise ValueError("PGM header not followed by one whitespace character")
    i += 1
    dtype = np.dtype(np.uint8) if maxval < 256 else np.dtype(">u2")
    need = w * h * dtype.itemsize
    if len(buf) - i < need:
        raise ValueError(f"PGM raster has {len(buf) - i} bytes, needs {need}")
    a = np.frombuffer(buf, dtype=dtype, count=w * h, offset=i).reshape(h, w)
    if int(a.max(initial=0)) > maxval:
        raise ValueError("PGM sample above maxval")
    return a.astype(np.uint8 if maxval < 256 else np.uint16)


def encode(a: np.ndarray) -> bytes:
    """A 2-D uint8 or uint16 array (or any integer array within 0..65535) as P5."""
    a = np.asarray(a)
    if a.ndim != 2:
        raise ValueError("PGM needs a 2-D array")
    if a.size and (int(a.min()) < 0 or int(a.max()) > 65535):
        raise ValueError("PGM samples must lie in 0..65535")
    h, w = a.shape
    if a.dtype == np.uint8:
        return b"P5\n%d %d\n255\n" % (w, h) + a.tobytes()
    return b"P5\n%d %d\n65535\n" % (w, h) + a.astype(">u2").tobytes()


def read(path: str | Path) -> np.ndarray:
    return decode(Path(path).read_bytes())


def write(path: str | Path, a: np.ndarray) -> None:
    Path(path).write_bytes(encode(a))
