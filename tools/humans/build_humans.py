"""
Build the Vigil human assets in Blender (run through tools/humans/build_humans.sh).

  blender --background --python tools/humans/build_humans.py -- \
      --out assets/humans --data <mpfb user data dir> [--only NAME] [--no-previews] [--inspect]

Per character (tools/humans/characters.py):
  1. MPFB builds the human: macro phenotype, CC0 skin, eyes, brows, lashes,
     hair, clothes (MPFB fits each garment and hides the body under it),
     the "game_engine" rig with MPFB's own skin weights.
  2. Shape keys are baked, the figure is scaled to its target height.
  3. Every material is rebuilt as a plain Principled BSDF from the asset's
     own textures (tools/humans/materials.py).
  4. One clip per simulator state (tools/humans/poses.py) is keyed and
     stashed on its own NLA track, so the glTF exporter writes each clip.
  5. LOD0 and LOD1 (Decimate after rigging; weights interpolate) are
     exported as .glb with WebP textures; previews are rendered in Cycles.
Outputs: <name>.glb, <name>_lod1.glb, skeleton.json, manifest.json,
LICENSES.md, previews/<name>_<clip>.png.
"""
import argparse
import importlib
import json
import os
import re
import sys

import bpy
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import characters as C  # noqa: E402
import lod_budget as B  # noqa: E402
import materials as M  # noqa: E402
import poses as P  # noqa: E402
import posing as G  # noqa: E402
import previews as V  # noqa: E402

MPFB = "bl_ext.user_default.mpfb"
PREVIEW_CLIPS = {
    "resident": [("Standing", 1), ("SittingOnBedEdge", 1), ("WalkingWithAid", 12), ("LyingLeft", 1)],
    "staff": [("StandingUpright", 1), ("WalkingBrisk", 8), ("KneelToHelp", 1)],
}
# Sim joint -> (bone, "head" | "tail" | "mid"): web/src/scene/people/mannequin/skeleton.ts JOINTS.
JOINT_MAP = {
    "pelvis": ("pelvis", "head"), "spine": ("spine_02", "head"), "chest": ("spine_03", "head"),
    "neck": ("neck_01", "head"), "head": ("head", "mid"),
    "shoulderL": ("upperarm_l", "head"), "elbowL": ("lowerarm_l", "head"), "wristL": ("hand_l", "head"),
    "shoulderR": ("upperarm_r", "head"), "elbowR": ("lowerarm_r", "head"), "wristR": ("hand_r", "head"),
    "hipL": ("thigh_l", "head"), "kneeL": ("calf_l", "head"), "ankleL": ("foot_l", "head"), "toeL": ("ball_l", "tail"),
    "hipR": ("thigh_r", "head"), "kneeR": ("calf_r", "head"), "ankleR": ("foot_r", "head"), "toeR": ("ball_r", "tail"),
}


def parse_args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--data", required=True, help="MPFB user data dir (asset licences are read from it)")
    ap.add_argument("--only", default="")
    ap.add_argument("--no-previews", action="store_true")
    ap.add_argument("--inspect", action="store_true", help="build, print the scene, stop")
    ap.add_argument("--samples", type=int, default=96)
    ap.add_argument("--review", action="store_true", help="also render every clip (32 samples) to previews/review/")
    ap.add_argument("--far", action="store_true", help="also render LOD1 and LOD2 at overview distance")
    return ap.parse_args(argv)


def hs():
    if MPFB not in sys.modules:
        bpy.ops.preferences.addon_enable(module=MPFB)
    return importlib.import_module(MPFB + ".services.humanservice").HumanService


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    hs()


# ---------------------------------------------------------------- building

def build_human(name, spec):
    info = {
        "name": name, "phenotype": spec["phenotype"], "rig": "game_engine",
        "eyes": spec["eyes"], "eyebrows": spec["eyebrows"][0], "eyelashes": spec["eyelashes"],
        "tongue": "", "teeth": "", "hair": spec["hair"][0], "proxy": "", "targets": [],
        "clothes": [c[0] for c in spec["clothes"]], "skin_mhmat": spec["skin"],
        "skin_material_type": "MAKESKIN", "eyes_material_type": "MAKESKIN", "clothes_material_type": "MAKESKIN",
        "skin_material_settings": {}, "eyes_material_settings": {}, "expressions": [], "alternative_materials": {},
    }
    settings = hs().get_default_deserialization_settings()
    settings["subdiv_levels"] = 0
    return hs().deserialize_from_dict(info, settings)


def tri_count(obj):
    deps = bpy.context.evaluated_depsgraph_get()
    ev = obj.evaluated_get(deps)
    me = ev.to_mesh()
    me.calc_loop_triangles()
    n = len(me.loop_triangles)
    ev.to_mesh_clear()
    return n


def inspect(name):
    print(f"== {name}")
    for o in bpy.data.objects:
        line = f"  {o.type:9s} {o.name:40s}"
        if o.type == "MESH":
            line += f" tris={tri_count(o):6d} mods={[m.type for m in o.modifiers]}"
        if o.type == "ARMATURE":
            line += f" bones={len(o.data.bones)}"
        print(line)


def bake_shape_keys(meshes):
    for o in meshes:
        if not o.data.shape_keys:
            continue
        o.shape_key_add(name="baked", from_mix=True)
        co = np.empty(len(o.data.vertices) * 3, dtype=np.float32)
        o.data.shape_keys.key_blocks["baked"].data.foreach_get("co", co)
        o.shape_key_clear()
        o.data.vertices.foreach_set("co", co)
        o.data.update()


def figure_height(meshes):
    v = G.world_vertices(meshes)
    return float(v[:, 2].max() - v[:, 2].min())


def scale_to_height(rig, meshes, height_m):
    k = height_m / figure_height(meshes)
    rig.scale = (k, k, k)
    G.update()
    bpy.ops.object.select_all(action="DESELECT")
    for o in [rig] + meshes:
        o.select_set(True)
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    G.update()
    return figure_height(meshes)


def classify(obj, spec):
    n = obj.name.lower()
    hair = os.path.splitext(spec["hair"][0])[0].lower()
    if n.endswith(".body"):
        return "skin", None, 0
    if "eyebrow" in n:
        return "brows", spec["eyebrows"][1], 0
    if "eyelash" in n:
        return "lashes", None, 0
    if "low-poly" in n or "high-poly" in n:
        return "eyes", None, 0
    if hair in n:
        return "hair", spec["hair"][1], 0
    for asset, dye, surface, layer in spec["clothes"]:
        if os.path.splitext(asset)[0].lower() in n:
            return surface, dye, layer
    raise RuntimeError(f"unclassified object {obj.name}")


# Garments sit off the skin before skinning, so posed limbs (arms in from the
# rest A-pose) do not push skin through sleeves and armholes, and an outer
# layer stays outside the one beneath it (a jumper over a trouser waistband) [D].
CLOTH_INFLATE_M = {0: 0.003, 1: 0.009}


def finish_meshes(meshes, spec):
    kinds = {}
    for o in meshes:
        kind, dye, layer = classify(o, spec)
        kinds[o.name] = kind
        for p in o.data.polygons:
            p.use_smooth = True
        if kind == "cotton":
            mod = o.modifiers.new("Inflate", "DISPLACE")
            mod.direction = "NORMAL"
            mod.mid_level = 0.0
            mod.strength = CLOTH_INFLATE_M[layer]
            o.modifiers.move(len(o.modifiers) - 1, 0)
        px = {"skin": C.TEXTURE_PX["skin"], "hair": C.TEXTURE_PX["hair"], "eyes": 256,
              "brows": C.TEXTURE_PX["small"], "lashes": C.TEXTURE_PX["small"]}.get(kind, C.TEXTURE_PX["cloth"])
        rough = C.ROUGHNESS.get(kind, C.ROUGHNESS.get("cotton"))
        M.rebuild(o, "cloth" if kind in ("cotton", "felt", "leather") else kind, dye, rough, px)
    return kinds


# Inner garment covered by an outer one is pulled this far in, so its thick
# parts (a waistband, a drawstring) never show through the outer layer [D].
TUCK_M = 0.010
TUCK_RAMP_M = 0.03
TORSO_HALF_WIDTH_M = 0.24


def world_coords(o):
    co = np.empty(len(o.data.vertices) * 3, dtype=np.float64)
    o.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    mw = np.array(o.matrix_world)
    return co @ mw[:3, :3].T + mw[:3, 3]


def tuck_layers(meshes, spec):
    """Tuck each inner (layer 0) cotton garment under each outer (layer 1) one,
    over the band of torso height the outer garment covers, in the rest pose."""
    layer_of = {}
    for o in meshes:
        kind, _dye, layer = classify(o, spec)
        if kind == "cotton":
            layer_of[o.name] = layer
    inner = [o for o in meshes if layer_of.get(o.name) == 0]
    outer = [o for o in meshes if layer_of.get(o.name) == 1]
    for out_obj in outer:
        oc = world_coords(out_obj)
        torso = oc[np.abs(oc[:, 0]) < TORSO_HALF_WIDTH_M]
        if len(torso) == 0:
            continue
        lo, hi = float(torso[:, 2].min()), float(torso[:, 2].max())
        for in_obj in inner:
            ic = world_coords(in_obj)
            z = ic[:, 2]
            # 1 well inside the covered band, ramping to 0 at its edges.
            w = np.clip(np.minimum(z - lo, hi - z) / TUCK_RAMP_M, 0.0, 1.0)
            w[np.abs(ic[:, 0]) > TORSO_HALF_WIDTH_M + 0.06] = 0.0
            if not (w > 0).any():
                continue
            g = in_obj.vertex_groups.get("tucked") or in_obj.vertex_groups.new(name="tucked")
            for i in np.nonzero(w > 0)[0]:
                g.add([int(i)], float(w[i]), "REPLACE")
            mod = in_obj.modifiers.get("Tuck") or in_obj.modifiers.new("Tuck", "DISPLACE")
            mod.direction = "NORMAL"
            mod.mid_level = 0.0
            mod.strength = -TUCK_M
            mod.vertex_group = "tucked"
            in_obj.modifiers.move(len(in_obj.modifiers) - 1, 1)
            print(f"tuck: {in_obj.name} under {out_obj.name} over z {lo:.2f}-{hi:.2f} m "
                  f"({int((w > 0).sum())} vertices)")


# ---------------------------------------------------------------- LODs, export

KEEP = ("eyes", "brows", "lashes", "hair")


def set_lod(meshes, kinds, lod):
    """Configure the figure for one LOD; returns (decimate ratio, triangles, meshes included).

    Meshes dropped for the LOD (characters.LOD_DROP) are hidden from render
    and left out of the export. The large meshes (body, clothes), or every
    mesh for LOD_DECIMATE_ALL, are collapse-decimated after the armature in
    the stack, so skin weights interpolate onto the kept vertices; the far
    LOD decimates symmetrically about the body's left-right axis.
    """
    budget = C.LOD_TRIANGLES[lod]
    drop = C.LOD_DROP.get(lod, ())
    keep_full = () if lod in C.LOD_DECIMATE_ALL else KEEP
    for o in meshes:
        for m in [m for m in o.modifiers if m.name.startswith("LOD")]:
            o.modifiers.remove(m)
        o.hide_render = kinds[o.name] in drop
        # A coarse garment shell caves in over convex parts (shoulders, knees): in the
        # far LOD garments sit a little further off the skin, invisible at that distance.
        if lod in C.LOD_DECIMATE_ALL and kinds[o.name] == "cotton":
            puff = o.modifiers.new("LOD inflate", "DISPLACE")
            puff.direction = "NORMAL"
            puff.mid_level = 0.0
            puff.strength = C.LOD_EXTRA_INFLATE_M
    included = [o for o in meshes if kinds[o.name] not in drop]
    counts = {o.name: tri_count(o) for o in included}
    small = sum(counts[o.name] for o in included if kinds[o.name] in keep_full)
    decimated = [o for o in included if kinds[o.name] not in keep_full]
    # Aim a little under the budget (collapse lands near, not exactly on, its ratio);
    # the far LOD gets more room because hair cards and eyes are decimated too.
    margin = 0.95 if lod in C.LOD_DECIMATE_ALL else 0.97
    floors = C.LOD_FLOOR_TRIS.get(lod, {})
    ratios = B.share_budget({o.name: counts[o.name] for o in decimated},
                            {o.name: floors.get(kinds[o.name], 0) for o in decimated},
                            budget * margin - small)
    for o in decimated:
        if ratios[o.name] >= 0.999:
            continue
        mod = o.modifiers.new("LOD", "DECIMATE")
        mod.decimate_type = "COLLAPSE"
        mod.ratio = ratios[o.name]
        mod.use_collapse_triangulate = True
        if lod in C.LOD_DECIMATE_ALL:
            mod.use_symmetry = True
            mod.symmetry_axis = "X"
    G.update()
    body = next((o.name for o in decimated if kinds[o.name] == "skin"), None)
    ratio = ratios.get(body, 1.0) if body else 1.0
    return ratio, sum(tri_count(o) for o in included), included


def export_glb(path, rig, objects):
    """Export the rig, the given meshes and every clip (NLA tracks) as .glb."""
    bpy.ops.object.select_all(action="DESELECT")
    for o in [rig] + list(objects):
        o.select_set(True)
    # Clips are keyed at P.FPS (poses.py); export at that rate, so a clip's
    # seconds are the authored ones (Blender's default scene rate is 24 fps),
    # and start every clip at 0 s, so a loop has no hold before its first key.
    scene = bpy.context.scene
    scene.render.fps = P.FPS
    scene.render.fps_base = 1.0
    bpy.ops.export_scene.gltf(
        export_anim_slide_to_zero=True,
        filepath=path, export_format="GLB", use_selection=True, export_apply=True,
        export_yup=True, export_texcoords=True, export_normals=True, export_tangents=False,
        export_skins=True, export_morph=False, export_animations=True,
        export_animation_mode="NLA_TRACKS", export_force_sampling=True, export_frame_step=1,
        export_optimize_animation_size=True, export_def_bones=True,
        export_image_format="WEBP", export_image_quality=82, export_cameras=False, export_lights=False,
    )


# ---------------------------------------------------------------- metadata

def gltf_vec(v):
    """Blender (x, y, z), Z-up, facing -Y  ->  glTF (x, z, -y), Y-up, facing +Z."""
    return [round(float(v.x), 5), round(float(v.z), 5), round(float(-v.y), 5)]


def skeleton_json(rig):
    bones = []
    for b in rig.data.bones:
        bones.append({"name": b.name, "parent": b.parent.name if b.parent else None,
                      "head": gltf_vec(b.head_local), "tail": gltf_vec(b.tail_local)})
    clips = P.clips()
    return {
        "rig": "MPFB game_engine (53 bones), shared by every character",
        "units": "metres", "up": "+Y (glTF)", "facing": "+Z (glTF); the simulator's forward is +x in its person frame",
        "origin": "pelvis projected on the support surface",
        "bones": bones,
        "simJoints": {j: {"bone": b, "at": at} for j, (b, at) in JOINT_MAP.items()},
        "clips": {n: {"frames": c["frames"], "loop": c["loop"], "fps": P.FPS, "support": c["reference"]}
                  for n, c in clips.items()},
        "aliases": P.ALIASES,
        "supportReference": {
            "min": "lowest point of the figure on y = 0: floor (standing, walking, on the floor) or mattress (lying)",
            "seat": "buttocks on y = 0: chair seat or bed edge; feet hang to the floor below",
        },
    }


ASSET_HEADER = re.compile(r"^#\s*(author|license|licence|name)\s*:?\s+(.+)$", re.I)


def pack_index(data_dir):
    """Asset stem -> its MakeHuman asset-pack metadata (author, license, source), from packs/*.json."""
    idx = {}
    packs = os.path.join(data_dir, "packs")
    for f in sorted(os.listdir(packs)) if os.path.isdir(packs) else []:
        if f.endswith(".json"):
            for stem, meta in json.load(open(os.path.join(packs, f))).items():
                idx[stem] = dict(meta, pack=f[:-5])
    return idx


def asset_licence(data_dir, filename, index=None):
    """Licence of one asset: the asset pack's metadata, else the asset file's own header."""
    meta = (index or {}).get(os.path.splitext(filename)[0])
    if meta:
        return {"author": meta.get("author", "-"), "license": meta.get("license", "-"),
                "source": meta.get("source", "-"), "pack": meta.get("pack", "-")}
    for root, _dirs, files in os.walk(data_dir):
        if filename in files:
            path = os.path.join(root, filename)
            meta, cc0 = {}, False
            with open(path, encoding="utf-8", errors="replace") as fh:
                for line in fh.readlines()[:40]:
                    m = ASSET_HEADER.match(line.strip())
                    if m:
                        meta.setdefault(m.group(1).lower().replace("licence", "license"), m.group(2).strip())
                    if "released as CC0" in line:
                        cc0 = True
            if cc0 and "license" not in meta:
                meta["license"] = "CC0 (explicitly released as CC0 in September 2020, per the asset header)"
            meta["path"] = os.path.relpath(path, data_dir)
            return meta
    return {"path": None, "license": "NOT FOUND"}


def licences_md(data_dir, used):
    lines = [
        "# Licences of the Vigil human assets", "",
        "Generated by tools/humans/build_humans.py from the asset headers.", "",
        "Tooling (not part of the outputs): MPFB 2.0.18 (GPL-3.0), Blender (GPL-2.0-or-later). "
        "MakeHuman/MPFB state that models made with them are not covered by the GPL; the base mesh, "
        "targets and assets below are CC0.", "",
        "Sources: https://extensions.blender.org (MPFB), "
        "https://files.makehumancommunity.org/asset_packs/<pack>/<pack>_cc0.zip (makehuman_system_assets, "
        "hair01, dress01, pants01, shirts01); checksums in tools/humans/SHA256SUMS.", "",
        "Per-asset licences are the asset packs' own metadata (packs/<pack>.json in the MPFB data dir).", "",
        "| asset | used by | author | licence | pack | source |", "|---|---|---|---|---|---|",
    ]
    index = pack_index(data_dir)
    for filename in sorted(used):
        meta = asset_licence(data_dir, filename, index)
        lines.append(f"| {filename} | {', '.join(sorted(used[filename]))} | {meta.get('author', '-')} | "
                     f"{meta.get('license', 'NOT FOUND')} | {meta.get('pack', '-')} | {meta.get('source', meta.get('path', '-'))} |")
    lines += ["", "MakeHuman base mesh, macro targets and the game_engine rig with its weights: CC0, "
              "shipped with MPFB (makehumancommunity.org)."]
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- main

def write_manifest(path, manifest):
    """Written after every character (atomically), so a build stopped part way
    keeps the characters it finished; `--only` the rest merges into it."""
    manifest["budgets"] = {"triangles": C.LOD_TRIANGLES, "maxGlbBytes": C.MAX_GLB_BYTES,
                           "skinFloorTriangles": C.LOD_SKIN_FLOOR_TRIS}
    manifest["requiredClips"] = P.REQUIRED
    manifest["requiredLods"] = list(C.LOD_TRIANGLES)
    manifest["lodUse"] = {"lod0": "close-ups (twin, resident page)", "lod1": "room views",
                          "lod2": "care-home overviews (no brows or lashes, 256 px textures)"}
    with open(path + ".tmp", "w") as fh:
        json.dump(manifest, fh, indent=1)
    os.replace(path + ".tmp", path)


def main():
    args = parse_args()
    out = os.path.abspath(args.out)
    os.makedirs(os.path.join(out, "previews"), exist_ok=True)
    names = [n for n in C.CHARACTERS if not args.only or n in args.only.split(",")]
    manifest_path = os.path.join(out, "manifest.json")
    manifest = json.load(open(manifest_path)) if os.path.exists(manifest_path) else {"characters": {}}

    clips = P.clips()
    for name in names:
        spec = C.CHARACTERS[name]
        reset_scene()
        basemesh = build_human(name, spec)
        if args.inspect:
            inspect(name)
            G.palm_signs(basemesh.parent, basemesh, report=True)
            continue
        rig = basemesh.parent
        meshes = [o for o in bpy.data.objects if o.type == "MESH"]
        bake_shape_keys(meshes)
        height = scale_to_height(rig, meshes, spec["height_m"])
        kinds = finish_meshes(meshes, spec)
        tuck_layers(meshes, spec)


        signs = G.palm_signs(rig, basemesh)
        baked = {n: G.bake_clip(rig, meshes, n, c, signs) for n, c in clips.items()}
        acts = {n: a for n, (a, _s) in baked.items()}
        strides = {}
        for n, (_a, s) in baked.items():
            if clips[n]["loop"]:
                cycle = clips[n]["frames"] / P.FPS
                strides[n] = {"strideM": round(s, 3), "cycleS": round(cycle, 3), "speedMps": round(s / cycle, 3)}
        files = {}
        for lod in C.LOD_TRIANGLES:
            ratio, tris, included = set_lod(meshes, kinds, lod)
            path = os.path.join(out, f"{name}.glb" if lod == "lod0" else f"{name}_{lod}.glb")
            for t in rig.animation_data.nla_tracks:
                t.mute = False
            rig.animation_data.action = None
            undo = M.swap_textures(included, C.LOD_TEXTURE_PX[lod]) if lod in C.LOD_TEXTURE_PX else []
            export_glb(path, rig, included)
            M.restore_textures(undo)
            files[lod] = {"file": os.path.basename(path), "triangles": tris, "decimate": round(ratio, 3),
                          "bytes": os.path.getsize(path), "meshes": len(included)}
            print(f"{name} {lod}: {tris} tris (decimate {ratio:.2f}), {os.path.getsize(path)} bytes")
        manifest["characters"][name] = {
            "label": spec["label"], "role": spec["role"], "ageYears": spec["age_years"],
            "heightM": round(height, 3), "files": files, "clips": sorted(clips), "aliases": P.ALIASES,
            "gait": strides,
            "previews": [],  # nirAlbedo: tools/humans/surfaces.py
        }
        if not args.no_previews:
            set_lod(meshes, kinds, "lod0")
            cam = V.studio(args.samples)
            for clip, frame in PREVIEW_CLIPS[spec["role"]]:
                V.set_stage(clips[clip]["reference"])
                G.show_clip(rig, acts[clip], frame)
                V.frame_camera(cam, G.world_vertices(meshes))
                rel = f"previews/{name}_{clip}.png"
                V.render(os.path.join(out, rel))
                manifest["characters"][name]["previews"].append(rel)
            if args.review:
                bpy.context.scene.cycles.samples = 32
                os.makedirs(os.path.join(out, "previews", "review"), exist_ok=True)
                for clip, spec_c in clips.items():
                    V.set_stage(spec_c["reference"])
                    G.show_clip(rig, acts[clip], max(1, spec_c["frames"] // 3))
                    V.frame_camera(cam, G.world_vertices(meshes))
                    V.render(os.path.join(out, "previews", "review", f"{name}_{clip}.png"))
                bpy.context.scene.cycles.samples = args.samples
            if args.far:
                # Overview distance: the same pose and camera for LOD1 and LOD2.
                clip = PREVIEW_CLIPS[spec["role"]][0][0]
                V.set_stage("min")
                for lod in ("lod1", "lod2"):
                    _r, _t, included = set_lod(meshes, kinds, lod)
                    undo = M.swap_textures(included, C.LOD_TEXTURE_PX[lod]) if lod in C.LOD_TEXTURE_PX else []
                    G.show_clip(rig, acts[clip], 1)
                    V.far_camera(cam)
                    rel = f"previews/{name}_far_{lod}.png"
                    V.render(os.path.join(out, rel), size=(640, 640))
                    M.restore_textures(undo)
                    manifest["characters"][name]["previews"].append(rel)
                set_lod(meshes, kinds, "lod0")
        # skeleton.json is the shared rig at one reference size: written from the
        # reference character only, so it does not depend on which ran last.
        if name == C.SKELETON_REFERENCE:
            with open(os.path.join(out, "skeleton.json"), "w") as fh:
                json.dump(skeleton_json(rig), fh, indent=1)
        if not args.inspect:
            write_manifest(manifest_path, manifest)
    if args.inspect:
        return
    every = {}
    for cname, s in C.CHARACTERS.items():
        for f in [s["skin"], s["eyes"], s["eyebrows"][0], s["eyelashes"], s["hair"][0]] + [c[0] for c in s["clothes"]]:
            every.setdefault(f, set()).add(cname)
    with open(os.path.join(out, "LICENSES.md"), "w") as fh:
        fh.write(licences_md(args.data, every))


if __name__ == "__main__":
    main()
