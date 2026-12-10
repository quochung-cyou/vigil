"""
Every part of a vigil-hw assembly as a solid model (build123d), in
millimetres in the part's own frame: origin at the envelope centre, axes as
the export's part frame (x forward, y left, z up for an unrotated part).

Sizes come only from the export (AsmPart.size_m, features, dims), so the
datasheet or design source behind each number is the export's; the only
choices made here are how a kind of part is drawn inside its envelope (a
board is a 1.6 mm PCB at the bottom of its box, a LiDAR its base and turret)
and small visual radii, all marked [D].

A part is returned as a list of (material key, solid) pairs; the keys index
the one palette (palette.py) that the GLB, the STEP colours and the website
share.
"""
from __future__ import annotations

import math

from build123d import (
    Axis,
    Box,
    Cylinder,
    Location,
    Pos,
    Rot,
    Shape,
    Solid,
    Sphere,
    fillet,
)

MM = 1000.0
PCB_MM = 1.6  # [D] FR-4 board thickness
LIDAR_BASE_MM = 23.1  # slamtec-c1 Figure 4-1: base block below the turret

Pieces = list[tuple[str, Shape]]


def mm3(v) -> tuple[float, float, float]:
    return (v[0] * MM, v[1] * MM, v[2] * MM)


NECK_TUBE_WALL_MM = 2.0  # [D] drawing style of a bought telescope tube until its drawing is indexed


def dim(part: dict, quantity_prefix: str) -> float | None:
    """A dimension of the part by quantity (mm), from the export."""
    for d in part.get("dims", []):
        if d["quantity"].startswith(quantity_prefix) and d["valueMm"] > 0:
            return float(d["valueMm"])
    return None


def wall_of(part: dict) -> float:
    """The wall of a part we make: required from the export (its printability depends on it)."""
    w = dim(part, "wall")
    if w is None:
        raise ValueError(f"{part['id']} ({part['model']}): the export gives no 'wall' dimension")
    return w


def cyl_z(r: float, h: float) -> Solid:
    return Cylinder(r, h)


def cyl_y(r: float, h: float) -> Solid:
    return Rot(90, 0, 0) * Cylinder(r, h)


def cyl_x(r: float, h: float) -> Solid:
    return Rot(0, 90, 0) * Cylinder(r, h)


def tube_z(r_out: float, r_in: float, h: float) -> Solid:
    return Cylinder(r_out, h) - Cylinder(r_in, h + 0.2)


def soft_box(x: float, y: float, z: float, r: float) -> Solid:
    """A box with its edges rounded by r [D visual radius], or sharp if too small."""
    b = Box(x, y, z)
    r = min(r, 0.45 * min(x, y, z))
    if r < 0.2:
        return b
    try:
        return fillet(b.edges(), r)
    except Exception:  # noqa: BLE001 - OCC refuses some radii; keep the true envelope
        return b


def board_material(part: dict) -> str:
    pid = part["id"]
    if pid.startswith("tms570"):
        return "pcbRed"
    if pid in ("pi5", "hat") or part["model"] in ("CameraModule", "RadarChip"):
        return "pcbGreen"
    return "pcbBlue"


# ----- features ---------------------------------------------------------------


def oriented(f: dict, solid: Shape) -> Shape:
    """A feature's solid turned by the feature's own rpy (R = Rz·Ry·Rx, the export's convention)
    about the feature centre; features without one are axis-aligned in their part, as before."""
    rpy = f.get("rpyRad")
    if not rpy or not any(rpy):
        return solid
    c = mm3(f["posM"])
    r, p, y = (math.degrees(a) for a in rpy)
    return Pos(*c) * Rot(0, 0, y) * Rot(0, p, 0) * Rot(r, 0, 0) * Pos(-c[0], -c[1], -c[2]) * solid


def feature_pieces(f: dict, part: dict) -> Pieces:
    """Solids a feature adds (holes and cut-outs are removed by cut_features), oriented as the feature."""
    pieces = form_pieces(f, part) if f.get("form") else _feature_pieces(f)
    return [(key, oriented(f, s)) for key, s in pieces]


# ----- chip and connector forms (the export's FeatureForm) ----------------------
# Drawing style of each form inside the feature's envelope [D]: the vendors' drawings give
# the outlines and heights; these proportions only shape what is inside them.
SUBSTRATE_MM = 0.6  # organic substrate of a lidded flip-chip
DIE_FRACTION = 0.62  # die side / package side
DIE_MM = 0.2
LID_FRACTION = 0.86  # lid side / package side
HEADER_BASE_MM = 2.5  # plastic base of a pin header
PIN_MM = 0.64  # square pin side (0.025 in, the header standard)
PITCH_MM = 2.54
OPENING_MM = 0.3  # depth of a jack opening drawn into its face
JACK_PORTS = {"UsbC": 1, "MicroHdmi": 1, "MicroUsb": 1, "UsbStack": 2, "Rj45": 1}


def jack_side(f: dict, part: dict) -> tuple[int, float]:
    """(axis 0/1, sign) of the side a jack opens on: its mating axis (`mate`, part frame), which
    the export sets by its one rule (vigil-hw assembly::mate); a jack opens out of a board edge."""
    where = f"{part['id']}.{f['id']}"
    if f.get("rpyRad") and any(f["rpyRad"]):
        raise ValueError(f"{where}: a jack's opening is drawn along its mating axis in the part frame; a turned jack is not drawn")
    m = f.get("mate")
    if m is None:
        raise ValueError(f"{where}: a jack without a mating axis (mate) in the export")
    axes = [k for k in range(3) if abs(m[k]) > 1e-9]
    if len(axes) != 1 or axes[0] == 2 or abs(abs(m[axes[0]]) - 1.0) > 1e-9:
        raise ValueError(f"{where}: mating axis {m} is not along the board's x or y (a jack opens out of a board edge)")
    return axes[0], math.copysign(1.0, m[axes[0]])


def form_pieces(f: dict, part: dict) -> Pieces:
    """A feature in its form: package layers, pads, pins or a jack's shell and openings (feature
    frame before its own turn: centred on posM, thickness along z from its bottom face)."""
    x, y, z = mm3(f["posM"])
    sx, sy, sz = mm3(f["sizeM"])
    z0 = z - sz / 2
    form = f["form"]

    def box(key: str, bx: float, by: float, bz: float, cx: float = x, cy: float = y, bottom: float = z0):
        return (key, Pos(cx, cy, bottom + bz / 2) * Box(bx, by, bz))

    def pin1(key: str) -> tuple[str, Shape]:
        return (key, Pos(x - sx * 0.38, y + sy * 0.38, z0 + sz) * Cylinder(min(sx, sy) * 0.035, 0.06))

    if form == "LiddedFlipChip":
        return [
            box("substrate", sx, sy, SUBSTRATE_MM),
            box("die", sx * DIE_FRACTION, sy * DIE_FRACTION, DIE_MM, bottom=z0 + SUBSTRATE_MM),
            box("lid", sx * LID_FRACTION, sy * LID_FRACTION, sz - SUBSTRATE_MM, bottom=z0 + SUBSTRATE_MM),
        ]
    if form == "Bga":
        return [box("chip", sx, sy, sz), pin1("silver")]
    if form == "Qfn":
        pad = min(sx, sy) * 0.06
        out = pad * 0.3  # the pads stand just proud of the body's sides
        return [
            box("chip", sx, sy, sz),
            box("gold", sx * 0.8, pad, sz * 0.3, cy=y + sy / 2 - pad / 2 + out),
            box("gold", sx * 0.8, pad, sz * 0.3, cy=y - sy / 2 + pad / 2 - out),
            box("gold", pad, sy * 0.8, sz * 0.3, cx=x + sx / 2 - pad / 2 + out),
            box("gold", pad, sy * 0.8, sz * 0.3, cx=x - sx / 2 + pad / 2 - out),
            pin1("silver"),
        ]
    if form == "ShieldCan":
        return [box("silver", sx, sy, sz * 0.92), box("silver", sx * 0.9, sy * 0.9, sz)]
    if form == "PinHeader":
        cols, rows = max(1, round(sx / PITCH_MM)), max(1, round(sy / PITCH_MM))
        pins = [
            box("gold", PIN_MM, PIN_MM, sz, cx=x - sx / 2 + PITCH_MM * (c + 0.5), cy=y - sy / 2 + PITCH_MM * (r + 0.5))
            for c in range(cols)
            for r in range(rows)
        ]
        return [box("header", sx, sy, HEADER_BASE_MM), *pins]
    if form == "FpcConnector":
        return [box("header", sx, sy, sz), box("ribbon", sx * 0.45, sy * 0.96, sz * 0.3, cx=x + sx * 0.2, bottom=z0 + sz)]
    if form in JACK_PORTS or form == "DcJack":
        axis, sign = jack_side(f, part)
        across = sy if axis == 0 else sx
        face = (x, y)[axis] + sign * ((sx, sy)[axis] / 2 - OPENING_MM / 2 + 0.05)
        pieces = [box("silver", sx, sy, sz)]
        if form == "DcJack":
            r = min(across, sz) * 0.3
            bore = cyl_x(r, OPENING_MM) if axis == 0 else cyl_y(r, OPENING_MM)
            at = (face, y) if axis == 0 else (x, face)
            return pieces + [("header", Pos(at[0], at[1], z) * bore)]
        ports = JACK_PORTS[form]
        slot_h = sz * 0.7 / ports
        for i in range(ports):
            bottom = z0 + sz * 0.15 + i * slot_h + slot_h * 0.19
            w, d = (OPENING_MM, across * 0.72) if axis == 0 else (across * 0.72, OPENING_MM)
            cx, cy = (face, y) if axis == 0 else (x, face)
            pieces.append(box("header", w, d, slot_h * 0.62, cx=cx, cy=cy, bottom=bottom))
        return pieces
    raise ValueError(f"{part['id']}.{f['id']}: no drawing for form {form}")


def _feature_pieces(f: dict) -> Pieces:
    x, y, z = mm3(f["posM"])
    sx, sy, sz = mm3(f["sizeM"])
    at = Pos(x, y, z)
    k = f["kind"]
    if k == "Connector":
        return [("silver", at * Box(sx, sy, sz))]
    if k == "Header":
        return [("header", at * Box(sx, sy, sz))]
    if k == "Chip":
        return [("chip", at * Box(sx, sy, max(sz, 0.2)))]
    if k == "Emitter":
        return [("irDie", at * Box(sx, sy, max(sz, 0.1)))]
    if k == "Lens":
        # The lens axis is the feature's thinnest dimension.
        d = sorted([(sx, "x"), (sy, "y"), (sz, "z")])
        length, axis = d[0]
        r = d[1][0] / 2
        solid = {"x": cyl_x, "y": cyl_y, "z": cyl_z}[axis](r, max(length, 0.3))
        return [("glass", at * solid)]
    if k == "Window":
        # An optical window band around the part's vertical axis.
        r_out = sx / 2
        return [("glass", at * tube_z(r_out + 0.3, r_out - 0.6, sz))]
    if k == "Cell":
        # Cell along x: wrap and positive cap (molicel-p42a size from the export).
        r = sy / 2
        return [
            ("cellWrap", at * cyl_x(r, sx * 0.97)),
            ("silver", Pos(x + sx * 0.49, y, z) * cyl_x(r * 0.55, sx * 0.02)),
        ]
    return []


def cut_features(solid: Shape, part: dict, cut_z: tuple[float, float] | None = None) -> Shape:
    """Remove holes and cut-outs; holes run along z through cut_z (z0, z1) when given."""
    for f in part["features"]:
        x, y, z = mm3(f["posM"])
        sx, sy, sz = mm3(f["sizeM"])
        if f["kind"] == "Hole":
            if cut_z is not None:
                z0, z1 = cut_z
                h = z1 - z0 + 0.4
                solid = solid - oriented(f, Pos(x, y, (z0 + z1) / 2) * Cylinder(sx / 2, h))
            else:
                solid = solid - oriented(f, Pos(x, y, z) * Cylinder(sx / 2, sz))
        elif f["kind"] == "Cutout":
            shape = f.get("shape") or "Box"
            depth = f["depthM"] * MM if f.get("depthM") is not None else None
            hz = depth if depth is not None else sz
            tool = {
                "CylinderZ": lambda: Cylinder(sx / 2, hz),
                "CylinderY": lambda: cyl_y(sz / 2, sy),
                "Sphere": lambda: Sphere(sx / 2),
                # A band cut-out removes a full ring through the wall (a 360° window).
                "Band": lambda: Cylinder(sx / 2 + 50.0, hz),
            }.get(shape, lambda: Box(sx, sy, hz))()
            solid = solid - oriented(f, Pos(x, y, z) * tool)
    return solid


# ----- bodies by kind ---------------------------------------------------------


def pcb(part: dict, w: float, d: float, h: float, material: str | None = None) -> tuple[str, Shape]:
    t = min(PCB_MM, h)
    z0 = -h / 2
    # A round board (the pendant's) is a disc of the envelope's diameter.
    outline = Cylinder(w / 2, t) if part.get("shape") == "CylinderZ" else Box(w, d, t)
    board = Pos(0, 0, z0 + t / 2) * outline
    board = cut_features(board, part, (z0, z0 + t))
    return (material or board_material(part), board)


def _wedge(start_deg: float, arc_deg: float, reach: float) -> Shape:
    """The sector from start_deg over arc_deg about the part's z axis (no bounding-box alignment,
    which would move a partial cylinder off the axis)."""
    return Rot(0, 0, start_deg) * Pos(0, 0, -reach / 2) * Cylinder(reach, reach, arc_size=arc_deg, align=None)


def lap_region(part: dict, lap: dict, sweep: float) -> Shape:
    """The material a lap moves: the lap's side of the wall (its depthFraction of wallM) over
    overlapDeg past the End edge (the tongue the segment keeps) or inside the Start edge (the
    rebate it gives up for its neighbour's tongue). Tongue and rebate are the same region one
    sweep apart, so the two segments' laps are complementary."""
    w, d, h = mm3(part["sizeM"])
    reach = max(w, d, h) * 2.0 + 10.0
    r_out = w / 2
    wall = lap["wallM"] * MM
    keep = wall * lap["depthFraction"]
    start = sweep / 2 if lap["end"] == "End" else -sweep / 2
    wedge = _wedge(start, lap["overlapDeg"], reach)
    if part["model"] not in ("Shell", "BumperBand", "LedRing"):
        raise ValueError(f"{part['id']} ({part['model']}): laps are drawn on vertical ring walls only")
    if lap["side"] == "Inner":
        side = Pos(0, 0, -reach / 2) * Cylinder(r_out - wall + keep, reach, align=None)
    else:
        side = Pos(0, 0, -reach / 2) * (Cylinder(reach, reach, align=None) - Cylinder(r_out - keep, reach, align=None))
    return wedge & side


def _bosses(part: dict) -> list[Shape]:
    """The part's bosses (FeatureKind::Boss), each with the holes that run into it removed."""
    out = []
    for f in part["features"]:
        if f["kind"] != "Boss":
            continue
        c = mm3(f["posM"])
        sx, _, sz = mm3(f["sizeM"])
        boss = oriented(f, Pos(*c) * Cylinder(sx / 2, sz))
        for hole in part["features"]:
            if hole["kind"] == "Hole" and math.dist(mm3(hole["posM"]), c) < sx:
                hx, _, hz = mm3(hole["sizeM"])
                boss = boss - oriented(hole, Pos(*mm3(hole["posM"])) * Cylinder(hx / 2, hz))
        out.append(boss)
    return out


def sweep_of(part: dict, solid: Shape) -> Shape:
    """A segment of a round part: the solid within ±sweepDeg/2 about the part's +x (sweepDeg
    from the export; None: the whole circle), with its laps (the End tongue added, the Start
    rebate removed) and its bosses."""
    sweep = part.get("sweepDeg")
    if sweep is None or sweep >= 360.0:
        return solid
    w, d, h = mm3(part["sizeM"])
    reach = max(w, d, h) * 2.0 + 10.0
    seg = solid & _wedge(-sweep / 2, sweep, reach)
    for lap in part.get("joints") or []:
        region = lap_region(part, lap, sweep)
        seg = seg + (solid & region) if lap["end"] == "End" else seg - region
    for boss in _bosses(part):
        seg = seg + boss
    return seg


def body_pieces(part: dict) -> Pieces:
    """The solids of the part's body (mm, part frame), cut to its segment where it is one."""
    return [(key, sweep_of(part, s)) for key, s in _body_pieces(part)]


def _body_pieces(part: dict) -> Pieces:
    w, d, h = mm3(part["sizeM"])
    m = part["model"]
    if m in ("Board", "Hat", "RadarChip"):
        return [pcb(part, w, d, h)]
    if m == "CameraModule":
        return [
            pcb(part, w, d, h),
            ("chip", Pos(0, 0, 1.5) * Box(8.5, 8.5, max(h - 3.0, 0.5))),
        ]
    if m == "Module":
        # An allocation envelope (the electronics bay until its boards are laid out): the volume it reserves.
        return [("allocation", cut_features(Box(w, d, h), part))]
    if m == "Lidar":
        base_h = min(LIDAR_BASE_MM, h)
        base = Pos(0, 0, -h / 2 + base_h / 2) * soft_box(w, d, base_h, 2.0)
        base = cut_features(base, part)
        turret = Pos(0, 0, -h / 2 + base_h + (h - base_h) / 2) * Cylinder(w * 0.43, max(h - base_h, 0.5))
        return [("lidar", base), ("lidar", turret)]
    if m == "DepthCamera":
        return [("aluminium", soft_box(w, d, h, 3.0))]
    if m == "CellPack":
        wall = dim(part, "wall") or 1.5  # the enclosure wall from the export, else [D]
        case = cut_features(Box(w, d, h) - Box(w - 2 * wall, d - 2 * wall, h - 2 * wall), part)
        return [("packCase", case)]
    if m == "Motor":
        r = w / 2
        return [("motor", cyl_y(r, d))]
    if m == "Brake":
        r = w / 2
        return [("steel", cyl_y(r, d)), ("brakeHub", cyl_y(r * 0.35, d + 2.0))]
    if m == "Wheel":
        r, width = w / 2, d
        tyre = cyl_y(r, width)
        try:
            tyre = fillet(tyre.edges(), min(width * 0.28, r * 0.2))
        except Exception:  # noqa: BLE001
            pass
        hub = cyl_y(r * 0.48, width * 1.04)
        return [("tyre", tyre - cyl_y(r * 0.5, width * 1.2)), ("aluminium", hub)]
    if m == "Caster":
        if part["shape"] != "Sphere":
            raise ValueError(f"{part['id']}: a caster is its ball (the cup is a CasterHousing)")
        return [("steel", Sphere(w / 2))]
    if m == "CasterHousing":
        # The housing the ball sits in: a cylinder open toward the ball (2 mm wall [D] until its drawing is read).
        cup = Cylinder(w / 2, h) - Pos(0, 0, -1.0) * Cylinder(w / 2 - 2.0, h)
        return [("steel", cup)]
    if m == "Relay":
        # A safety relay module: its housing envelope; the terminal rows are its connector features.
        return [("module", soft_box(w, d, h, 1.5))]
    if m == "EStop":
        return [
            ("estopBase", Pos(0, 0, -h * 0.25) * Cylinder(w * 0.6, h * 0.5)),
            ("estop", Pos(0, 0, h * 0.25) * Cylinder(w * 0.5, h * 0.5)),
        ]
    if m == "BumperBand":
        wall = wall_of(part)
        return [("bumper", tube_z(w / 2, w / 2 - wall, h))]
    if m == "TofSensor":
        return [("pcbBlue", Box(w, d, h))]
    if m == "LedRing":
        width = dim(part, "wall") or 4.0  # the ring's band from the export, else a 4 mm strip [D]
        return [("led", tube_z(w / 2, w / 2 - width, h))]
    if m == "IrLed":
        return [("chip", Box(w, d, h * 0.6)), ("glass", Pos(0, 0, h * 0.3) * Sphere(min(w, d) * 0.42))]
    if m == "MicArray":
        return [("pcbBlue", Cylinder(w / 2, h))]
    if m == "Speaker":
        r = w / 2
        cone = Cylinder(r, h) - Pos(0, 0, h * 0.2) * Cylinder(r * 0.8, h * 0.7)
        return [("speaker", cone)]
    if m == "Neck":
        # A telescope tube: its wall from the export where given, else the drawing style.
        wall = dim(part, "wall") or NECK_TUBE_WALL_MM
        return [("aluminium", tube_z(w / 2, w / 2 - wall, h))]
    if m == "Head":
        wall = wall_of(part)
        shell = Cylinder(w / 2, h) - Pos(0, 0, -wall / 2) * Cylinder(w / 2 - wall, h - wall + 0.2)
        return [("shell", cut_features(shell, part))]
    if m == "Shell":
        wall = wall_of(part)
        return [("shell", cut_features(tube_z(w / 2, w / 2 - wall, h), part))]
    if m == "Dome":
        return [("shell", dome(part, w / 2, h))]
    if m == "Plate":
        deck = Cylinder(w / 2, h) if part["shape"] == "CylinderZ" else Box(w, d, h)
        return [("plate", cut_features(deck, part))]
    if m == "Ballast":
        return [("steel", cut_features(Cylinder(w / 2, h), part))]
    if m == "Enclosure":
        wall = wall_of(part)
        if part["shape"] == "CylinderZ":
            outer = Cylinder(w / 2, h)
            inner = Cylinder(w / 2 - wall, h - 2 * wall)
        else:
            outer = Box(w, d, h)
            inner = Box(w - 2 * wall, d - 2 * wall, h - 2 * wall)
        return [("enclosure", outer - inner)]
    if m == "Lens":
        # Radar lens: a disc of the export's diameter and thickness [D form].
        return [("hdpe", Cylinder(w / 2, h))]
    if m == "Dock":
        plate = Box(w, d, h)
        pads = [Pos(w / 2, sy * d * 0.25, 0) * Box(1.0, d * 0.3, h * 0.6) for sy in (-1, 1)]
        return [("plateDark", plate)] + [("copper", p) for p in pads]
    if m == "BumperSwitch":
        return [("chip", Box(w, d, h))]
    raise ValueError(f"no drawing style for part model {m!r} ({part['id']})")


def dome(part: dict, r: float, rise: float) -> Shape:
    """Spherical cap of base radius r and rise, shelled by the part's wall, centred on its envelope."""
    wall = wall_of(part)
    rs = (r * r + rise * rise) / (2 * rise)
    centre_z = rise / 2 - rs  # cap apex at +rise/2, base plane at -rise/2
    slab = Pos(0, 0, 0) * Box(2 * r + 2, 2 * r + 2, rise)
    outer = (Pos(0, 0, centre_z) * Sphere(rs)) & slab
    inner = (Pos(0, 0, centre_z) * Sphere(rs - wall)) & Pos(0, 0, -wall / 2) * Box(2 * r + 2, 2 * r + 2, rise + wall)
    return cut_features(outer - inner, part)


def feature_groups(part: dict) -> list[tuple[str, Pieces]]:
    """The solids of each feature that adds material, under a name unique in the part
    (the feature id; repeats get _2, _3 ...): one named node each in the GLB."""
    out: list[tuple[str, Pieces]] = []
    seen: dict[str, int] = {}
    for f in part["features"]:
        pieces = feature_pieces(f, part)
        if not pieces:
            continue
        seen[f["id"]] = seen.get(f["id"], 0) + 1
        name = f["id"] if seen[f["id"]] == 1 else f"{f['id']}_{seen[f['id']]}"
        out.append((name, pieces))
    return out


def part_pieces(part: dict) -> Pieces:
    """Every solid of a part, in its frame (mm): its body, then its features."""
    pieces = body_pieces(part)
    for f in part["features"]:
        pieces.extend(feature_pieces(f, part))
    for key, s in pieces:
        if s is None or not s.is_valid:
            raise ValueError(f"{part['id']}: invalid solid for {key}")
    return pieces


def bbox_mm(pieces: Pieces) -> tuple[tuple[float, float, float], tuple[float, float, float]]:
    lo = [math.inf] * 3
    hi = [-math.inf] * 3
    for _, s in pieces:
        b = s.bounding_box()
        for i, (a, c) in enumerate(((b.min.X, b.max.X), (b.min.Y, b.max.Y), (b.min.Z, b.max.Z))):
            lo[i] = min(lo[i], a)
            hi[i] = max(hi[i], c)
    return (tuple(lo), tuple(hi))  # type: ignore[return-value]


__all__ = ["part_pieces", "bbox_mm", "Pieces", "MM", "Axis", "Location"]
