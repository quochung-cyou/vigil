"""Parametric scene models, built in Blender (bmesh) from cited dimensions.

Imported by tools/scene/build_assets.py inside Blender. Every builder
returns its parts as Blender mesh objects in the canonical asset frame
(metres, Blender Z up, which the glTF export turns into Y up):

- x across the item, y front to back with the FRONT at -y, z up; the
  footprint centred on the origin, the floor at z = 0;
- the bed: x along its length with the head end at -x (the layout's bed
  frame: vigil-optics and the body pose put the head there);
- the walker: x forward, away from its user, y left (its spec's frame).

Parts are named "<asset>/<part>" and every face carries a material whose
name is a tools/scene/materials.json id. Dimensions not in a cited document
are design values, marked [D] where they are set.
"""

from __future__ import annotations

import json
import math

import bmesh
import bpy
from mathutils import Matrix, Vector


def srgb_to_linear(c: float) -> float:
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def material_name(part: str, mid: str) -> str:
    """A parametric part's glTF material name, "<part>:<materials.json id>":
    unique per part, so tools/assets/pack_glb.py can match every packed mesh
    to its source mesh."""
    return f"{part}:{mid}"


def physics_id(gltf_material: str) -> str:
    return gltf_material.rsplit(":", 1)[1]


def material(part: str, mid: str, catalogue: dict) -> bpy.types.Material:
    """The Blender material for a materials.json id on one part, its look
    from `pbr` (baseColor is sRGB-encoded there; glTF and Principled take
    linear)."""
    name = material_name(part, mid)
    m = bpy.data.materials.get(name)
    if m is not None:
        return m
    pbr = catalogue[mid]["pbr"]
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    bsdf = m.node_tree.nodes.get("Principled BSDF")
    r, g, b = (srgb_to_linear(c) for c in pbr["baseColor"])
    bsdf.inputs["Base Color"].default_value = (r, g, b, 1.0)
    bsdf.inputs["Roughness"].default_value = pbr["roughness"]
    bsdf.inputs["Metallic"].default_value = pbr["metallic"]
    return m


class Part:
    """One named mesh object built from boxes, cylinders and frusta."""

    def __init__(self, name: str, catalogue: dict):
        self.name = name
        self.catalogue = catalogue
        self.bm = bmesh.new()
        self.mats: list[str] = []

    def _index(self, mid: str) -> int:
        if mid not in self.mats:
            self.mats.append(mid)
        return self.mats.index(mid)

    def _new(self, before: set, mid: str, smooth_sides: bool) -> list:
        faces = [f for f in self.bm.faces if f not in before]
        i = self._index(mid)
        for f in faces:
            f.material_index = i
            f.smooth = smooth_sides and len(f.verts) == 4
        return faces

    def box(self, mid: str, x: tuple, y: tuple, z: tuple) -> list:
        before = set(self.bm.faces)
        verts = bmesh.ops.create_cube(self.bm, size=1.0)["verts"]
        m = Matrix.Translation(((x[0] + x[1]) / 2, (y[0] + y[1]) / 2, (z[0] + z[1]) / 2)) @ Matrix.Diagonal(
            (x[1] - x[0], y[1] - y[0], z[1] - z[0], 1.0))
        bmesh.ops.transform(self.bm, matrix=m, verts=verts)
        return self._new(before, mid, False)

    def frustum(self, mid: str, a, b, r0: float, r1: float, seg: int = 24, caps: bool = True,
                scale_xy: tuple = (1.0, 1.0)) -> list:
        """A cone frustum from point a (radius r0) to b (radius r1); an
        elliptic section with `scale_xy` (applied before orienting)."""
        a, b = Vector(a), Vector(b)
        axis = b - a
        before = set(self.bm.faces)
        verts = bmesh.ops.create_cone(self.bm, cap_ends=caps, cap_tris=False, segments=seg,
                                      radius1=r0, radius2=r1, depth=axis.length)["verts"]
        rot = Vector((0, 0, 1)).rotation_difference(axis.normalized()).to_matrix().to_4x4()
        m = Matrix.Translation((a + b) / 2) @ rot @ Matrix.Diagonal((scale_xy[0], scale_xy[1], 1.0, 1.0))
        bmesh.ops.transform(self.bm, matrix=m, verts=verts)
        return self._new(before, mid, True)

    def cyl(self, mid: str, a, b, r: float, seg: int = 24, caps: bool = True, scale_xy=(1.0, 1.0)) -> list:
        return self.frustum(mid, a, b, r, r, seg, caps, scale_xy)

    def sphere(self, mid: str, c, r: float, seg: int = 16) -> None:
        before = set(self.bm.faces)
        verts = bmesh.ops.create_uvsphere(self.bm, u_segments=seg, v_segments=seg // 2, radius=r)["verts"]
        bmesh.ops.translate(self.bm, vec=Vector(c), verts=verts)
        for f in self._new(before, mid, False):
            f.smooth = True

    def finish(self) -> bpy.types.Object:
        # Triangulated here with a fixed rule, so the export is the same on every run.
        bmesh.ops.triangulate(self.bm, faces=self.bm.faces[:], quad_method="FIXED", ngon_method="EAR_CLIP")
        mesh = bpy.data.meshes.new(self.name)
        self.bm.normal_update()
        self.bm.to_mesh(mesh)
        self.bm.free()
        for mid in self.mats:
            mesh.materials.append(material(self.name, mid, self.catalogue))
        obj = bpy.data.objects.new(self.name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


def cavity(part: Part, faces: list, rim: float, depth: float) -> None:
    """Sink a basin into the top face of the last primitive: inset a flat
    rim, inset a near-vertical wall, push the floor down by `depth`."""
    top = max((f for f in faces if f.normal.z > 0.9), key=lambda f: f.calc_center_median().z)
    bmesh.ops.inset_individual(part.bm, faces=[top], thickness=rim, depth=0.0)
    bmesh.ops.inset_individual(part.bm, faces=[top], thickness=0.004, depth=0.0)
    bmesh.ops.translate(part.bm, vec=Vector((0, 0, -depth)), verts=list(top.verts))


# ---------------------------------------------------------------- care bed

# Burmeier Dali, instruction manual (tools/scene/sources.json documents):
DALI_EXTERNAL_M = (2.18, 1.02)  # 4.4: external dimensions 102 x 218 cm (W x L)
DALI_BASE_M = (2.00, 0.90)  # 4.4 and 11.1.1: mattress base / mattress 200 x 90 cm
DALI_BASE_HEIGHT_M = (0.40, 0.80)  # 4.5.5: mattress base height approx. 40-80 cm (standard)
DALI_MATTRESS_M = (0.10, 0.15)  # 11.1.1: mattress thickness 10-15 cm
MATTRESS_M = sum(DALI_MATTRESS_M) / 2  # the middle of the approved range [D]
HEAD_TOP_M, FOOT_TOP_M = 0.90, 0.80  # end-chassis heights, not in the manual [D]
POST_M = 0.04  # chassis post section [D]
CASTOR_R_M, CASTOR_W_M = 0.05, 0.03  # castors [D]


def care_bed(cat: dict, top_m: float) -> list:
    """The Dali at a lying-surface (mattress top) height `top_m`: its base
    set to top_m - MATTRESS_M, which must be within the adjustment range."""
    base = top_m - MATTRESS_M
    lo, hi = DALI_BASE_HEIGHT_M
    if not lo <= base <= hi:
        raise ValueError(f"mattress base at {base:.3f} m is outside the Dali's {lo}-{hi} m adjustment")
    L, W = DALI_EXTERNAL_M
    bl, bw = DALI_BASE_M
    hx, hy, ex = L / 2, W / 2, (L - bl) / 2  # ex: the end chassis' share of the length
    chassis, panels, frame = Part("bed/chassis", cat), Part("bed/panels", cat), Part("bed/base", cat)
    castors, bars, mattress = Part("bed/castors", cat), Part("bed/side_bars", cat), Part("bed/mattress", cat)
    for sx, top in ((-1, HEAD_TOP_M), (1, FOOT_TOP_M)):
        xo = sx * hx  # outer face of this end
        x = (xo - sx * POST_M, xo) if sx > 0 else (xo, xo - sx * POST_M)
        for sy in (-1, 1):
            yc = sy * (hy - POST_M / 2)
            chassis.box("steel_powder_coated", x, (yc - POST_M / 2, yc + POST_M / 2), (2 * CASTOR_R_M, top))
            xc = xo - sx * CASTOR_R_M  # castor flush with the end face
            castors.cyl("rubber", (xc, yc - CASTOR_W_M / 2, CASTOR_R_M), (xc, yc + CASTOR_W_M / 2, CASTOR_R_M), CASTOR_R_M)
        # cross tubes at the bottom and top, a wooden panel between [D]
        inner = (-hy + POST_M, hy - POST_M)
        chassis.box("steel_powder_coated", x, inner, (2 * CASTOR_R_M, 2 * CASTOR_R_M + POST_M))
        chassis.box("steel_powder_coated", x, inner, (top - POST_M, top))
        px = (min(x) + 0.01, max(x) - 0.01)
        panels.box("wood_solid", px, inner, (base + 0.02, top - POST_M))
        # the motorised guide carrying the mattress base, inside the end [D]
        gx = sorted((xo, xo - sx * ex))
        chassis.box("steel_powder_coated", tuple(gx), (-0.06, 0.06), (2 * CASTOR_R_M, base - 0.04))
    # mattress base: steel rim, wooden slatted deck [D]
    fx, fy = (-bl / 2, bl / 2), (-bw / 2, bw / 2)
    for y in ((-bw / 2, -bw / 2 + 0.04), (bw / 2 - 0.04, bw / 2)):
        frame.box("steel_powder_coated", fx, y, (base - 0.04, base))
    for x in ((-bl / 2, -bl / 2 + 0.04), (bl / 2 - 0.04, bl / 2)):
        frame.box("steel_powder_coated", x, fy, (base - 0.04, base))
    frame.box("wood_solid", (fx[0] + 0.04, fx[1] - 0.04), (fy[0] + 0.04, fy[1] - 0.04), (base - 0.025, base - 0.01))
    # safety side bars, lowered (two per side) [D]: section 20 x 80 mm
    for sy in (-1, 1):
        y = (sy * hy - 0.02, sy * hy) if sy > 0 else (sy * hy, sy * hy + 0.02)
        for z0 in (base - 0.20, base - 0.10):
            bars.box("wood_solid", fx, y, (z0, z0 + 0.08))
    mattress.box("mattress_textile", fx, fy, (base, top_m))
    return [p.finish() for p in (chassis, panels, frame, castors, bars, mattress)]


# ---------------------------------------------------------------- wardrobe

BOARD_M = 0.018  # chipboard carcass and doors [D]
PLINTH_M = 0.08  # plinth height [D]
GAP_M = 0.003  # door gap [D]


def wardrobe(cat: dict, size: list, doors: int) -> list:
    w, d, h = size
    hx = w / 2
    front = -d / 2
    door_face = front + 0.03  # handles sit in front of the doors, inside the footprint
    carcass, door_part, handles = Part("wardrobe/carcass", cat), Part("wardrobe/doors", cat), Part("wardrobe/handles", cat)
    cy = (door_face + BOARD_M, d / 2)
    carcass.box("chipboard_laminate", (-hx, -hx + BOARD_M), cy, (0.0, h))
    carcass.box("chipboard_laminate", (hx - BOARD_M, hx), cy, (0.0, h))
    carcass.box("chipboard_laminate", (-hx + BOARD_M, hx - BOARD_M), cy, (h - BOARD_M, h))
    carcass.box("chipboard_laminate", (-hx + BOARD_M, hx - BOARD_M), cy, (PLINTH_M, PLINTH_M + BOARD_M))
    carcass.box("chipboard_laminate", (-hx + BOARD_M, hx - BOARD_M), (d / 2 - 0.003, d / 2), (PLINTH_M, h - BOARD_M))
    carcass.box("chipboard_laminate", (-hx + BOARD_M, hx - BOARD_M), (cy[0] + 0.03, cy[0] + 0.03 + BOARD_M), (0.0, PLINTH_M))
    dw = (w - (doors + 1) * GAP_M) / doors
    for i in range(doors):
        x0 = -hx + GAP_M + i * (dw + GAP_M)
        door_part.box("chipboard_laminate", (x0, x0 + dw), (door_face, door_face + BOARD_M), (PLINTH_M + GAP_M, h - GAP_M))
        # bar handle at the edge that meets the neighbouring door (left door: right edge) [D]
        hxc = x0 + dw - 0.04 if i % 2 == 0 else x0 + 0.04
        zc = 1.05
        handles.cyl("aluminium", (hxc, front + 0.006, zc - 0.08), (hxc, front + 0.006, zc + 0.08), 0.006, seg=12)
        for z in (zc - 0.07, zc + 0.07):
            handles.cyl("aluminium", (hxc, front, z), (hxc, door_face, z), 0.004, seg=8)
    return [p.finish() for p in (carcass, door_part, handles)]


# ---------------------------------------------------------------- table

def table(cat: dict, size: list) -> list:
    """Top, four legs and an apron [D]: top 30 mm, legs 60 mm square set
    40 mm in, apron 80 mm deep."""
    w, d, h = size
    hx, hy, top, leg, inset, apron = w / 2, d / 2, 0.03, 0.06, 0.04, 0.08
    p = Part("table/wood", cat)
    p.box("wood_solid", (-hx, hx), (-hy, hy), (h - top, h))
    for sx in (-1, 1):
        for sy in (-1, 1):
            x = sorted((sx * (hx - inset), sx * (hx - inset - leg)))
            y = sorted((sy * (hy - inset), sy * (hy - inset - leg)))
            p.box("wood_solid", tuple(x), tuple(y), (0.0, h - top))
    ax, ay = hx - inset - leg / 2, hy - inset - leg / 2
    for sy in (-1, 1):
        p.box("wood_solid", (-ax, ax), (sy * ay - 0.01, sy * ay + 0.01), (h - top - apron, h - top))
    for sx in (-1, 1):
        p.box("wood_solid", (sx * ax - 0.01, sx * ax + 0.01), (-ay, ay), (h - top - apron, h - top))
    return [p.finish()]


# ---------------------------------------------------------------- toilet

def toilet(cat: dict, size: list) -> list:
    """Close-coupled floor-standing WC, front at -y, cistern at the back
    [D]: pan rim 400 mm, seat and closed lid 30 mm, cistern 170 mm deep."""
    w, d, h = size
    hy = d / 2
    china, seat = Part("toilet/china", cat), Part("toilet/seat", cat)
    cistern_d, rim = 0.17, 0.40
    bowl_back = hy - cistern_d + 0.03
    bowl_len = bowl_back + hy
    bc = (bowl_back - hy) / 2
    china.cyl("vitreous_china", (0, bc + 0.04, 0.0), (0, bc + 0.04, rim - 0.12), 0.5, scale_xy=(0.22, 0.30 * bowl_len))
    faces = china.cyl("vitreous_china", (0, bc, rim - 0.12), (0, bc, rim), 0.5, scale_xy=(0.36, bowl_len))
    cavity(china, faces, 0.03, 0.10)
    seat.cyl("plastic_abs", (0, bc - 0.01, rim), (0, bc - 0.01, rim + 0.03), 0.5, scale_xy=(0.37, bowl_len - 0.02))
    china.box("vitreous_china", (-w / 2, w / 2), (hy - cistern_d, hy), (rim - 0.02, h))
    return [p.finish() for p in (china, seat)]


# ---------------------------------------------------------------- washbasin

def washbasin(cat: dict, size: list) -> list:
    """Washbasin on a pedestal, front at -y, back against the wall [D]:
    basin 150 mm deep with a 120 mm bowl, pedestal 180 mm across, mixer tap
    at the back. Its layout height is the rim (heightPart)."""
    w, d, h = size
    hx, hy = w / 2, d / 2
    basin, pedestal, tap = Part("washbasin/basin", cat), Part("washbasin/pedestal", cat), Part("washbasin/tap", cat)
    cavity(basin, basin.box("vitreous_china", (-hx, hx), (-hy, hy), (h - 0.15, h)), 0.05, 0.12)
    pedestal.cyl("vitreous_china", (0, hy - 0.12, 0.0), (0, hy - 0.12, h - 0.15), 0.09)
    ty = hy - 0.03
    tap.cyl("chrome", (0, ty, h), (0, ty, h + 0.12), 0.02, seg=16)
    tap.cyl("chrome", (0, ty, h + 0.10), (0, ty - 0.10, h + 0.10), 0.012, seg=12)
    return [p.finish() for p in (basin, pedestal, tap)]


# ---------------------------------------------------------------- floor lamp

def floor_lamp(cat: dict, size: list) -> list:
    """Disc base, pole and an open drum shade [D]: shade 300 mm tall,
    bottom diameter the footprint, top 2/3 of it, 2 mm fabric."""
    w, _, h = size
    r = w / 2
    metal, shade = Part("floor_lamp/metal", cat), Part("floor_lamp/shade", cat)
    metal.cyl("steel_black", (0, 0, 0), (0, 0, 0.03), 0.93 * r, seg=32)
    metal.cyl("steel_black", (0, 0, 0.03), (0, 0, h - 0.27), 0.0125, seg=12)
    z0, z1, t = h - 0.30, h, 0.002
    shade.frustum("lampshade_textile", (0, 0, z0), (0, 0, z1), r, 2 * r / 3, seg=32, caps=False)
    inner = shade.frustum("lampshade_textile", (0, 0, z0), (0, 0, z1), r - t, 2 * r / 3 - t, seg=32, caps=False)
    bmesh.ops.reverse_faces(shade.bm, faces=inner)
    return [metal.finish(), shade.finish()]


# ---------------------------------------------------------------- robot dock

def robot_dock(cat: dict, spec_path: str) -> list:
    """The charging dock from its one definition, vigil-hw `charge` (the
    blocks vigil_robot_files wrote to hardware/robot/dock.json): the housing,
    the lip over the robot's bumper band, the floor plate and the two contact
    strips, each a box in the dock frame (u out from the wall face, v to the
    left looking out, z up). Front at -y, back on the wall at +y: x = v,
    y = depth / 2 - u."""
    spec = json.load(open(spec_path))
    half = spec["sizeM"][1] / 2
    shell, contacts = Part("robot_dock/shell", cat), Part("robot_dock/contacts", cat)
    for b in spec["blocks"]:
        part, mid = (contacts, "chrome") if b["strip"] else (shell, "plastic_abs")
        part.box(mid, tuple(b["v"]), (half - b["u"][1], half - b["u"][0]), tuple(b["z"]))
    return [shell.finish(), contacts.finish()]


# ---------------------------------------------------------------- walker

WALKER_MATERIAL = {"frame": "aluminium", "grip": "rubber", "wheel": "rubber"}


def walker(cat: dict, spec_path: str, size: list) -> list:
    """The walker from its one definition: the parts vigil_walker_spec wrote
    for this footprint (frame tubes, capsule grips, wheels)."""
    spec = json.load(open(spec_path))
    case = next((c for c in spec["cases"] if all(abs(a - b) < 1e-9 for a, b in zip(c["sizeM"], size))), None)
    if case is None:
        raise ValueError(f"{spec_path} has no case for {size}; add it to vigil_walker_spec's CASES")
    parts = {k: Part(f"walker/{k}", cat) for k in ("frame", "grip", "wheel")}
    for p in case["parts"]:
        part = parts[p["kind"]]
        mid = WALKER_MATERIAL[p["kind"]]
        part.cyl(mid, p["a"], p["b"], p["r"], seg=24 if p["kind"] == "wheel" else 12)
        if p["kind"] == "grip":
            part.sphere(mid, p["a"], p["r"], seg=12)
            part.sphere(mid, p["b"], p["r"], seg=12)
    return [parts[k].finish() for k in ("frame", "grip", "wheel")]


BUILDERS = {
    "care_bed": lambda cat, src, ctx: care_bed(cat, src["lyingSurfaceM"]),
    "wardrobe": lambda cat, src, ctx: wardrobe(cat, src["size"], src["doors"]),
    "table": lambda cat, src, ctx: table(cat, src["size"]),
    "toilet": lambda cat, src, ctx: toilet(cat, src["size"]),
    "washbasin": lambda cat, src, ctx: washbasin(cat, src["size"]),
    "floor_lamp": lambda cat, src, ctx: floor_lamp(cat, src["size"]),
    "robot_dock": lambda cat, src, ctx: robot_dock(cat, ctx["repo"] + "/" + src["spec"]),
    "walker": lambda cat, src, ctx: walker(cat, ctx["repo"] + "/" + src["spec"], src["size"]),
}
