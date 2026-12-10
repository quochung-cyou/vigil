"""
Cycles preview renders of the built characters: a neutral studio (soft key,
fill and rim light, a seamless floor), camera framing the posed figure.
"""
import math

import bpy
from mathutils import Vector

# Seat height of the preview bench (a typical chair seat / low bed edge) [D].
SEAT_HEIGHT_M = 0.46


def studio(samples=96):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_denoising = True
    scene.render.resolution_x = 720
    scene.render.resolution_y = 1000
    scene.render.film_transparent = False
    scene.view_settings.view_transform = "AgX"
    scene.view_settings.look = "AgX - Medium High Contrast"
    world = bpy.data.worlds.new("studio") if not scene.world else scene.world
    scene.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes.get("Background")
    bg.inputs["Color"].default_value = (0.045, 0.047, 0.05, 1.0)
    bg.inputs["Strength"].default_value = 1.0

    bpy.ops.mesh.primitive_plane_add(size=12, location=(0, 0, 0))
    floor = bpy.context.active_object
    floor.name = "preview_floor"
    fm = bpy.data.materials.new("preview_floor")
    fm.use_nodes = True
    p = fm.node_tree.nodes["Principled BSDF"]
    p.inputs["Base Color"].default_value = (0.28, 0.27, 0.26, 1.0)
    p.inputs["Roughness"].default_value = 0.8
    floor.data.materials.append(fm)

    def area(name, loc, energy, size, color=(1, 1, 1)):
        bpy.ops.object.light_add(type="AREA", location=loc)
        lt = bpy.context.active_object
        lt.name = name
        lt.data.energy = energy
        lt.data.size = size
        lt.data.color = color
        d = Vector((0, 0, 1.0)) - Vector(loc)
        lt.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
        return lt

    area("key", (-2.2, -2.6, 3.0), 320, 2.2, (1.0, 0.96, 0.9))
    area("fill", (2.6, -2.0, 1.6), 90, 3.0, (0.9, 0.95, 1.0))
    area("rim", (0.8, 2.8, 2.6), 220, 1.6)

    # A seat for the "seat" clips: its top on z = 0, the floor lowered beneath it.
    bpy.ops.mesh.primitive_cube_add(size=1.0)
    seat = bpy.context.active_object
    seat.name = "preview_seat"
    seat.scale = (0.9, 0.6, SEAT_HEIGHT_M)
    seat.location = (0.0, 0.18, -SEAT_HEIGHT_M / 2)
    sm = bpy.data.materials.new("preview_seat")
    sm.use_nodes = True
    sp = sm.node_tree.nodes["Principled BSDF"]
    sp.inputs["Base Color"].default_value = (0.20, 0.21, 0.24, 1.0)
    sp.inputs["Roughness"].default_value = 0.9
    seat.data.materials.append(sm)
    bpy.ops.object.camera_add()
    cam = bpy.context.active_object
    cam.name = "preview_cam"
    cam.data.lens = 50
    scene.camera = cam
    return cam


def set_stage(reference):
    """Floor on z = 0, or for seated clips a seat whose top is z = 0 with the floor below it."""
    seated = reference == "seat"
    bpy.data.objects["preview_floor"].location.z = -SEAT_HEIGHT_M if seated else 0.0
    seat = bpy.data.objects["preview_seat"]
    seat.hide_render = not seated
    seat.hide_viewport = not seated


def frame_camera(cam, verts, azimuth_deg=-28.0, elevation_deg=8.0):
    """Aim the camera at the figure's bounding box, at a fixed bearing."""
    lo = verts.min(axis=0)
    hi = verts.max(axis=0)
    center = Vector(((lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2))
    extent = max(hi[2] - lo[2], (hi[0] - lo[0]) * 1.3, (hi[1] - lo[1]) * 1.3, 0.6)
    fov = 2 * math.atan(36 / 2 / cam.data.lens) * (1000 / 720)
    dist = extent * 0.62 / math.tan(fov / 2) + 0.4
    az = math.radians(azimuth_deg - 90)
    el = math.radians(elevation_deg)
    cam.location = center + Vector((math.cos(az) * math.cos(el), math.sin(az) * math.cos(el), math.sin(el))) * dist
    cam.rotation_euler = (center - cam.location).to_track_quat("-Z", "Y").to_euler()


def far_camera(cam, distance_m=9.0, elevation_deg=45.0, azimuth_deg=-28.0):
    """Overview view: looking down at the figure from `distance_m`, as the care-home
    overview does (a 1.6 m person spans ~150 px of a 640 px frame here)."""
    center = Vector((0.0, 0.0, 0.8))
    az = math.radians(azimuth_deg - 90)
    el = math.radians(elevation_deg)
    cam.location = center + Vector((math.cos(az) * math.cos(el), math.sin(az) * math.cos(el), math.sin(el))) * distance_m
    cam.rotation_euler = (center - cam.location).to_track_quat("-Z", "Y").to_euler()


def render(path, size=None):
    scene = bpy.context.scene
    keep = (scene.render.resolution_x, scene.render.resolution_y)
    if size:
        scene.render.resolution_x, scene.render.resolution_y = size
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    scene.render.resolution_x, scene.render.resolution_y = keep
