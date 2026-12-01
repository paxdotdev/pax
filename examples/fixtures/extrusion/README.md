# Profile studies

Explore a cylinder, a shaped column and a capped ceramic vase made from filled
Pax leaves. The lower panel compares a single Extruder with two colored leaves
against a torus exported from Blender. All four studies share the same scene
with live native buttons.

```sh
pax-cli run --path examples/fixtures/extrusion --target web
```

On macOS, use `--target macos` for Metal. To build the baked web cartridge, use
`pax-cli build --path examples/fixtures/extrusion --target web --release`.
The example enables `pax-kit/3d`. Use the GPU renderer to see the solids.
On the web, `?pax_renderer=gpu` selects it and `?pax_renderer=cpu` exercises
the surrounding native interface with the solids omitted.

## Try it

1. Drag **Profile scale**. The column and vase change shape at the bound
   profile stop. The cylinder retains its radius.
2. With the buttons behind the solids, click through the torus, between the
   two sections, and just beside the vase neck. Each click increments the
   button counter. Click on a wall or either colored section to increment
   the solid counter.
3. Slide **Button depth** through the objects. The visible and clickable
   portions follow the intersection. Switch to **Perspective**, then **Cut
   near plane** to slice the surfaces. The cut exposes the existing geometry.
4. Remove and restore the second section. Its material, occlusion and hit
   area leave and return together.
5. Cycle **Motion** through still, changing profile, rotating pose and
   alternating source shapes. **Hide targets** removes the three native
   receiver buttons while the controls stay available.

Both ends of every extrusion are closed. To build a hollow pot, a mesh needs
an inner wall connected to the outside by a rim and a floor. The torus has a
real through-hole in its authored triangles.

## Fixed Blender geometry

The fixture includes 384 vertices and 768 indexed triangles generated with
Blender 5.3.0. The buffers contain six little-endian floats per vertex
(position and smooth normal) and three little-endian 16-bit indices per
triangle. The example's private primitive supplies this geometry directly to
Pax. Regenerate the buffers from the repository root with Blender's Python
module installed.

```sh
python3 examples/fixtures/extrusion/blender/export_torus.py
```

The [2D & 3D guide](../../../pax-docs/book/src/2d-and-3d.md#extruding-a-cross-section)
covers source layout, signed extent, material inheritance, profile stops and
supported inputs.

## Comparing geometry updates

The default GPU build keeps the ring vertices and indices across profile edits.
To compare it with CPU-deformed meshes, rebuild the same example with
`PAX_EXPERIMENT_CPU_EXTRUSION=1` in the build environment. Both versions use
the GPU for drawing. Compare the four **Motion** settings with the receiver
buttons shown and hidden. Unset the variable to restore vertex deformation.

