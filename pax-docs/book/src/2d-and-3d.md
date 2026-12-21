# 2D & 3D
<!-- summary: Extend a flat interface with depth, tilted surfaces, solids, lighting, and camera projection in the same scene. -->
<!-- tags: 2d, 3d, spatial, orthographic, perspective, camera, depth, lighting, extruder, extrusion -->

A 2D scene is the flat case of Pax's spatial model. Each element has a local
XY plane; a flat interface arranges those planes at Z=0. The default view is
**orthographic**: distance from the viewer does not make an object smaller.
With no tilt or depth, this gives the familiar layout described in
[Layout & Responsiveness](layout-responsiveness.md).

You can introduce 3D a piece at a time. Tilt a card, put a solid beside a
paragraph, or rotate a group containing live controls. They remain part of
the same template, with the same layout, bindings, events, and component state.
There is no separate scene wrapper to enter.

Depth and perspective are independent choices. A tilted card is spatial even
under the default orthographic view. A perspective camera adds the effect of
nearer objects appearing larger; it can project an otherwise flat interface too.

## Add depth to a flat interface

<a id="rotating-flat-surfaces-in-3d"></a>

Enable the default-off `3d` feature on your application's `pax-kit` dependency:

```toml
pax-kit = { version = "{{pax-version}}", features = ["3d"] }
```

This enables spatial transforms, depth composition, 3D primitives, and camera
authoring. Ordinary 2D transforms and planar lighting work without it. Use the
GPU renderer for geometric depth; see [renderer limits](#platform-and-renderer-limits).

For example, keep a heading flat while tilting a card containing a native textbox:

```pax
<Text x=24px y=24px width={100% - 48px} height=36px>A little depth</Text>
<Group width=320px height=180px x=50% y=50%
    rotate_x=12deg rotate_y=-30deg z=40px>
    <Textbox x=20px y=70px width=280px height=40px text="Edit on a tilted surface"/>
    <Rectangle width=100% height=100% fill=rgb(20, 125, 120)/>
</Group>
```

The textbox stays editable. Moving or rotating the Group preserves its mounted
controls and their state. The heading continues to use ordinary 2D placement.

| Property | Effect |
| --- | --- |
| `rotate` | Rotates in the XY plane, around Z. |
| `rotate_x`, `rotate_y` | Tilts the element out of that plane. |
| `z` | Moves it along its parent's depth axis. |
| `position=[x, y, z]` | Sets all three placement axes together. |

The spatial properties default to zero. `z` accepts numbers, pixels, and
absolute expressions such as `{20px + offset}`, but not percentages. Positive
Z points toward the default viewer. A tilted parent also tilts its descendants'
coordinate axes, so a child's Z movement follows that parent's orientation.

### Layout stays local

Width, height, percentages, padding, and anchors still describe each element's
local layout. Tilting a 320-pixel card does not change its layout width, even
though its projection becomes narrower. Stackers and autosize do not reserve
space for its full transformed silhouette.

Rotation uses the existing anchor. Scale and skew act in the element's plane,
followed by X, Y, and Z rotation, then placement in the parent. With the default
orthographic view, changing Z alone changes depth without changing size.

Rectangle and Ellipse remain flat surfaces when tilted. To give an object
volume, use a [3D primitive](#3d-primitives).

Flow measurement follows local placement: rotating an ancestor does not change
a child's measured X/Y extents, even when the child has nonzero Z or the ancestor
turns edge-on. Changes to local size, position, padding, and container placement
still update the measurement.

## Depth and overlap

Geometric depth determines which surface is in front, including where tilted
surfaces intersect. Content in the same plane keeps Pax's
[earlier-sibling-on-top order](template-language.md#element-order). Rotating a
shared Group keeps its coplanar children together; tilting a child independently
or moving it out of that plane can separate it.

A `CuboidFace` marking does not need a Z offset to stay above its face fill.
Keep depth ranges proportionate to the scene; arbitrarily distant backdrops
reduce the precision available for depth comparisons.

Viewed from behind, a surface's coplanar layer stack reverses. An opaque
background therefore hides the labels and controls on its front. Edge-on
surfaces cannot receive pointer input; invalid poses disappear until corrected.

Input follows the projected geometry. Use
[`ctx.local_point(...)`](event-handling-rust.md#events-and-coordinates) when a
handler needs coordinates in an element's local space.

Try [Spatial Workbench](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/spatial-workbench)
for intersecting surfaces, live controls, clipping, and camera controls:

```sh
pax-cli run --path examples/fixtures/spatial-workbench --target web
```

The fixture commands in this article run from the Pax repository root.

## 3D primitives

Use an [Extruder](#extruder) when you can draw the cross-section of your
solid in 2D. It can turn a circle into a tapered column or a flat logo into a
sign with cutouts. For a curved volume defined by three diameters, use an
[Ellipsoid](#opaque-curved-solids). For a model authored in Blender or another
3D tool, [load a GLB mesh](#loading-a-glb-mesh).

<a id="cuboids-with-live-face-content"></a>

[`Cuboid`](api/pax-std/drawing/cuboid.md) supplies six rectangular faces.
`CuboidFace` places live content on a chosen side; resizing or rotating the
solid keeps that content mounted. Width and height use ordinary layout, and
`depth` supplies its absolute Z extent. For route-driven turns, see
[`RouteCuboid`](routing.md#cuboid-route-transitions).

Opaque solid-color Cuboids can share GPU geometry and draw together while
keeping independent transforms, materials, and hit targets. Other fills use
the face-rendering path; changing these properties preserves mounted face content.

### Turn a circuit board over

Drag the circuit board sideways to turn it over. The packages, copper traces,
and solder joints share one parent rotation. Notice how the package labels
disappear on the reverse and the lettering on the back becomes readable:
it is attached to the PCB's back face. On a CPU renderer the example shows
a static front view.

<pax-example
  path="circuit-board"
  title="Circuit board: rotate a 3D assembly"
  height="520"
  files="src/circuit_board.pax,src/circuit_package.pax,src/circuit_pin.pax,src/circuit_board.rs,src/circuit_motion.rs">
</pax-example>

### Opaque curved solids

`Ellipsoid` supplies a curved volume. Width and height follow normal layout;
`depth` is an absolute logical-pixel extent centered on local Z=0, defaulting
to 100px. Equal extents produce a sphere.

```pax
<LightFrame width=100% height=100%>
    <Ellipsoid x=50% y=50% width=240px height=180px depth=200px
        rotate_y=25deg z=-40px
        color=rgb(239, 167, 77) material={Material::glossy(0.35)} />
    <LightSource x=20% y=10% z=400px radius=1500px intensity=2.0 />
    <AmbientLight intensity=0.4 />
</LightFrame>
```

In orthographic views, small ellipsoids automatically use a lower-detail mesh
when its projected error stays below 0.25 logical pixels. Rendering, picking,
and native-control coverage use the same selected mesh. Perspective views keep
the full-detail mesh.

A panel can intersect the volume: the solid hides only the portions behind
its surface. Rendering, native-control occlusion, and pointer depth follow
the same geometry. Clips and camera near/far planes cut the surface without
adding caps.

Ellipsoid accepts one opaque `color` and a `material`, unlit by default.
Use `Material::matte()` or another lit material to respond to scene lights.
It does not wrap live children onto its curved surface. Non-positive or
non-finite dimensions and singular poses have no coverage.

Node/group opacity can [fade the assembled solid](#spatial-group-fades).
Translucent surface colors and alpha-masked solid content are unsupported
and omit the ellipsoid with a diagnostic. CPU rendering also omits it.

Try [Surface / Solid](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/solid-intersection)
for depth, clipping, rotation, and live controls:

```sh
pax-cli run --path examples/fixtures/solid-intersection --target web
```

<a id="extruding-a-cross-section"></a>

### Extruder

An `Extruder` sweeps a filled 2D shape along its local Z axis, joins the
outlines with walls, and caps both ends. The child supplies the outline,
paint, and material. With the [`3d` feature enabled](#add-depth-to-a-flat-interface)
and the GPU renderer, this circle makes a cylinder 80 pixels across and 100
pixels long. The tilt brings its cap and wall into view.

```pax
<Extruder width=80px height=80px rotate_x=70deg>
    <Group width=100% height=100%>
        <Ellipse width=100% height=100%
            fill={paint: rgb(131, 171, 157), material: {Material::matte()}}/>
    </Group>
</Extruder>
```

`start` and `end` are signed distances along the Extruder's local Z axis.
They default to `0px` and `100px`. Use `start=-50px end=50px` to center
a sweep on the source plane. Swapping the endpoints reverses the sweep.
Width and height establish the layout space for the source. The painted
solid can extend beyond those layout bounds.

#### Shape the solid with a profile

Each `profile` stop sets the scale of a cross-section at a fraction of the
distance from `start` (`t: 0.0`) to `end` (`t: 1.0`). A scale of `1.0` keeps
the source dimensions. A scale of `0.5` halves both width and height around
the leaf's center. With no profile, the cross-section stays the same size
throughout. To vary it, use 2–16 stops with strictly increasing `t` values
from 0 to 1 and finite, positive scales.

Pax interpolates linearly between consecutive stops. This rectangle starts
narrow, widens at 40% of its length and tapers toward the other cap. Its gold
stripe follows the same point on each section, growing and narrowing with the
column. Bind a scale to a numeric property to reshape it during animation.

```pax
<Extruder width=76px height=76px end=138px rotate_x=69deg
    profile=[{t: 0.0, scale: 0.72}, {t: 0.4, scale: 1.0}, {t: 1.0, scale: 0.64}]>
    <Rectangle width=100% height=100% rotate=24deg anchor=50% x=50% y=50%
        fill={paint: @gradient {
            0%: rgb(45,112,123)
            40%: rgb(102,176,163)
            40%: rgb(246,218,150)
            58%: rgb(255,229,167)
            58%: rgb(206,111,78)
            100%: rgb(164,73,64)
        }, material: {Material::matte()}}/>
</Extruder>
```

Both caps use the original leaf's paint coordinates. Each wall carries the
color at its boundary through the depth of the solid. Rotating the solid
carries the paint with it. A lit material shades each face using its own normal.
Use the same [linear gradient syntax](drawing-styling.md#gradients) as for a
flat shape. A path resolves gradient coordinates in the bounding box of its
smoothed outline. A rectangle or ellipse uses its layout bounds.
Use at least two opaque stops in ascending order. Repeating a position makes
a sharp edge, as at 40% and 58% above. The GPU samples the first eight stops.
To animate the paint, bind a stop color or position inside the gradient.
Tweening between whole gradients produces a paint blend, which the Extruder omits.

A ceramic silhouette can widen into a belly, narrow at the neck and widen
again at the lip. In the profile study, `belly` is a numeric component
property initialized to `1.0`. Dragging a slider changes the scale at three
distances. The ceramic base and lip keep their diameters.

```pax
<Extruder width=107px height=107px start=-6px end=152px rotate_x=72deg
    profile=[{t: 0.0, scale: 0.55}, {t: 0.12, scale: 0.85},
             {t: 0.38, scale: {self.belly}}, {t: 0.60, scale: 0.79},
             {t: 0.80, scale: {0.38 * self.belly}},
             {t: 0.93, scale: {0.34 * self.belly}}, {t: 1.0, scale: 0.52}]>
    <Ellipse width=100% height=100% fill={paint: rgb(198, 102, 74), material: {Material::glossy(0.28)}}/>
</Extruder>
```

The profile shapes the outer wall and both ends are capped. Making an open
pot with a usable interior requires an inner wall, a rim and a floor.

#### Arrange multiple shapes and live controls

Group disjoint rectangles and ellipses inside one `Extruder` to make separate
bodies. Position and rotate the children in the source plane as usual. Each
body keeps its leaf's fill and material and scales around its own layout
center. All bodies share the same `start`, `end`, and `profile`. For a sign
with a through-hole, use a single [compound path](#extruding-a-logo-or-cutout).

Place live controls on sibling planes. You can see and click a control beside
a neck or between disjoint bodies. Clicking a body targets the Extruder.
Its node or an ancestor can fade the assembled result.

- Use square-corner rectangles, ellipses, or one compound path with an opaque
  solid-color or linear-gradient fill. All three support varying profiles.
  Ellipse walls have 64 perimeter segments with smooth normals. Rectangle
  corners, cap boundaries and changes in profile slope retain sharp normals.
  A lit material responds to lights on every surface.
- Keep a gap between leaves along the entire sweep. Touching or overlapping
  bodies, zero extent, collapsed sections, out-of-plane source transforms,
  strokes, radial or mesh gradients, paint blends, rounded corners and native controls inside the source
  omit the extrusion. Correcting a property restores it. Apply opacity to the
  Extruder or an ancestor. The GPU supports hard clips on the assembled solid.
  Alpha masks on its contents and translucent surface paints are unsupported.
- The GPU renderer draws these solids. Picking and native coverage use the
  same clipped triangles, including gaps and camera cuts. CPU rendering omits
  the solid and leaves the surrounding interface usable.

Run the profile study to compare the cylinder, striped column, capped vase and a
Blender torus. Use **View front cap**, **View back cap** and **View walls**
to follow the stripe around the column. Move the button depth through the surfaces and try the
same clicks under perspective. **Cut near plane** slices the models in
perspective. **Restore near plane** returns to your previous view.

```sh
pax-cli run --path examples/fixtures/extrusion --target web
```

#### Extruding a logo or cutout

Put one `Path` inside an `Extruder` and give it a filled outline through
`elements`. The following sign has two contours. The inner rectangle runs in
the opposite direction and cuts a window through both caps. Its four inside
walls carry the gradient colors at the edges of the window.

```pax
<Extruder width=160px height=100px start=-10px end=10px rotate_y=25deg
    profile=[{t: 0.0, scale: 1.0}, {t: 1.0, scale: 0.65}]>
    <Path width=100% height=100% fill=@gradient {
        0%: rgb(250,198,98)
        100%: rgb(131,62,113)
    } elements=[
        PathElement::Point(0%,0%), PathElement::Line, PathElement::Point(100%,0%),
        PathElement::Line, PathElement::Point(100%,100%), PathElement::Line, PathElement::Point(0%,100%), PathElement::Close,
        PathElement::Point(25%,25%), PathElement::Line, PathElement::Point(25%,75%),
        PathElement::Line, PathElement::Point(75%,75%), PathElement::Line, PathElement::Point(75%,25%), PathElement::Close
    ]/>
</Extruder>
```

All contours in the path share one fill, material and layout-center pivot.
As in a flat path, nonzero winding preserves same-direction overlaps and
separate islands. A new contour inside a hole can add an island back.
The fill closes open contours with a straight segment. Pax builds walls only
where filled space meets empty space. In this example the far cap, including
its window, is 65% of the starting size. Intermediate stops can narrow and
widen the whole cross-section along its length. An off-center hole moves
toward the pivot as it shrinks. A sightline can meet its sloping wall even
when it passes through the opening on the first cap.

Use the path's `elements` property for the whole outline. Command child nodes
under the path or another source leaf in the same Extruder omit this solid.

A compound path extrusion can generate up to 262,144 vertices and 262,144
triangles, including both caps. Each boundary segment adds four vertices and
two triangles between consecutive profile stops. If either limit is exceeded,
the solid disappears and releases its hit area. Simplify the outline or
remove intermediate stops to bring it back.

Lines, quadratic Béziers and cubic Béziers use the same source coordinates
and smoothing as a flat path. Curves are tessellated at a tolerance of
0.1 source logical pixels. Lighting follows the Bézier tangent around a curved
wall, including the inside of a hole. The rim where each wall meets a cap
stays sharp, as does a change in profile slope. Editing stop positions or
scales reuses the same cap triangulation and ring buffers. Adding or removing
a stop rebuilds the rings. Editing the outline or its resolved layout size
retessellates the source. A button behind a cutout remains visible and clickable
where a ray can pass through the opening.

In the Pax logo below, choose **Face on**. Click **Tap** through the X, then
click a painted face and compare the two hit counts. Drag **Far-end scale**
from 1.00× toward 0.20×. The starting outline holds its size while the opposite
cap, its gradient, and its X shrink together. Rotate the logo to see which
inside wall now crosses your line of sight.

<pax-example
  path="extruded-logo"
  title="Pax logo in relief"
  height="620"
  files="src/lib.pax,src/lib.rs">
</pax-example>

Run the same example locally from the repository root.

```sh
pax-cli run --path examples/fixtures/extruded-logo --target web
```

For your own artwork, see [Path commands and SVG import](drawing-styling.md#paths-and-svg).
The [Extruder API reference](api/pax-std/drawing/extruder.md#extruder) lists
the properties and stop fields.

### Loading a GLB mesh

Place a glTF 2.0 binary in your application's `assets/` directory and set
`Mesh3D.source` to its packaged path. In Blender, export a single mesh with
one opaque material using **glTF Binary (.glb)**. The profile study includes
a torus you can use with this snippet.

```pax
<Mesh3D source="assets/models/torus.glb" width=158px height=158px
    color=rgb(120,156,185) material={Material::glossy(0.35)}
    rotate_x=20deg rotate_y=-15deg/>
```

Pax applies the file's scene transforms, converts glTF's upward Y axis to
Pax's downward Y axis, then scales the mesh uniformly to fit its width and
height. Its bounding-box center sits at the center of the layout rectangle
and at local Z=0. The fit maps glTF meters to layout pixels, using the same
scale for depth. Place the result with the usual Pax position, anchor and
rotation properties.

Supply an opaque Pax color and material. A lit material uses the mesh's
normals and nearby Pax lights. The loader generates flat face normals when
the file omits them. Pax draws both sides of each triangle. glTF textures,
PBR materials and vertex colors are ignored. Real holes expose native
controls behind them. Hard clips, camera
cuts, picking and native coverage follow the triangles. Place live controls
on sibling planes.

You can bind `source` to switch models at runtime. While a file is loading,
missing or unsupported, that node draws nothing and leaves the area available
for input. A successful replacement updates drawing and input together.
Instances with the same path share the decoded geometry while mounted.

Use one mesh instance with one opaque triangle primitive in the default
scene, or in the only scene when no default is specified. The file must have
an embedded geometry buffer. Indexed and unindexed triangles and interleaved
float positions and normals are supported. Skins, animations, morph targets,
sparse geometry accessors, required extensions, transparency and external
geometry buffers are unsupported. Each file can contain up to 32 MiB,
262,144 source vertices and 262,144 triangles. Use a smaller mesh when its
silhouette must move across live controls. Web and macOS support GPU drawing.
The CPU renderer omits the mesh. See the [Mesh3D API reference](api/pax-std/drawing/mesh3d.md#mesh3d).

## Controlling the root camera

Declare one `@camera` block beside the root template and settings to pan,
zoom, or rotate the view. Values can be literals, reactive expressions, or
inline `@timeline` tracks. Orthographic projection is the default:

```pax
@camera {
    position: [50%, 50%, 0px]
    zoom: 1.2
    rotate_y: 15deg
}
```

Defaults are `position: [50%, 50%, 0px]`, zero rotations, and `zoom: 1`.
X/Y percentages use the root's dimensions without inferring an element anchor.
`x`, `y`, and `z` override their axes in `position`; `[x, y]` sets depth to zero.
Depth accepts numbers or pixels. `rotate` is Z rotation, applied after X and Y.

The camera centers its view in the viewport. Increasing camera X moves the
scene left; increasing zoom magnifies it around the view center. Z alone
does not change orthographic size.

For reactive control, declare `pan: Property<f64>` and `zoom: Property<f64>` on
the root Rust component, initialize zoom to `1.0`, and bind:

```pax
@camera {
    position: {[50% + (pan)px, 50%]}
    zoom: {zoom}
}
```

Only the **mounted application root** activates its camera. A declaration
on an embedded child remains dormant. Invalid values use the default view
with a diagnostic and recover when corrected; zoom must be finite and positive.

Camera changes affect rendering, clipping, depth, and input mapping while
preserving mounted controls. Local layout, autosize, scroll-content size,
and `@viewport` dimensions stay unchanged. Simultaneous cameras and independent
component viewports are unsupported.

[Fixed Overlays](compositing-effects.md#fixed-overlays) share this camera by
default, even when declared inside a scrolling or transformed component.
Use `<Overlay screen_space=true>` for controls that should stay in screen
coordinates as the camera moves.

<a id="experimental-perspective"></a>

### Perspective

Give a perspective camera a positive Z position to view content around Z=0.
The camera looks along its local negative Z axis:

```pax
@camera {
    projection: CameraMode::Perspective
    position: [50%, 50%, 600px]
    vertical_fov: 60deg
    near: 1px
    far: 10000px
    zoom: 1.0
}
```

`projection` accepts `CameraMode::Orthographic` or `CameraMode::Perspective`.
Lens fields accept reactive expressions. `vertical_fov` defaults to 60 degrees
and must be strictly between 0 and 180. `near` and `far` are positive camera-space
distances, defaulting to 1 and 10000 logical pixels, with `near < far`.
Geometry is clipped at those distances. Invalid lens values temporarily
restore the default orthographic view with a diagnostic.

Set the camera's Z position explicitly. Moving it backward changes relative
sizes and parallax. Increasing `zoom` narrows the effective field of view
without moving the camera. Neither operation changes layout dimensions.
Spatial Workbench has projection, field-of-view, and dolly controls for
exploring these differences. See [platform support](#platform-and-renderer-limits)
before using perspective in a shipped interface.

## Spatial lighting

[Materials and lights](drawing-styling.md#lighting-and-materials) extend to
spatially transformed surfaces. A lit surface responds to its world position
and facing. One paint can therefore shade differently on each side of a Cuboid;
an Ellipsoid uses smooth normals across its curved surface.

```pax
<LightFrame width=100% height=100%>
    <Cuboid x=50% y=50% width=240px height=200px depth=160px
        rotate_x=-18deg rotate_y=-30deg
        fill={paint: rgb(228, 170, 81), material: {Material::glossy(0.45)}} />
    <Group width=100% height=100% rotate_y=20deg>
        <LightSource x=40% y=20% width=1px height=1px
            z=350px radius=900px intensity=1.8 />
    </Group>
</LightFrame>
```

A light's `z` belongs to its parent's coordinate frame. Rotating that parent
moves the light through all three axes. A directional light's `direction`
also follows the parent's orientation. Radius remains a distance in world
pixels; scaling the parent does not scale the authored radius. LightFrame
continues to determine which descendants a light can reach.

The camera determines the viewing direction used for reflections. Back faces
retain their oriented normals, so lighting is not automatically two-sided.
Native text, controls, and bitmap Images keep their unlit appearance.
Cast shadows and texture-map material inputs are unsupported.

Try [Light / Space](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/light-space)
for a lit solid with live controls and a moving light:

```sh
pax-cli run --path examples/fixtures/light-space --target web
```

## Spatial composition

A Frame or ordinary Mask remains a projected aperture over its descendants.
It clips their visible result without flattening their depth or becoming a
clipping volume. An Ellipsoid can also supply a
[painted alpha-mask source](compositing-effects.md#painted-alpha-masks).

### Spatial group fades

`opacity` fades the assembled appearance: the hidden back of an opaque solid
stays hidden as it fades. Overlapping opaque children of a Group behave the
same way. Color alpha is a separate paint operation.

```pax
<Group width=100% height=100% opacity=50%>
    <Ellipsoid x=50% y=50% width=220px height=260px depth=180px
        z=50px color=rgb(239, 167, 77) />
    <Rectangle x=50% y=50% width=360px height=240px
        fill=rgb(246, 239, 216) />
</Group>
```

Within one canvas layer, outside GPU content keeps its geometric depth during
the fade. An outside panel between a group's front and rear surfaces becomes
visible without making the hidden rear surface show through the front.
If two surfaces behind a fading group share the same depth, changing their
paint order updates the visible backdrop even when the group stays still.
Separate fades can reuse a common backdrop when they hide exactly the same
content. Each fade still counts toward the rendering budget.

Complex overlapping fades have a bounded rendering budget. If an assembly
exceeds it, the renderer warns and draws that GPU assembly opaque at
intermediate opacity values; zero opacity still hides it. Simplify overlapping
fades or fade a shared ancestor if you reach this limit.

Native text and controls remain mounted, with their own platform opacity and
[native compositing limits](compositing-effects.md#native-compositing).
Opacity alone does not disable pointer or keyboard input.

### Filters flatten depth

With `3d` and `shaders` enabled, a shader container resolves its subtree's
internal depth before filtering. Its result is a flat image on the container's
plane. Outside surfaces intersect that plane, rather than the original depths
of the filtered children. A nested shader result is a plane in its outer capture.

```pax
<GaussianBlur width=320px height=240px rotate_y=18deg radius=5.0>
    <Ellipsoid x=50% y=50% width=180px height=180px depth=120px
        color=rgb(75, 212, 184)/>
    <Rectangle x=50% y=50% width=240px height=100px rotate_y=-30deg
        fill=rgb(65, 111, 191)/>
</GaussianBlur>
```

Logical hit testing still uses the descendants' original geometry. Native
occlusion also uses pre-effect coverage, so keep native text and controls
outside the capture. An alpha mask may mask a shader's planar output, but
cannot directly mask a solid inside the capture. Shader effects inside
detached mask sources are unsupported.

Under perspective, shader sampling stays local to the container and follows
the camera's near/far clipping. A blur radius therefore follows the surface's
local units. Detached vector alpha-mask sources also follow camera projection;
their feathering remains measured in the consuming canvas's logical pixels.
See [Shader containers](shaders-gpu-effects.md#enable-shader-containers)
for the general capture and filtering rules.

## Platform and renderer limits

Support for 3D features depends on the target and renderer.

| Capability | Support |
| --- | --- |
| Geometric depth, Ellipsoid and Extruder | GPU renderer. CPU projects flat transforms in document order and omits these solids. |
| Packaged GLB meshes (`Mesh3D`) | Web and macOS GPU renderers. CPU rendering leaves native controls visible and interactive. |
| Perspective | GPU web, macOS, and iOS. CPU and native Windows, Linux, and Android use the default orthographic view with a diagnostic. GPU browsers on those systems support perspective. |
| Native controls on projected surfaces | Controls keep their mounted state. Perspective support does not establish full assistive-technology coverage or support for separately hosted menus, popovers, and keyboard suggestion UI. |

Depth composition operates within a canvas layer. It does not resolve arbitrary
native/native intersections or depth across independently composited Scroller
layers. Native surfaces retain separate opacity and platform-popup limits.

On native Windows and Linux, a collapsed or edge-on native parent hides its
native subtree and suspends input until placement recovers. Switching from an
unsupported perspective view back to orthographic restores the authored camera
pose and zoom.

## Engine integrations

<a id="spatial-math-for-engine-integrations"></a>

For custom Rust integrations, the [camera API](api/pax-runtime-api/camera.md)
provides projection and picking; [spatial math](api/pax-runtime-api/math/spatial.md)
provides `Transform3`, `Point3`, and `Plane3`. Creating a Rust `Camera` does not
select the live scene camera; use the root `@camera` declaration for that.

`NodeInterface::spatial_geometry()` exposes retained world geometry, while
`local_transform_and_bounds()` exposes local placement. These are engine-owned
reactive properties: inspect or subscribe without replacing their bindings.
See the [runtime spatial API](api/internal/pax-runtime/spatial.md).

## Read more

- [Layout & Responsiveness](layout-responsiveness.md): local bounds, anchors, and containers.
- [Drawing & Styling](drawing-styling.md#lighting-and-materials): materials and light resources.
- [Compositing & Effects](compositing-effects.md): clipping, masks, and filters.
- [Animation & Motion](animation-motion.md): animate the same properties over time.
- [Routing](routing.md#cuboid-route-transitions): live route transitions with RouteCuboid.
