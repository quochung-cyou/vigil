"""
Rebuild MPFB's MakeSkin materials as plain glTF-friendly Principled BSDF
materials from each asset's own textures.

  base colour  the asset's diffuse texture (MakeSkin feeds it to a Mix node),
               recoloured on its linear luminance when a dye is given, so
               weave, folds and strand detail stay and only the colour changes
  alpha        the diffuse alpha, clipped at 0.5 (Math ROUND, which the glTF
               exporter writes as alphaMode MASK) for hair, brows, lashes
  normal       the asset's normal map when it has one
  roughness    per surface kind (characters.ROUGHNESS) [D]
"""
import os

import bpy
import numpy as np

LUMA = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def srgb_to_linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def linear_to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1 / 2.4) - 0.055)


def source_images(mat):
    """(base, normal) image of an MPFB material, from where its image nodes are linked."""
    base = normal = None
    if not mat or not mat.node_tree:
        return None, None
    for n in mat.node_tree.nodes:
        if n.type != "TEX_IMAGE" or not n.image:
            continue
        targets = {(l.to_node.type, l.to_socket.name) for l in n.outputs[0].links}
        name = os.path.basename(n.image.filepath).lower()
        if ("NORMAL_MAP", "Color") in targets or "norm" in name:
            normal = normal or n.image
        elif ("MIX_RGB", "Color2") in targets or ("BSDF_PRINCIPLED", "Base Color") in targets:
            base = base or n.image
    return base, normal


def processed_image(src, name, px, dye=None, normal=False, contrast=0.65):
    """New image (no file path, so exporters use these pixels) from `src`:
    downscaled to longest side `px`, optionally dyed on luminance
    (shade = 1 - contrast + contrast * luminance / mean luminance)."""
    work = src.copy()
    w, h = work.size
    k = px / max(w, h)
    if k < 1.0:
        work.scale(max(1, int(round(w * k))), max(1, int(round(h * k))))
    w, h = work.size
    a = np.empty(w * h * 4, dtype=np.float32)
    work.pixels.foreach_get(a)
    bpy.data.images.remove(work)
    a = a.reshape(h, w, 4)
    if dye is not None:
        lin = srgb_to_linear(a[..., :3])
        lum = lin @ LUMA
        mask = a[..., 3] > 0.5
        mean = float(lum[mask].mean()) if mask.any() else float(lum.mean())
        shade = np.clip(1.0 - contrast + contrast * lum / max(mean, 1e-4), 0.0, 2.2)
        out = np.asarray(dye, dtype=np.float32)[None, None, :] * shade[..., None]
        a[..., :3] = linear_to_srgb(out)
    img = bpy.data.images.new(name, w, h, alpha=True)
    img.colorspace_settings.name = "Non-Color" if normal else "sRGB"
    img.pixels.foreach_set(a.ravel())
    img.pack()
    return img


def build_material(name, base_img, normal_img, roughness, alpha_clip, double_sided):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = base_img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    if alpha_clip:
        rnd = nt.nodes.new("ShaderNodeMath")
        rnd.operation = "ROUND"
        nt.links.new(tex.outputs["Alpha"], rnd.inputs[0])
        nt.links.new(rnd.outputs[0], bsdf.inputs["Alpha"])
        if hasattr(mat, "surface_render_method"):
            mat.surface_render_method = "DITHERED"
    if normal_img is not None:
        ntex = nt.nodes.new("ShaderNodeTexImage")
        ntex.image = normal_img
        nmap = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(ntex.outputs["Color"], nmap.inputs["Color"])
        nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    mat.use_backface_culling = not double_sided
    return mat


def rebuild(obj, kind, dye, roughness, px, normal_px=512):
    """Replace every material slot of `obj` with its rebuilt material."""
    alpha = kind in ("hair", "brows", "lashes")
    for i, slot in enumerate(obj.material_slots):
        base, normal = source_images(slot.material)
        if base is None:
            raise RuntimeError(f"{obj.name}: no base colour texture in {slot.material.name if slot.material else '-'}")
        stem = f"{obj.name}.{i}"
        # Hair strands need more of the texture's light/dark variation than cloth.
        b = processed_image(base, f"{stem}.base", px, dye=dye, contrast=0.9 if kind in ("hair", "brows") else 0.65)
        n = processed_image(normal, f"{stem}.normal", normal_px, normal=True) if normal is not None and kind in ("cloth", "hair") else None
        # Cloth is double-sided too: skirt hems, sleeves and collars show their inside.
        slot.material = build_material(f"{stem}.mat", b, n, roughness, alpha, double_sided=alpha or kind == "cloth")


def swap_textures(objs, px):
    """Point every image node of these objects' materials at a copy no larger than
    `px` (longest side); returns the undo list for restore_textures. Used for the
    far LOD's export: same materials, small textures."""
    undo, cache = [], {}
    for o in objs:
        for slot in o.material_slots:
            m = slot.material
            if not m or not m.node_tree:
                continue
            for n in m.node_tree.nodes:
                if n.type != "TEX_IMAGE" or not n.image or max(n.image.size) <= px:
                    continue
                src = n.image
                if src.name not in cache:
                    cache[src.name] = processed_image(src, f"{src.name}.{px}", px,
                                                      normal=src.colorspace_settings.name == "Non-Color")
                undo.append((n, src))
                n.image = cache[src.name]
    return undo


def restore_textures(undo):
    for node, image in undo:
        node.image = image
