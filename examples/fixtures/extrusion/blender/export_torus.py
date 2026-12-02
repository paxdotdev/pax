"""Rebuild assets/models/torus.glb in Blender's Python environment."""
from math import radians
from pathlib import Path
import bpy

bpy.ops.mesh.primitive_torus_add(major_segments=32, minor_segments=12,
                                 major_radius=0.73, minor_radius=0.27)
torus = bpy.context.active_object
torus.name = "Pax torus"
# Stand the torus upright in the exported Y-up scene.
torus.rotation_euler.x = radians(90)
for polygon in torus.data.polygons:
    polygon.use_smooth = True

destination = Path(__file__).resolve().parents[1] / "assets" / "models" / "torus.glb"
bpy.ops.export_scene.gltf(filepath=str(destination), export_format="GLB",
                          use_selection=True, export_yup=True, export_texcoords=False,
                          export_normals=True, export_materials="NONE")
