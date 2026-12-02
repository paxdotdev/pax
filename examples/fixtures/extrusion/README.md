# Profile studies

Explore a cylinder, a shaped column and a capped ceramic vase made from filled
Pax leaves. The lower panel compares a single Extruder with two colored leaves
with a packaged GLB that you can change while the scene is running.
Live native buttons share the same space as the meshes.

```sh
pax-cli run --path examples/fixtures/extrusion --target web
```

On macOS, use `--target macos` for Metal. To build the baked web cartridge, use
`pax-cli build --path examples/fixtures/extrusion --target web --release`.
The example enables `pax-kit/3d`. Use the GPU renderer to see the solids.
On the web, `?pax_renderer=gpu` selects it and `?pax_renderer=cpu` exercises
the surrounding native interface with the solids omitted.

## Try it

1. Drag **Profile scale**. The column's gold stripe widens and narrows with
   the wall. Choose **View front cap**, **View back cap** and **View walls**
   to follow the same linear gradient around the solid. The vase changes
   shape at its bound stops and the cylinder retains its radius.
2. With the buttons behind the solids, click through the torus, between the
   two sections, and just beside the vase neck. Each click increments the
   button counter. Click on a wall or either colored section to increment
   the solid counter.
3. Slide **Button depth** through the objects. The visible and clickable
   portions follow the intersection. **Cut near plane** slices the surfaces
   in perspective, keeping the heading, controls and panel backgrounds in
   place. **Restore near plane** returns to the projection you had selected.
4. Remove and restore the second section. Its material, occlusion and hit
   area leave and return together.
5. Click **Show Cesium box**. The box covers the same button you could click
   through the torus. **Show avocado** loads an organic mesh with a narrower
   silhouette. **Show Blender torus** restores the hole.
6. Cycle **Motion** through still, changing profile, rotating pose and
   alternating source shapes. **Hide targets** removes the three native
   receiver buttons while the controls stay available.

Both ends of every extrusion are closed. To build a hollow pot, a mesh needs
an inner wall connected to the outside by a rim and a floor. The torus has a
real through-hole in its authored triangles. The [Pax logo in relief](../extruded-logo)
forms a through-hole directly from a gradient-filled compound `Path`.

## Packaged GLB models

The lower-right study binds one `Mesh3D.source` to three files in `assets/models/`.
They all use Pax lighting. The Blender torus has a real aperture and 768 triangles.
Regenerate it from the repository root with Blender's Python module installed.

```sh
python3 examples/fixtures/extrusion/blender/export_torus.py
```

The 12-triangle Cesium box stores positions and normals interleaved in one
buffer. The 682-triangle Microsoft avocado preserves the original model geometry
and scene transform. This fixture strips its hand-painted texture and other
unused appearance data to keep the packaged example small. The original, fully
textured GLB can also be used with the same Pax material. [Model sources and licenses](assets/models/CREDITS.txt)

The builder guide covers [extrusion profiles](../../../pax-docs/book/src/2d-and-3d.md#extruding-a-cross-section)
and [loading GLB meshes](../../../pax-docs/book/src/2d-and-3d.md#loading-a-glb-mesh).

## Comparing geometry updates

The default GPU build keeps the ring vertices and indices across profile edits.
To compare it with CPU-deformed meshes, rebuild the same example with
`PAX_EXPERIMENT_CPU_EXTRUSION=1` in the build environment. Both versions use
the GPU for drawing. Compare the four **Motion** settings with the receiver
buttons shown and hidden. Unset the variable to restore vertex deformation.

