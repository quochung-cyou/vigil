"""Preview renders of the built scene assets, one PNG each, to look at them.

Run inside Blender on the build output of build_assets.py (plain GLBs; the
packed files hold the same geometry):

    blender -b --factory-startup --python-exit-code 1 -P tools/scene/previews.py -- \
        --build ~/.cache/vigil-scene/build --out ~/.cache/vigil-scene/previews [--only id,id]

Workbench engine, textures shown, studio light; the camera looks at the
asset's front (canonical -y) from the front left, slightly above, framing
its bounding box, with a 1 m grid on the floor for scale.
"""

from __future__ import annotations

import argparse
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector


def preview(glb: Path, png: Path) -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(glb))
    objs = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    pts = [o.matrix_world @ v.co for o in objs for v in o.data.vertices]
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    centre, size = (lo + hi) / 2, hi - lo
    bpy.ops.mesh.primitive_grid_add(x_subdivisions=8, y_subdivisions=8, size=4.0, location=(centre.x, centre.y, 0.0))
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    shading = scene.display.shading
    shading.light = "STUDIO"
    shading.color_type = "TEXTURE"
    shading.show_cavity = True
    shading.show_object_outline = True
    scene.render.resolution_x = scene.render.resolution_y = 640
    cam_data = bpy.data.cameras.new("cam")
    cam = bpy.data.objects.new("cam", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam
    az, el = math.radians(-35.0), math.radians(20.0)
    d = Vector((math.sin(az) * math.cos(el), -math.cos(az) * math.cos(el), math.sin(el)))
    r = max(size.length, 0.3)
    cam.location = centre + d * (1.6 * r / math.tan(cam_data.angle / 2) / 2 + r)
    cam.rotation_euler = (-d).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = str(png)
    bpy.ops.render.render(write_still=True)


def main() -> int:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--build", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args(argv)
    only = {s for s in a.only.split(",") if s}
    a.out.mkdir(parents=True, exist_ok=True)
    for glb in sorted(a.build.glob("*.glb")):
        if only and glb.stem not in only:
            continue
        preview(glb, a.out / f"{glb.stem}.png")
        print(f"previews: {glb.stem}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
