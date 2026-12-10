"""
The one palette of the hardware CAD: every material key a part piece uses,
with its colour (sRGB), metalness, roughness, opacity and emission. The GLB
carries these as its glTF materials (the website draws with them as loaded),
and the STEP files carry the colour.

Colours are appearance choices [D], not datasheet facts; opacity < 1 marks
the see-through cases (battery case, room-node enclosure) so the inside reads.
"""
from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Finish:
    colour: str
    metallic: float
    roughness: float
    opacity: float = 1.0
    emissive: str | None = None


PALETTE: dict[str, Finish] = {
    "pcbGreen": Finish("#0f5132", 0.05, 0.55),
    "pcbRed": Finish("#9c1c1c", 0.05, 0.55),
    "pcbBlue": Finish("#1d3b66", 0.05, 0.55),
    "module": Finish("#2b3645", 0.2, 0.5),
    "chip": Finish("#111318", 0.3, 0.35),
    # A lidded flip-chip's parts (the System page lifts the lid off the die by these names).
    "substrate": Finish("#2f4a3a", 0.1, 0.5),
    "die": Finish("#3a4256", 0.5, 0.2),
    "lid": Finish("#c3c6cb", 0.6, 0.34),
    "ribbon": Finish("#c9b48a", 0.1, 0.5),
    "silver": Finish("#c7ccd3", 0.95, 0.25),
    "header": Finish("#0a0a0a", 0.1, 0.6),
    "gold": Finish("#d4a64a", 1.0, 0.3),
    "glass": Finish("#141821", 0.2, 0.08, 0.85),
    "aluminium": Finish("#a9b1ba", 0.9, 0.32),
    # Anodised deck: a bare mirror finish this size blooms white under the studio light.
    "plate": Finish("#3b424b", 0.6, 0.58),
    "plateDark": Finish("#24282e", 0.4, 0.6),
    "steel": Finish("#4a5059", 0.8, 0.45),
    "brakeHub": Finish("#8a9099", 0.85, 0.35),
    "lidar": Finish("#20242b", 0.4, 0.35),
    "cellWrap": Finish("#1a8f9e", 0.15, 0.45),
    "packCase": Finish("#cfd8e3", 0.0, 0.2, 0.16),
    "motor": Finish("#8d96a1", 0.85, 0.35),
    "estop": Finish("#d92b2b", 0.1, 0.4),
    "estopBase": Finish("#f2c230", 0.1, 0.5),
    "speaker": Finish("#191b20", 0.2, 0.7),
    "enclosure": Finish("#f1efe9", 0.0, 0.3, 0.2),
    "copper": Finish("#c26a3a", 1.0, 0.35),
    "irDie": Finish("#ff6a8b", 0.0, 0.5, 1.0, "#ff6a8b"),
    "tyre": Finish("#1b1c1f", 0.0, 0.85),
    "shell": Finish("#ece8df", 0.0, 0.45),
    "bumper": Finish("#3a3d43", 0.0, 0.8),
    "led": Finish("#ffb547", 0.0, 0.4, 1.0, "#ffb547"),
    "hdpe": Finish("#e9ece6", 0.0, 0.6, 0.85),
    # A volume reserved for parts not laid out yet (the electronics bay): see-through.
    "allocation": Finish("#9fb3c8", 0.0, 0.5, 0.14),
}


def rgb(hex_colour: str) -> tuple[float, float, float]:
    """sRGB hex to linear RGB (glTF baseColorFactor is linear)."""
    out = []
    for i in (1, 3, 5):
        c = int(hex_colour[i : i + 2], 16) / 255.0
        out.append(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4)
    return (out[0], out[1], out[2])
