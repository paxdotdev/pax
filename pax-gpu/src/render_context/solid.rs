//! Opaque triangle surfaces resolve mutual depth on GPU. The mixed-paint fallback
//! gives ordered planar paint the complement of each solid's front coverage.
use super::*;
use crate::render_backend::{data::GpuGradient, solid};
use pax_runtime_api::math::{Generic, Transform3};
use pax_runtime_api::mesh3::{OpaqueMeshDraw, OpaqueMeshPaint, ProjectedConvexMesh};

type Matrix = Transform3<Generic>;
type Polygon = Vec<[f64; 2]>;

pub(super) struct RetainedSolid {
    pub pose: Rc<ProjectedConvexMesh>,
    world: [f64; 16],
    projection_viewport: Option<kurbo::Rect>,
    color: Color,
    gradient: Option<Box<GpuGradient>>,
    pub material: Material,
    pub light_mask: u32,
    pub clip_stack: Vec<ClipReference>,
    pub z_index: i32,
    pub bounds: Box2D,
    pub resource: Option<solid::Resource>,
    // A new recording owns all inputs to the instance uniform. Depth ranges belong to draws.
    uniform_dirty: bool,
}

impl RetainedSolid {
    pub(super) fn hash_content(&self, hash: &mut DefaultHasher) {
        (Rc::as_ptr(&self.pose.mesh) as usize).hash(hash);
        for value in self
            .world
            .iter()
            .chain(self.pose.projection.matrix().iter())
            .chain(self.pose.projection.camera_clip_rows().iter().flatten())
        {
            value.to_bits().hash(hash);
        }
        self.projection_viewport
            .map(|r| [r.x0, r.y0, r.x1, r.y1].map(f64::to_bits))
            .hash(hash);
        self.pose.projection.clips_depth().hash(hash);
        bytemuck::bytes_of(&self.color.rgba).hash(hash);
        self.gradient.as_deref().map(bytemuck::bytes_of).hash(hash);
        bytemuck::bytes_of(&to_gpu_material(self.material)).hash(hash);
        self.light_mask.hash(hash);
    }
}

// Coverage ownership stays in the shared budget. This plan keeps only a weak
// dependency and the existing backend stencil identity, never another polygon cache.
pub(super) struct SolidClipPlan {
    coverage: std::rc::Weak<kurbo::BezPath>,
    clips: Vec<ClipDependency>,
    viewport: Box2D,
    tolerance: f32,
    clip_id: u32,
}

/// Qualification switch for comparing CPU deformation on the same solid draw path.
pub(super) const CPU_EXTRUSION: bool = option_env!("PAX_EXPERIMENT_CPU_EXTRUSION").is_some();

#[derive(PartialEq)]
enum ClipDependency {
    Scissor(ScissorRect),
    Stencil(u32, u64, [[f32; 2]; 3]),
    Alpha(u32),
}

fn clip_dependencies(clips: &[ClipReference], arena: &ClipArena) -> Vec<ClipDependency> {
    clips
        .iter()
        .map(|clip| match clip {
            ClipReference::Scissor(rect) => ClipDependency::Scissor(*rect),
            ClipReference::Alpha { owner } => ClipDependency::Alpha(*owner),
            ClipReference::Stencil { clip_id } => ClipDependency::Stencil(
                *clip_id,
                arena.entries[clip_id].geometry_signature,
                arena.slots[*clip_id as usize].transform,
            ),
        })
        .collect()
}

impl WgpuRenderer<'_> {
    /// Connects retained GPU paint to the same bounded coverage owner as native masks.
    pub fn set_node_coverage_context(
        &mut self,
        id: u32,
        context: pax_runtime_api::visibility::CoverageContext,
    ) {
        if self
            .coverage_chart
            .as_ref()
            .is_none_or(|chart| !Rc::ptr_eq(&chart.relations, &context.relations))
        {
            self.coverage_chart = Some(pax_runtime_api::visibility::RelationChart::new(
                context.relations.clone(),
            ));
            self.coverage_nodes.clear();
        }
        self.coverage_nodes.insert(id, context);
    }

    /// Retains immutable topology; pose/material changes update only uniforms.
    pub fn draw_convex_mesh(&mut self, draw: &OpaqueMeshDraw, color: Color, material: Material) {
        let viewport = self.viewport_bounds();
        let Some(pending) = &mut self.current_node else {
            return;
        };
        // Surface transparency remains separate from whole-assembly fading.
        if self
            .clip_stack
            .iter()
            .any(|c| matches!(c, ClipReference::Alpha { .. }))
        {
            return;
        }
        let t = self.transform_stack[0].to_array();
        let projection = draw
            .surface
            .post_mapping(kurbo::Affine::new(t.map(f64::from)).into());
        let capture = !self.source_recordings.is_empty();
        #[cfg(feature = "shaders")]
        let capture = capture || self.effect_nodes.contains_key(&pending.id);
        // Captures can sample outside this tile (feather/filter halos). Keep the
        // source mesh's full clipped projection until the capture domain is known.
        let projection_viewport = (!capture).then(|| {
            kurbo::Rect::new(
                viewport.min.x as f64,
                viewport.min.y as f64,
                viewport.max.x as f64,
                viewport.max.y as f64,
            )
        });
        // Paint-only updates reuse coverage, but camera clipping and the tile
        // viewport are part of the pose identity even if world geometry is fixed.
        let retained_pose = self.scene.get(&pending.id).and_then(|node| match node {
            RetainedNode::Solid(s)
                if Rc::ptr_eq(&s.pose.mesh, &draw.mesh)
                    && s.pose.projection == projection
                    && s.projection_viewport == projection_viewport =>
            {
                Some(s.pose.clone())
            }
            _ => None,
        });
        let pose =
            retained_pose.unwrap_or_else(|| draw.mesh.projected(projection, projection_viewport));
        let bounds = match pose.conservative_coverage_bounds() {
            Some(r) => Box2D::new(
                point(r.x0 as f32, r.y0 as f32),
                point(r.x1 as f32, r.y1 as f32),
            ),
            // A capture can sample outside the tile, including the finite
            // surface remaining after clipping at a projective horizon.
            None => Box2D::from_points(
                pose.silhouette()
                    .into_iter()
                    .map(|[x, y]| point(x as f32, y as f32)),
            ),
        };
        let gradient = match &draw.paint {
            OpaqueMeshPaint::Solid(_) => None,
            OpaqueMeshPaint::LinearGradient(g) => {
                let mut paint = GpuGradient {
                    position: g.origin,
                    main_axis: g.axis,
                    stop_count: g.stops().len() as u32,
                    ..Default::default()
                };
                for (i, (distance, color)) in g.stops().iter().enumerate() {
                    paint.stops[i] = *distance;
                    paint.colors[i] = color.to_rgba_0_1().map(|v| v as f32);
                }
                Some(Box::new(paint))
            }
        };
        pending.kind = PendingNodeKind::Solid(RetainedSolid {
            pose,
            world: draw.world,
            projection_viewport,
            color,
            gradient,
            material,
            light_mask: pending.light_mask,
            clip_stack: self.clip_stack.clone(),
            z_index: pending.z_index,
            bounds,
            resource: None,
            uniform_dirty: true,
        });
    }

    pub(super) fn prepare_solid_resources(&mut self, solids: &[u32], min: f64, max: f64) {
        let Some(first) = solids.first() else { return };
        let RetainedNode::Solid(first) = &self.scene[first] else {
            unreachable!()
        };
        let range = self.render_backend.solid_depth_range(
            first.resource.as_ref(),
            [min as f32, max as f32, (1. / (max - min)) as f32, 0.],
        );
        let mut pages = Vec::new();
        for id in solids {
            let RetainedNode::Solid(s) = self.scene.get_mut(id).unwrap() else {
                unreachable!()
            };
            let retained = s.resource.is_some();
            let resource = s.resource.get_or_insert_with(|| {
                let mesh = if CPU_EXTRUSION {
                    s.pose.mesh.baked()
                } else {
                    s.pose.mesh.clone()
                };
                let (resource, bytes) = self.render_backend.create_solid(&mesh, &range);
                self.resource_churn_stats.solid_geometry_upload_bytes += bytes as u64;
                resource
            });
            resource.set_depth_range(&range);
            if !std::mem::take(&mut s.uniform_dirty) {
                continue;
            }
            let inverse = Matrix::new(s.world).try_inverse().unwrap().coeffs();
            let profile = s
                .pose
                .mesh
                .extrusion_parameters()
                .filter(|_| !CPU_EXTRUSION);
            let uniform = solid::Uniform {
                world: std::array::from_fn(|c| std::array::from_fn(|r| s.world[c * 4 + r] as f32)),
                surface: std::array::from_fn(|c| {
                    std::array::from_fn(|r| s.pose.projection.matrix()[c * 4 + r] as f32)
                }),
                camera_clip: s
                    .pose
                    .projection
                    .camera_clip_rows()
                    .map(|row| row.map(|v| v as f32)),
                normal: std::array::from_fn(|c| {
                    std::array::from_fn(|r| if r < 3 { inverse[r * 4 + c] as f32 } else { 0. })
                }),
                color: s.color.rgba,
                material: to_gpu_material(s.material),
                profile: profile.copied().unwrap_or([[0.; 4]; 8]),
                lights: [
                    s.light_mask,
                    u32::from(s.pose.projection.clips_depth()),
                    u32::from(profile.is_some()),
                    u32::from(s.gradient.is_some()),
                ],
            };
            if resource.stage(uniform, s.gradient.as_deref(), &mut pages) && retained {
                self.resource_churn_stats.solid_uniform_updates += 1;
            }
        }
        self.render_backend.upload_solid_instances(pages);
    }

    pub(super) fn prepare_and_draw_solids(&mut self) {
        self.spatial.solid_clips.clear();
        let solids: Vec<_> = self
            .sorted_nodes
            .iter()
            .filter(|(_, id)| self.belongs_to_draw_domain(*id))
            .filter_map(|(_, id)| matches!(&self.scene[id], RetainedNode::Solid(_)).then_some(*id))
            .collect();
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for id in &solids {
            let RetainedNode::Solid(s) = &self.scene[id] else {
                unreachable!()
            };
            if let Some([low, high]) = s.pose.depth_bounds() {
                min = min.min(low);
                max = max.max(high);
            }
        }
        // One frame-wide mapping keeps the hardware depth comparison meaningful
        // between separately retained meshes; padding avoids near/far clipping.
        min -= 1.;
        max += 1.;
        if !min.is_finite() || !max.is_finite() {
            min = -1.;
            max = 1.;
        }
        self.prepare_solid_resources(&solids, min, max);
        // All states in a fade use the same world-depth mapping and uniforms.
        let solids: Vec<_> = solids
            .into_iter()
            .filter(|id| !self.spatial.hidden.contains(id))
            .collect();
        let mut keys = Vec::new();
        let viewport = self.viewport_bounds();
        let planar = self.visible_main_nodes();
        // Mask intersections commute. Try large occluders first without changing
        // the mesh draw order or the shared depth range used by fade captures.
        let mut occluders: Vec<_> = solids
            .iter()
            .filter_map(|id| {
                self.scene[id]
                    .bounds()
                    .intersection(&viewport)
                    .map(|b| (*id, b))
            })
            .collect();
        occluders.sort_by(|(_, a), (_, b)| b.area().total_cmp(&a.area()));
        let [dx, dy] = self.render_backend.globals.dpr;
        // Include a device pixel for rasterization and f32 rounding at the chart origin.
        let chart_extent = [
            viewport.min.x,
            viewport.min.y,
            viewport.max.x,
            viewport.max.y,
        ]
        .into_iter()
        .map(f32::abs)
        .fold(0., f32::max);
        let sample_margin = dx.min(dy).recip() + 8. * f32::EPSILON * chart_extent;
        // Standalone renderer users have no runtime facade. They use the same
        // bounded service, scoped to this renderer rather than per mesh/pose.
        if !solids.is_empty() && self.coverage_chart.is_none() {
            self.coverage_chart = Some(pax_runtime_api::visibility::RelationChart::new(Rc::new(
                RefCell::new(Default::default()),
            )));
        }
        // Lyon can reuse its sweep buffers across the masks in this submission.
        let mut tessellator = FillTessellator::new();
        for id in planar {
            let plane = self.depth_planes.get(&id).copied().unwrap_or_default();
            let receiver_bounds = match &self.scene[&id] {
                #[cfg(feature = "shaders")]
                RetainedNode::Effect(effect) => effect.paint_bounds,
                node => node.bounds(),
            };
            let raster_bounds = Some(ScissorRect {
                min_x: receiver_bounds.min.x,
                min_y: receiver_bounds.min.y,
                max_x: receiver_bounds.max.x,
                max_y: receiver_bounds.max.y,
            });
            #[cfg(test)]
            let raster_bounds = raster_bounds.filter(|_| !self.full_tile_solid_masks);
            let mut outside_first_mask = None;
            for (solid_id, solid_bounds) in &occluders {
                if receiver_bounds.intersection(solid_bounds).is_none() {
                    continue;
                }
                let first = self
                    .spatial
                    .solid_clips
                    .get(&id)
                    .and_then(|clips| clips.first());
                #[cfg(test)]
                let first = first.filter(|_| !self.full_tile_solid_masks);
                if let Some(ClipReference::Stencil { clip_id }) = first {
                    // The inverse clip's actual triangles include every camera cut and
                    // hard clip. Only their samples can reach the receiver. A solid
                    // missing all of them cannot further restrict this intersection.
                    let remaining = outside_first_mask.get_or_insert_with(|| {
                        solid_mask_regions(
                            &self.clip_arena.entries[clip_id].geometry,
                            sample_margin,
                        )
                    });
                    if !remaining.iter().any(|r| boxes_intersect(r, solid_bounds)) {
                        continue;
                    }
                }
                let RetainedNode::Solid(s) = &self.scene[solid_id] else {
                    unreachable!()
                };
                let chart = self.coverage_chart.as_ref().unwrap();
                let receiver = self.coverage_nodes.get(&id);
                let occluder = self.coverage_nodes.get(solid_id);
                let coverage = chart.relations.borrow_mut().front_coverage(
                    pax_runtime_api::visibility::RelationKey {
                        occluder: occluder.map_or((*solid_id, 0), |c| c.node),
                        support: receiver.map_or((id, 0), |c| c.support),
                        domain: receiver.map_or(0, |c| c.domain),
                        chart: chart.id,
                    },
                    &s.pose,
                    plane,
                );
                // Empty relations are cached too. Reject them before allocating
                // clip dependencies or counting backend stencil preparation.
                if coverage.elements().is_empty() {
                    continue;
                }
                let key = ClipArenaKey::SolidOcclusion(self.spatial.namespace, id, *solid_id);
                let clips = clip_dependencies(&s.clip_stack, &self.clip_arena);
                if let Some(plan) = self.spatial.solid_clip_plans.get(&key) {
                    if plan.coverage.ptr_eq(&Rc::downgrade(&coverage))
                        && plan.clips == clips
                        && plan.viewport == viewport
                        && plan.tolerance == self.tolerance
                        && self.clip_arena.key_to_id.get(&key) == Some(&plan.clip_id)
                    {
                        // Coplanar leaves can move without changing the shared front contour.
                        self.clip_arena
                            .entries
                            .get_mut(&plan.clip_id)
                            .unwrap()
                            .raster_bounds = raster_bounds;
                        keys.push(key);
                        self.spatial.solid_clips.entry(id).or_default().push(
                            ClipReference::Stencil {
                                clip_id: plan.clip_id,
                            },
                        );
                        self.resource_churn_stats.solid_clip_reuses += 1;
                        continue;
                    }
                }
                self.resource_churn_stats.solid_clip_preparations += 1;
                let contours = coverage_contours(&coverage);
                if contours.is_empty() {
                    continue;
                }
                // Union overlapping front/back triangles before reversing them
                // into holes. Otherwise overlapping holes become visible again.
                let fronts = if contours.len() == 1 {
                    contours
                } else {
                    let mut union = Path::builder();
                    for contour in &contours {
                        append_polygon(&mut union, contour);
                    }
                    let geometry =
                        tessellate_clip_with(&mut tessellator, &union.build(), self.tolerance);
                    geometry
                        .indices
                        .chunks_exact(3)
                        .map(|indices| {
                            let mut polygon: Polygon = indices
                                .iter()
                                .map(|i| geometry.vertices[*i as usize].position.map(f64::from))
                                .collect();
                            if cross(polygon[0], polygon[1], polygon[2]) < 0. {
                                polygon.reverse();
                            }
                            polygon
                        })
                        .collect()
                };
                let pieces: Vec<_> = fronts
                    .into_iter()
                    .flat_map(|front| clipped_coverage(front, &s.clip_stack, &self.clip_arena))
                    .collect();
                if pieces.is_empty() {
                    continue;
                }
                let path = inverse_solid_mask(viewport, pieces, sample_margin);
                let geometry = tessellate_clip_with(&mut tessellator, &path, self.tolerance);
                let signature = hash_clip_geometry(&geometry);
                if let Some((key, clip_id, _)) =
                    self.clip_arena
                        .sync_key(key, signature, geometry, Transform2D::identity())
                {
                    self.clip_arena
                        .entries
                        .get_mut(&clip_id)
                        .unwrap()
                        .raster_bounds = raster_bounds;
                    self.spatial.solid_clip_plans.insert(
                        key,
                        SolidClipPlan {
                            coverage: Rc::downgrade(&coverage),
                            clips,
                            viewport,
                            tolerance: self.tolerance,
                            clip_id,
                        },
                    );
                    keys.push(key);
                    self.spatial
                        .solid_clips
                        .entry(id)
                        .or_default()
                        .push(ClipReference::Stencil { clip_id });
                }
            }
        }
        let stale: Vec<_> = self
            .spatial
            .solid_clip_keys
            .iter()
            .filter(|k| !keys.contains(k))
            .copied()
            .collect();
        self.clip_arena.release_keys(&stale);
        self.spatial
            .solid_clip_plans
            .retain(|key, _| keys.contains(key));
        self.spatial.solid_clip_keys = keys;
        self.clip_arena.flush_to_gpu(&mut self.render_backend);
        if !solids.is_empty() {
            self.render_backend.clear_solid_depth();
            self.draw_retained_nodes(&solids, false);
        }
    }
}

fn solid_mask_regions(geometry: &VertexBuffers<stencil::Vertex, u32>, margin: f32) -> Vec<Box2D> {
    // Bound the cost of each rejection even for a finely tessellated clip.
    // Grouping triangles or padding by a sample can only keep extra candidates.
    const MAX_REGIONS: usize = 32;
    let per_region = 3 * geometry.indices.len().div_ceil(3 * MAX_REGIONS).max(1);
    geometry
        .indices
        .chunks(per_region)
        .map(|indices| {
            let bounds = Box2D::from_points(indices.iter().map(|&i| {
                let [x, y] = geometry.vertices[i as usize].position;
                point(x, y)
            }));
            expand_box(bounds, margin)
        })
        .collect()
}

fn inverse_solid_mask(viewport: Box2D, pieces: Vec<Polygon>, sample_margin: f32) -> Path {
    // The attachment clips rasterization to the tile. Enclose both the tile and
    // the holes so nearly coincident mesh and tile edges never enter the fill
    // tessellator as overlapping boundaries of the exterior and a hole.
    let enclosed = Box2D::from_points(
        pieces
            .iter()
            .flatten()
            .map(|p| point(p[0] as f32, p[1] as f32))
            .chain([viewport.min, viewport.max]),
    );
    let mut path = Path::builder();
    path.add_rectangle(
        &expand_box(enclosed, sample_margin),
        lyon::path::Winding::Positive,
    );
    for mut hole in pieces {
        hole.reverse();
        append_polygon(&mut path, &hole);
    }
    path.build()
}

fn append_polygon(builder: &mut lyon::path::path::Builder, p: &[[f64; 2]]) {
    if p.len() < 3 {
        return;
    }
    builder.begin(point(p[0][0] as f32, p[0][1] as f32));
    for p in &p[1..] {
        builder.line_to(point(p[0] as f32, p[1] as f32));
    }
    builder.close();
}
// Stencil tessellation is a disjoint triangle covering, including concave paths
// and holes. Intersecting each piece preserves that covering without convexifying
// the mask, and therefore produces valid non-overlapping inverse-clip holes.
fn clipped_coverage(front: Polygon, clips: &[ClipReference], arena: &ClipArena) -> Vec<Polygon> {
    let mut pieces = vec![front];
    for clip in clips {
        let cutters: Vec<Polygon> = match clip {
            ClipReference::Alpha { .. } => return Vec::new(),
            ClipReference::Scissor(r) => vec![vec![
                [r.min_x as f64, r.min_y as f64],
                [r.max_x as f64, r.min_y as f64],
                [r.max_x as f64, r.max_y as f64],
                [r.min_x as f64, r.max_y as f64],
            ]],
            ClipReference::Stencil { clip_id } => {
                let entry = &arena.entries[clip_id];
                let t = arena.slots[*clip_id as usize].transform;
                entry
                    .geometry
                    .indices
                    .chunks_exact(3)
                    .map(|tri| {
                        let mut p: Polygon = tri
                            .iter()
                            .map(|&i| {
                                let p = entry.geometry.vertices[i as usize].position;
                                [
                                    (t[0][0] * p[0] + t[1][0] * p[1] + t[2][0]) as f64,
                                    (t[0][1] * p[0] + t[1][1] * p[1] + t[2][1]) as f64,
                                ]
                            })
                            .collect();
                        if cross(p[0], p[1], p[2]) < 0. {
                            p.reverse();
                        }
                        p
                    })
                    .collect()
            }
        };
        pieces = pieces
            .into_iter()
            .flat_map(|p| {
                cutters.iter().filter_map(move |c| {
                    let p = intersect(&p, c);
                    (p.len() >= 3).then_some(p)
                })
            })
            .collect();
    }
    pieces
}
fn cross(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
fn intersect(p: &Polygon, cutter: &Polygon) -> Polygon {
    let mut p = p.clone();
    for i in 0..cutter.len() {
        let (a, b) = (cutter[i], cutter[(i + 1) % cutter.len()]);
        let mut out = Vec::new();
        for j in 0..p.len() {
            let (u, v) = (p[j], p[(j + 1) % p.len()]);
            let du = cross(a, b, u);
            let dv = cross(a, b, v);
            if du >= 0. {
                out.push(u);
            }
            if (du >= 0.) != (dv >= 0.) {
                let t = du / (du - dv);
                out.push([u[0] + t * (v[0] - u[0]), u[1] + t * (v[1] - u[1])]);
            }
        }
        p = out;
    }
    p
}

// Shared coverage is a nonzero union of closed linear contours. Keep the
// triangle union here: stencil tessellation and inverse holes are GPU policy.
fn coverage_contours(path: &kurbo::BezPath) -> Vec<Polygon> {
    let mut result = Vec::new();
    let mut contour = Vec::new();
    for element in path.elements() {
        match element {
            kurbo::PathEl::MoveTo(p) | kurbo::PathEl::LineTo(p) => contour.push([p.x, p.y]),
            kurbo::PathEl::ClosePath => result.push(std::mem::take(&mut contour)),
            _ => unreachable!("solid coverage contains only linear contours"),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_solid_mask_keeps_clipped_faces_opaque_at_tile_edge() {
        // Two projected faces meet the left tile edge from opposite sides of
        // zero after clipping. The background must not paint across either face.
        let epsilon = 2f64.powi(-45);
        let faces = vec![
            vec![[-epsilon, 440.], [-epsilon, 400.], [500., 400.]],
            vec![[epsilon, 440.], [500., 400.], [500., 402.]],
        ];
        let viewport = Box2D::new(point(0., 0.), point(808., 1152.));
        let path = inverse_solid_mask(viewport, faces, 0.5);
        let geometry = tessellate_clip_geometry(&path, 0.1);
        let paints = |sample| {
            geometry.indices.chunks_exact(3).any(|tri| {
                let [a, b, c] = std::array::from_fn(|i| {
                    geometry.vertices[tri[i] as usize].position.map(f64::from)
                });
                let edges = [
                    cross(a, b, sample),
                    cross(b, c, sample),
                    cross(c, a, sample),
                ];
                edges.iter().all(|v| *v > 0.) || edges.iter().all(|v| *v < 0.)
            })
        };
        assert!(!paints([77., 404.]));
        assert!(!paints([100., 420.]));
        assert!(paints([77., 399.]));
        assert!(paints([501., 404.]));
    }
}
