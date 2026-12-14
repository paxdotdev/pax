use super::*;

pub(super) fn to_gpu_tile_lighting(
    lighting: &SceneLighting,
    surface_transform: Transform2D,
) -> GpuSceneLighting {
    let mut gpu = to_gpu_scene_lighting(lighting);
    // The shader receives transformed (tile-local) positions, not logical-layer
    // coordinates. Undo only the surface base; authored node transforms remain.
    // A singular surface has no drawable area, so its mapping cannot contribute.
    if let Some(inverse) = surface_transform.inverse() {
        let world = inverse.then(&Transform2D::from_array(lighting.surface_to_world));
        gpu.surface_to_world_x = [world.m11, world.m21, world.m31, 0.];
        gpu.surface_to_world_y = [world.m12, world.m22, world.m32, 0.];
    }
    gpu
}

/// Conservative dependencies of retained vector draws. Images, unlit materials,
/// and zero-alpha paint contribute nothing. A projected or independently lit
/// surface can sample a world position unrelated to its screen coordinates.
#[derive(Clone, Copy, Default)]
pub(super) struct LightingDependencies {
    pub(super) direct: u32,
    pub(super) lit: bool,
    pub(super) unbounded: bool,
    pub(super) world_offsets: Option<Box2D>,
}

impl LightingDependencies {
    pub(super) fn from_ops(ops: &[PendingVectorOp]) -> Self {
        let mut result = Self::default();
        for op in ops.iter().filter(|op| {
            !op.material.unlit && op.opacity != 0.0 && paint_may_contribute_alpha(&op.fill)
        }) {
            result.lit = true;
            result.direct |= op.light_mask;
            result.unbounded |= op.projection.is_some();
            #[cfg(feature = "3d")]
            if let Some(frame) = op.lighting_surface {
                // With matching XY axes the explicit world position differs
                // from the raster position by a constant translation. Use the
                // whole viewport, including pixel centers beyond an MSAA edge.
                let m = op.transform;
                let [x, y, z] = frame.origin;
                let offset = point(x - m.m31, y - m.m32);
                if frame.tangent_x == [m.m11, m.m12, 0.]
                    && frame.tangent_y == [m.m21, m.m22, 0.]
                    && [x, y, z, m.m11, m.m12, m.m21, m.m22, offset.x, offset.y]
                        .into_iter()
                        .all(f32::is_finite)
                    && frame.normal.into_iter().all(f32::is_finite)
                {
                    let pad =
                        1. + 32. * f32::EPSILON * (x.abs() + y.abs() + m.m31.abs() + m.m32.abs());
                    result.include_offsets(expand_box(
                        Box2D {
                            min: offset,
                            max: offset,
                        },
                        pad,
                    ));
                } else {
                    result.unbounded = true;
                }
            }
        }
        result
    }

    fn include_offsets(&mut self, bounds: Box2D) {
        self.world_offsets = Some(
            self.world_offsets
                .map_or(bounds, |old| union_boxes(old, bounds)),
        );
    }

    fn include(&mut self, other: Self) {
        self.direct |= other.direct;
        self.lit |= other.lit;
        self.unbounded |= other.unbounded;
        if let Some(bounds) = other.world_offsets {
            self.include_offsets(bounds);
        }
    }

    // Keep shader eligibility intact. A point light with zero falloff still
    // enables ambient shading. Only its direct contribution can be ignored.
    pub(super) fn outside_point_lights(
        self,
        previous: &GpuSceneLighting,
        next: &GpuSceneLighting,
        viewport: Box2D,
    ) -> bool {
        if self.unbounded
            || previous.meta != next.meta
            || previous.ambient != next.ambient
            || !next.ambient.into_iter().all(f32::is_finite)
        {
            return false;
        }
        let explicit = self.world_offsets.map(|offsets| Box2D {
            min: viewport.min + offsets.min.to_vector(),
            max: viewport.max + offsets.max.to_vector(),
        });
        let eligible = self.direct & ((1u32 << next.meta[1]) - 1);
        eligible != 0
            && [previous, next].into_iter().all(|scene| {
                let [a, b, x, _] = scene.surface_to_world_x;
                let [c, d, y, _] = scene.surface_to_world_y;
                let Some(tile) = world_bounds(viewport, [a, b, x], [c, d, y]) else {
                    return false;
                };
                scene.view.into_iter().all(f32::is_finite)
                    && scene.lights.iter().enumerate().all(|(slot, light)| {
                        eligible & (1 << slot) == 0
                            || (point_misses(light, tile)
                                && explicit.is_none_or(|bounds| point_misses(light, bounds)))
                    })
            })
    }

    pub(super) fn signature(self, lighting: &GpuSceneLighting) -> u64 {
        let active_mask = (1u32 << lighting.meta[1]) - 1;
        let eligible = self.direct & active_mask;
        // Match geometry.wgsl's early returns, including the default unlit
        // appearance when neither direct nor authored ambient light can reach a draw.
        if !self.lit || lighting.meta[0] == 0 || (eligible == 0 && lighting.meta[2] == 0) {
            return 0;
        }
        let mut hash = DefaultHasher::new();
        lighting.meta[2].hash(&mut hash);
        bytemuck::bytes_of(&lighting.ambient).hash(&mut hash);
        eligible.hash(&mut hash);
        if eligible != 0 {
            bytemuck::bytes_of(&lighting.view).hash(&mut hash);
            bytemuck::bytes_of(&lighting.surface_to_world_x).hash(&mut hash);
            bytemuck::bytes_of(&lighting.surface_to_world_y).hash(&mut hash);
        }
        for (slot, light) in lighting.lights.iter().enumerate() {
            if eligible & (1 << slot) != 0 {
                bytemuck::bytes_of(light).hash(&mut hash);
            }
        }
        hash.finish()
    }
}

// Enclose an affine image of a rectangle. Include a guard for raster
// edges and interpolation even when a large translation nearly cancels
// a transformed position. Ambiguous maps always fall back to redraw.
fn world_bounds(local: Box2D, [a, b, x]: [f32; 3], [c, d, y]: [f32; 3]) -> Option<Box2D> {
    let det = a * d - b * c;
    if !det.is_finite()
        || det == 0.
        || ![local.min.x, local.min.y, local.max.x, local.max.y]
            .into_iter()
            .all(f32::is_finite)
    {
        return None;
    }
    let extent = |u: f32, v: f32, t: f32| {
        let (u0, u1) = (u * local.min.x, u * local.max.x);
        let (v0, v1) = (v * local.min.y, v * local.max.y);
        let scale = u0.abs().max(u1.abs()) + v0.abs().max(v1.abs()) + t.abs();
        let pad = u.abs() + v.abs() + 32. * f32::EPSILON * scale;
        (scale + pad).is_finite().then_some((
            t + u0.min(u1) + v0.min(v1) - pad,
            t + u0.max(u1) + v0.max(v1) + pad,
        ))
    };
    let (left, right) = extent(a, b, x)?;
    let (top, bottom) = extent(c, d, y)?;
    Some(Box2D {
        min: point(left, top),
        max: point(right, bottom),
    })
}

fn point_misses(light: &GpuSceneLight, bounds: Box2D) -> bool {
    let [x, y, z, _] = light.position;
    let [kind, radius, ..] = light.params;
    if kind != 0.
        || ![x, y, z, radius].into_iter().all(f32::is_finite)
        || !light.color[..3]
            .iter()
            .all(|channel| (channel * light.color[3]).is_finite())
    {
        return false;
    }
    let reach = radius.max(0.0001) + 32. * f32::EPSILON * (x.abs() + y.abs() + radius.abs());
    x + reach < bounds.min.x
        || x - reach > bounds.max.x
        || y + reach < bounds.min.y
        || y - reach > bounds.max.y
}

// Exclude only provably zero alpha. Non-finite values and cancellation between
// blend terms stay conservative; small nonzero alpha must retain lighting.
fn paint_may_contribute_alpha(fill: &Fill) -> bool {
    match fill {
        Fill::Solid(color) => color.rgba[3] != 0.0,
        Fill::Gradient { stops, .. } => stops.iter().any(|stop| stop.color.rgba[3] != 0.0),
        Fill::Mesh { rows, .. } => rows.iter().flatten().any(|(_, color)| color.rgba[3] != 0.0),
        Fill::Blend(terms) => terms.iter().any(|(paint, weight)| {
            !weight.is_finite() || (*weight != 0.0 && paint_may_contribute_alpha(paint))
        }),
    }
}

impl WgpuRenderer<'_> {
    // Report potential recipients after the tile-level distance check.
    pub(super) fn observe_lighting_change(&self, next: &GpuSceneLighting) {
        self.observe_work(None, "lighting surface invalidation", 1, 0);
        let previous = &self.scene_lighting;
        for (changed, name) in [
            (
                previous.surface_to_world_x != next.surface_to_world_x
                    || previous.surface_to_world_y != next.surface_to_world_y,
                "lighting world mapping changed",
            ),
            (previous.view != next.view, "lighting view changed"),
            (
                bytemuck::bytes_of(&previous.ambient) != bytemuck::bytes_of(&next.ambient),
                "lighting ambient changed",
            ),
            (
                bytemuck::bytes_of(&previous.lights) != bytemuck::bytes_of(&next.lights),
                "lighting direct values changed",
            ),
            (previous.meta != next.meta, "lighting configuration changed"),
        ] {
            if changed {
                self.observe_work(None, name, 1, 0);
            }
        }
        let viewport = self.viewport_bounds();
        for (id, node) in &self.scene {
            let deps = match node {
                RetainedNode::Vector(node) => node.lighting_dependencies,
                #[cfg(feature = "3d")]
                RetainedNode::Solid(node) => LightingDependencies {
                    direct: node.light_mask,
                    lit: !node.material.unlit,
                    unbounded: true,
                    ..Default::default()
                },
                #[cfg(feature = "shaders")]
                RetainedNode::Effect(node) => self
                    .effect_captures
                    .get(&node.id)
                    .and_then(|capture| capture.effect.lighting)
                    .map_or_else(LightingDependencies::default, |lighting| {
                        LightingDependencies {
                            direct: lighting.light_mask,
                            lit: true,
                            unbounded: true,
                            ..Default::default()
                        }
                    }),
                _ => continue,
            };
            if deps.signature(previous) != deps.signature(next) {
                self.observe_work(Some(*id), "lighting recipient", 1, 0);
                if self.source_nodes.contains_key(id) {
                    self.observe_work(Some(*id), "lighting detached source recipient", 1, 0);
                }
                if !node.intersects_bounds(&viewport) {
                    self.observe_work(Some(*id), "lighting recipient outside surface", 1, 0);
                }
            }
        }
    }

    pub(super) fn lighting_dependencies(&mut self) -> LightingDependencies {
        *self.lighting_dependencies.get_or_insert_with(|| {
            let mut dependencies = LightingDependencies::default();
            #[cfg(feature = "shaders")]
            let culled_root = |n: &EffectNode| {
                !n.visible
                    && !self.scene_dirty
                    && !self.effect_nodes.contains_key(&n.id)
                    && !self.source_nodes.contains_key(&n.id)
            };
            // Include detached capture sources: their pixels can affect a visible
            // mask even when the source itself is absent from the visible draw list.
            for (_id, node) in &self.scene {
                #[cfg(feature = "shaders")]
                if let RetainedNode::Effect(n) = node {
                    dependencies.unbounded = true;
                    // The last flush tested the complete sampling domain, including
                    // child overflow and filter padding. A light alone cannot move
                    // a culled root into view. Keep nested and detached dependencies.
                    if culled_root(n) {
                        continue;
                    }
                    if let Some(lighting) = self
                        .effect_captures
                        .get(&n.id)
                        .and_then(|c| c.effect.lighting)
                    {
                        dependencies.include(LightingDependencies {
                            direct: lighting.light_mask,
                            lit: true,
                            unbounded: true,
                            ..Default::default()
                        });
                    }
                }

                #[cfg(feature = "3d")]
                if let RetainedNode::Solid(n) = node {
                    dependencies.include(LightingDependencies {
                        direct: n.light_mask,
                        lit: !n.material.unlit,
                        unbounded: true,
                        ..Default::default()
                    });
                }
                if let RetainedNode::Vector(node) = node {
                    // A drawing shared with another effect or a mask can still
                    // light visible pixels, regardless of its last owner's bounds.
                    #[cfg(feature = "shaders")]
                    if node.lighting_dependencies.lit
                        && !self.source_nodes.contains_key(_id)
                        && self.effect_nodes.get(_id).is_some_and(|id| {
                            matches!(self.scene.get(id), Some(RetainedNode::Effect(n)) if culled_root(n))
                                && self.effect_captures.get(id).is_some_and(|c| !c.shared_sources)
                        })
                    {
                        continue;
                    }
                    dependencies.include(node.lighting_dependencies);
                }
            }
            dependencies
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_paint_dependencies_are_conservative_for_every_paint_kind() {
        let clear = Fill::Solid(Color::rgba(1., 0., 0., 0.));
        let visible = Fill::Solid(Color::rgba(1., 1., 1., 0.000001));
        let gradient = |alpha| Fill::Gradient {
            gradient_type: GradientType::Linear,
            pos: point(0., 0.),
            main_axis: Vector2D::new(1., 0.),
            off_axis: Vector2D::new(0., 1.),
            stops: vec![
                GradientStop {
                    color: Color::rgba(1., 0., 0., 0.),
                    stop: 0.,
                },
                GradientStop {
                    color: Color::rgba(0., 1., 0., alpha),
                    stop: 1.,
                },
            ],
        };
        let mesh = |alpha| Fill::Mesh {
            rows: vec![vec![
                ([0., 0.], Color::rgba(1., 0., 0., 0.)),
                ([1., 0.], Color::rgba(0., 1., 0., alpha)),
            ]],
            pos: point(0., 0.),
            main_axis: Vector2D::new(1., 0.),
            off_axis: Vector2D::new(0., 1.),
        };
        for (fill, expected) in [
            (clear.clone(), false),
            (visible.clone(), true),
            (gradient(0.), false),
            (gradient(0.001), true),
            (mesh(0.), false),
            (mesh(0.001), true),
            (
                Fill::Blend(vec![(clear.clone(), 1.), (visible.clone(), 0.)]),
                false,
            ),
            (
                Fill::Blend(vec![(clear, 0.5), (visible.clone(), 0.5)]),
                true,
            ),
            (
                Fill::Blend(vec![(visible.clone(), 1.), (visible, -1.)]),
                true,
            ),
            (gradient(f32::NAN), true),
        ] {
            let mut op = PendingVectorOp {
                path_bounds: None,
                path: Path::builder().build(),
                fill,
                material: Material::matte(),
                light_mask: 1,
                #[cfg(feature = "3d")]
                lighting_surface: None,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.,
                kind: PendingVectorOpKind::Fill,
                geometry_signature: 0,
                draw_range: DrawRange::disabled(),
                smoothing: PathSmoothing::None,
            };
            assert_eq!(
                LightingDependencies::from_ops(std::slice::from_ref(&op)).lit,
                expected
            );
            // The same visible paint must not subscribe to light changes unless
            // the caller opts in. Exercise both default and explicit unlit paths.
            for material in [Material::default(), Material::unlit()] {
                assert!(to_gpu_material(material).coefficients[0] < 0.);
                op.material = material;
                let deps = LightingDependencies::from_ops(std::slice::from_ref(&op));
                assert!(!deps.lit);
                assert_eq!(deps.direct, 0);
            }
            op.material = Material::matte();
            assert!(to_gpu_material(op.material).coefficients[0] >= 0.);
            op.opacity = 0.;
            assert!(!LightingDependencies::from_ops(std::slice::from_ref(&op)).lit);
        }
    }

    #[test]
    fn tile_lighting_preserves_logical_world_coordinates() {
        let lighting = SceneLighting {
            surface_to_world: [0., 2., -2., 0., 1000., 2000.],
            ..Default::default()
        };
        let base = Transform2D::translation(-128., -256.);
        let gpu = to_gpu_tile_lighting(&lighting, base);
        let logical = lyon::geom::point(140., 280.);
        let tile = base.transform_point(logical);
        let expected = Transform2D::from_array(lighting.surface_to_world).transform_point(logical);
        assert_eq!(
            gpu.surface_to_world_x[0] * tile.x
                + gpu.surface_to_world_x[1] * tile.y
                + gpu.surface_to_world_x[2],
            expected.x
        );
        assert_eq!(
            gpu.surface_to_world_y[0] * tile.x
                + gpu.surface_to_world_y[1] * tile.y
                + gpu.surface_to_world_y[2],
            expected.y
        );
        assert_eq!(
            to_gpu_tile_lighting(&lighting, Transform2D::identity()).surface_to_world_x,
            to_gpu_scene_lighting(&lighting).surface_to_world_x
        );
    }

    #[test]
    #[cfg(feature = "3d")]
    fn explicit_lighting_requires_matching_raster_axes() {
        let frame = pax_runtime_api::LightingSurface {
            origin: [1000., 2000., 0.],
            tangent_x: [1., 0., 0.],
            tangent_y: [0., 1., 0.],
            normal: [0., 0., 1.],
        };
        let mut op = PendingVectorOp {
            path_bounds: None,
            path: Path::builder().build(),
            fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            material: Material::matte(),
            light_mask: 1,
            lighting_surface: Some(frame),
            transform: Transform2D::translation(16., 0.),
            projection: None,
            opacity: 1.,
            kind: PendingVectorOpKind::Fill,
            geometry_signature: 0,
            draw_range: DrawRange::disabled(),
            smoothing: PathSmoothing::None,
        };
        let deps = |op: &PendingVectorOp| LightingDependencies::from_ops(std::slice::from_ref(op));
        let flat = deps(&op);
        assert!(!flat.unbounded);
        assert!(flat.world_offsets.unwrap().contains(point(984., 2000.)));
        // A minified draw can shade an MSAA edge beyond its path's local
        // bounds. The explicit frame no longer follows screen coordinates.
        op.transform = Transform2D::scale(0.01, 1.);
        assert!(deps(&op).unbounded);
        op.transform = Transform2D::identity();
        op.lighting_surface.as_mut().unwrap().tangent_y[2] = 0.1;
        assert!(deps(&op).unbounded);
    }

    #[test]
    fn only_distant_planar_point_light_changes_can_skip_an_update() {
        let tile = Box2D {
            min: point(10., 20.),
            max: point(110., 70.),
        };
        let mut deps = LightingDependencies {
            direct: 1,
            lit: true,
            ..Default::default()
        };
        // A rotated, rebased tile occupies x=860..960 and y=2010..2110.
        let mut far = GpuSceneLighting {
            surface_to_world_x: [0., -2., 1000., 0.],
            surface_to_world_y: [1., 0., 2000., 0.],
            meta: [1, 2, 0, 0],
            ..Default::default()
        };
        far.lights[0].position = [1200., 2050., 0., 0.];
        far.lights[0].params[1] = 100.;
        far.lights[1].params[0] = 1.; // A masked directional light.
        let mut farther = far;
        farther.surface_to_world_x[2] -= 50.;
        assert!(deps.outside_point_lights(&far, &farther, tile));
        let mut near = far;
        near.lights[0].position[0] = 1060.;
        assert!(!deps.outside_point_lights(&far, &near, tile));
        assert!(!deps.outside_point_lights(&near, &far, tile));
        near.lights[0].position[0] = 900.;
        assert!(!deps.outside_point_lights(&far, &near, tile));
        near.lights[0].position[1] = 1000.;
        assert!(deps.outside_point_lights(&far, &near, tile));
        for kind in [1., 2.] {
            let mut other = far;
            other.lights[0].params[0] = kind;
            assert!(!deps.outside_point_lights(&far, &other, tile));
        }
        let mut invalid = far;
        invalid.surface_to_world_y[2] = f32::NAN;
        assert!(!deps.outside_point_lights(&far, &invalid, tile));
        invalid = far;
        invalid.lights[0].color[3] = f32::INFINITY;
        assert!(!deps.outside_point_lights(&far, &invalid, tile));
        invalid = far;
        invalid.view[2] = f32::NAN;
        assert!(!deps.outside_point_lights(&far, &invalid, tile));
        invalid = far;
        invalid.surface_to_world_y[0] = f32::MAX;
        assert!(!deps.outside_point_lights(&far, &invalid, tile));
        let mut ambient = far;
        ambient.ambient[3] = 0.5;
        assert!(!deps.outside_point_lights(&far, &ambient, tile));
        let mut off = far;
        off.meta[0] = 0;
        assert!(!deps.outside_point_lights(&far, &off, tile));
        deps.direct = 3;
        assert!(!deps.outside_point_lights(&far, &farther, tile));
        deps.direct = 1;
        deps.unbounded = true;
        assert!(!deps.outside_point_lights(&far, &farther, tile));
    }

    #[test]
    fn dependencies_follow_shader_eligibility_and_ambient_transitions() {
        let deps = LightingDependencies {
            direct: 1,
            lit: true,
            ..Default::default()
        };
        let mut lighting = GpuSceneLighting::default();
        lighting.meta = [1, 2, 0, 0];
        lighting.ambient = [1.0, 1.0, 1.0, 0.35];
        let before = deps.signature(&lighting);
        lighting.lights[1].position[0] = 30.0;
        assert_eq!(deps.signature(&lighting), before);
        lighting.lights[0].position[0] = 30.0;
        assert_ne!(deps.signature(&lighting), before);
        let before_camera = deps.signature(&lighting);
        lighting.view = [20., 30., 200., 1.];
        assert_ne!(
            deps.signature(&lighting),
            before_camera,
            "camera motion invalidates lit captures"
        );
        assert_eq!(LightingDependencies::default().signature(&lighting), 0);

        let ambient_only = LightingDependencies {
            direct: 0,
            lit: true,
            ..Default::default()
        };
        assert_eq!(ambient_only.signature(&lighting), 0);
        lighting.meta[2] = 1;
        let ambient = ambient_only.signature(&lighting);
        assert_ne!(ambient, 0);
        lighting.view = [0., 0., 1., 0.];
        assert_eq!(
            ambient_only.signature(&lighting),
            ambient,
            "ambient-only captures do not depend on the camera"
        );
        lighting.lights[0].position[0] = 60.0;
        assert_eq!(ambient_only.signature(&lighting), ambient);
        lighting.ambient[3] = 0.5;
        assert_ne!(ambient_only.signature(&lighting), ambient);
        lighting.meta[2] = 0;
        lighting.meta[1] = 0;
        assert_eq!(deps.signature(&lighting), 0, "last direct light removed");
        lighting.meta[1] = 2;
        lighting.meta[0] = 0;
        assert_eq!(deps.signature(&lighting), 0, "scene disabled");
    }
}
