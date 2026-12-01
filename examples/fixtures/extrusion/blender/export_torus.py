"""Run with Blender's Python (bpy). Produces the fixture's fixed triangle buffers."""
from pathlib import Path
import struct
import bpy

bpy.ops.mesh.primitive_torus_add(major_segments=32, minor_segments=12,
                                 major_radius=0.73, minor_radius=0.27)
mesh = bpy.context.active_object.data
mesh.calc_loop_triangles()
destination = Path(__file__).resolve().parent
with (destination / "torus.vertices").open("wb") as out:
    for vertex in mesh.vertices:
        out.write(struct.pack("<6f", *vertex.co, *vertex.normal))
with (destination / "torus.indices").open("wb") as out:
    for face in mesh.loop_triangles:
        out.write(struct.pack("<3H", *face.vertices))
print(f"Blender {bpy.app.version_string}, {len(mesh.vertices)} vertices, {len(mesh.loop_triangles)} triangles")

