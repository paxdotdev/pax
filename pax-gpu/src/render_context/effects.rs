//! Effect boundaries retain the original scene draws for source caching and native geometry.
use super::*;
use crate::render_backend::capture::CaptureKey;
use pax_runtime_api::{math::ProjectedPlane, ShaderEffect};

// Backdrop inputs are a dependency of this flush, never an ownership transfer.
// Their ordinary draws must still be visible outside the effect.
#[derive(Default)]
pub(super) struct EffectPlan {
    pub(super) backdrops: HashMap<u32, Vec<u32>>,
    pub(super) margins: HashMap<u32, f32>,
}

pub(super) struct EffectCapture {
    pub(super) effect: ShaderEffect,
    parameters: Vec<Vec<u8>>,
    recipe_signature: u64,
    projection: ProjectedPlane,
    layout: Box2D,
    local_bounds: kurbo::Rect,
    children: Vec<u32>,
    pub(super) shared_sources: bool,
    pub(super) signature: u64,
}
impl EffectCapture {
    pub(super) fn sampled_children(&self) -> &[u32] {
        if self.effect.program.samples_subtree() {
            &self.children
        } else {
            &[]
        }
    }
}

pub(super) struct EffectRecording {
    clips: Vec<ClipReference>,
    saves: Vec<SceneStateSave>,
    pub(super) owner: u32,
    new_local_source: bool,
    pub(super) check_damage_after_replay: bool,
    #[cfg(feature = "3d")]
    pub(super) previous_depth: Option<pax_runtime_api::DepthPlane>,
}
pub(super) struct EffectNode {
    pub(super) id: u32,
    pub(super) visible: bool,
    pub(super) z_index: i32,
    pub(super) bounds: Box2D,
    #[cfg(feature = "3d")]
    pub(super) paint_bounds: Box2D,
    pub(super) clip_stack: Vec<ClipReference>,
}

impl WgpuRenderer<'_> {
    #[cfg(test)]
    pub(crate) fn effect_source_domain_entries(&self) -> u64 {
        self.render_backend.source_domain_entries
    }

    /// Start a GPU-only filter boundary. A true return requests an initial source replay.
    /// Use an empty child list for a backdrop sampling the preceding canvas draws.
    /// Available with the opt-in `shaders` Cargo feature.
    pub fn begin_shader_effect(
        &mut self,
        id: u32,
        z: i32,
        effect: &ShaderEffect,
        transform: Transform2D,
        size: (f64, f64),
        scopes: &[OpacityScope],
        children: &[u32],
    ) -> bool {
        self.begin_projected_shader_effect(
            id,
            z,
            effect,
            ProjectedPlane::affine(kurbo_affine(transform)),
            size,
            scopes,
            children,
        )
    }

    /// Starts an effect whose local sampling coordinates follow a camera projection.
    pub fn begin_projected_shader_effect(
        &mut self,
        id: u32,
        z: i32,
        effect: &ShaderEffect,
        projection: ProjectedPlane,
        size: (f64, f64),
        scopes: &[OpacityScope],
        children: &[u32],
    ) -> bool {
        assert!(
            children.is_empty() || !effect.program.samples_backdrop(),
            "a backdrop must be a leaf draw; paint foreground content as siblings"
        );
        let parameters = effect
            .encode_parameters()
            .unwrap_or_else(|e| panic!("shader effect {}: {e}", effect.program.label));
        // This key is private to the live renderer. The program has a static
        // lifetime, so its address identifies all immutable passes and their WGSL.
        let mut recipe = DefaultHasher::new();
        std::ptr::hash(effect.program, &mut recipe);
        parameters.hash(&mut recipe);
        effect.lighting.is_some().hash(&mut recipe);
        if let Some(lighting) = effect.lighting {
            let frame = lighting.surface;
            for vector in [frame.origin, frame.tangent_x, frame.tangent_y, frame.normal] {
                vector.map(f32::to_bits).hash(&mut recipe);
            }
            lighting.light_mask.hash(&mut recipe);
        }
        let recipe_signature = recipe.finish();
        assert!(
            self.current_node.is_none() && self.source_recordings.is_empty(),
            "shader effects cannot be used as detached mask sources"
        );
        let projection = projection.post_affine(kurbo_affine(self.current_transform()));
        #[cfg(feature = "3d")]
        let previous_depth = {
            // The filter resolves its children into an image. Outside geometry
            // intersects that image's container plane, not the source fragments.
            // This projection already includes the tile's base transform.
            let previous = self.depth_planes.get(&id).copied();
            if let Some(mut plane) = projection.depth_plane() {
                plane.presentation_layer = previous.map_or(0, |p| p.presentation_layer);
                self.depth_planes.insert(id, plane);
            } else {
                self.depth_planes.remove(&id);
            }
            previous
        };
        let local = kurbo::Rect::new(0., 0., size.0, size.1);
        let layout = projected_box(
            Box2D::new(point(0., 0.), point(size.0 as f32, size.1 as f32)),
            projection,
        );
        let old = self.effect_captures.get(&id);
        let replay = old.is_none_or(|old| old.children != children || old.projection != projection);
        let signature = old.map_or(0, |e| e.signature);
        let clips = std::mem::take(&mut self.clip_stack);
        // The last flush tested the full sampling domain, including overflowing
        // descendants and ancestor filter halos. Parameter edits alone cannot
        // bring a culled output onto the tile. A source expanding its extent can.
        let redraw = match (self.scene.get(&id), old) {
            (Some(RetainedNode::Effect(node)), Some(old)) => {
                replay
                    || old.local_bounds != local
                    || old.effect.outset != effect.outset
                    || !std::ptr::eq(old.effect.program, effect.program)
                    || node.z_index != z
                    || node.clip_stack != clips
                    || (node.visible && old.recipe_signature != recipe_signature)
            }
            _ => true,
        };
        // A private, culled root can move or resize, and its children can animate
        // beyond the layout. Check the full sampling domain at the end.
        let check_damage_after_replay = !self.scene_dirty
            && self.effect_recordings.is_empty()
            && !self.effect_nodes.contains_key(&id)
            && !self.source_nodes.contains_key(&id)
            && match (old, self.scene.get(&id)) {
                // A newly mounted filter may have no children until the
                // next tick. Only defer brand-new, privately owned content.
                (None, None) => self.can_defer_new_effect_sources(id, children),
                (Some(old), Some(RetainedNode::Effect(node)))
                    if !node.visible && !old.shared_sources =>
                {
                    if old.children != children {
                        // Mount can enumerate children before their first
                        // drawing. Do not hide a change in ownership of ink
                        // that has already been recorded.
                        self.can_defer_new_effect_sources(id, &old.children)
                            && self.can_defer_new_effect_sources(id, children)
                    } else {
                        (old.projection != projection
                            || old.local_bounds != local
                            || (!redraw && !old.sampled_children().is_empty()))
                            && children.iter().all(|child| {
                                self.effect_nodes.get(child) == Some(&id)
                                    && !self.effect_captures.contains_key(child)
                            })
                    }
                }
                _ => false,
            }
            && !self.has_backdrop_consumer(id);
        let mut shared_sources = old.is_some_and(|capture| capture.shared_sources);
        if old.is_none_or(|capture| capture.children != children)
            || children
                .iter()
                .any(|child| self.effect_nodes.get(child) != Some(&id))
        {
            self.effect_nodes.retain(|_, owner| *owner != id);
            for child in children {
                self.effect_nodes.insert(*child, id);
            }
            // The inverse map loses a retired drawing's owner. A retained filter
            // can still sample the reused ID. Check all consumers on membership
            // changes, leaving steady-state replays independent of other filters.
            for (&other, capture) in &mut self.effect_captures {
                if other != id
                    && capture
                        .children
                        .iter()
                        .any(|child| self.effect_nodes.get(child) == Some(&id))
                {
                    capture.shared_sources = true;
                    shared_sources = true;
                }
            }
        }
        let check_damage_after_replay = check_damage_after_replay && !shared_sources;
        self.lighting_dependencies = None;
        self.effect_captures.insert(
            id,
            EffectCapture {
                effect: effect.clone(),
                parameters,
                recipe_signature,
                projection,
                layout,
                local_bounds: local,
                children: children.to_vec(),
                shared_sources,
                signature,
            },
        );
        if redraw {
            self.scene.insert(
                id,
                RetainedNode::Effect(EffectNode {
                    id,
                    visible: false,
                    z_index: z,
                    bounds: layout,
                    #[cfg(feature = "3d")]
                    paint_bounds: layout,
                    clip_stack: clips.clone(),
                }),
            );
            self.order_dirty = true;
            self.scene_dirty |= !check_damage_after_replay;
        }
        self.effect_recordings.push(EffectRecording {
            clips,
            saves: std::mem::take(&mut self.saves),
            owner: id,
            new_local_source: false,
            check_damage_after_replay,
            #[cfg(feature = "3d")]
            previous_depth,
        });
        self.set_node_opacity_scopes(id, scopes);
        replay
    }

    /// Finish the GPU-only filter boundary. Requires the `shaders` Cargo feature.
    pub fn end_shader_effect(&mut self) {
        assert!(
            self.current_node.is_none(),
            "effect descendants must finish their draw"
        );
        let saved = self
            .effect_recordings
            .pop()
            .expect("balanced shader effect");
        if saved.check_damage_after_replay && !self.scene_dirty {
            let support = self.effect_support(saved.owner);
            let bounds = self.effect_output_bounds(saved.owner, support);
            // Only a new or previously culled private root reaches this check.
            // A visible root crossing zero must still clear its old pixels.
            // If the sampling domain is unknown, leave culling to normal replay.
            self.scene_dirty = !self.has_zero_opacity_scope(saved.owner)
                && self
                    .effect_sampling_domain(support + self.effect_guard())
                    .is_none_or(|(viewport, _)| boxes_intersect(&bounds, &viewport));
            if let Some(RetainedNode::Effect(node)) = self.scene.get_mut(&saved.owner) {
                node.bounds = bounds;
            }
        }
        #[cfg(feature = "3d")]
        if !saved.check_damage_after_replay {
            // The runtime can replace the inferred plane with the owner's explicit
            // presentation plane while recording. Only the final plane is drawn.
            self.scene_dirty |=
                self.depth_planes.get(&saved.owner).copied() != saved.previous_depth;
        }
        self.clip_stack = saved.clips;
        self.saves = saved.saves;
    }

    // A filter can precede its children by several ticks. Latch the first
    // local insertion during this replay, independent of enumeration order.
    pub(super) fn note_new_effect_source(&mut self, source: u32, path: &RetainedVectorNode) {
        let recording = &self.effect_recordings[0];
        let owner = recording.owner;
        if recording.new_local_source
            || self.effect_nodes.get(&source) != Some(&owner)
            || self.source_nodes.contains_key(&source)
            || path.buffers.geometry.indices.is_empty()
            || !matches!(path.buffers.colors.as_slice(), [paint] if paint.color[3] > 0.)
        {
            return;
        }
        // A gradient and a solid can share bounds but only the solid
        // contributes a color entry. Require one unambiguous primitive.
        let [primitive] = path.buffers.primitives.as_slice() else {
            return;
        };
        let [start, end, enabled, _] = primitive.draw_range;
        if (enabled > 0.5 && start >= end)
            || path.buffers.transforms[primitive.transform_id as usize].opacity <= 0.
        {
            return;
        }
        let Some(capture) = self.effect_captures.get(&owner) else {
            return;
        };
        if capture.sampled_children().is_empty() {
            return;
        }
        // The sampling domain extends past the edge to avoid seams. Only
        // output inside the actual viewport should earn a neighbor repaint.
        let Some(mut ink) = self
            .viewport_bounds()
            .intersection(&capture.layout)
            .and_then(|viewport| viewport.intersection(&path.bounds))
        else {
            return;
        };
        const LIMIT: usize = 8;
        for (id, clips) in [(owner, &recording.clips), (source, &path.clip_stack)] {
            if clips.len() > LIMIT
                || self.opacity_scopes.get(&id).is_some_and(|scopes| {
                    scopes.len() > LIMIT || scopes.iter().any(|scope| scope.opacity <= 0.)
                })
            {
                return;
            }
            for clip in clips {
                let ClipReference::Scissor(rect) = clip else {
                    return;
                };
                let Some(clipped) = ink.intersection(&Box2D::new(
                    point(rect.min_x, rect.min_y),
                    point(rect.max_x, rect.max_y),
                )) else {
                    return;
                };
                ink = clipped;
            }
        }
        self.effect_recordings[0].new_local_source = true;
    }

    /// Report new local ink for scheduling only. Normal rendering owns all culling.
    #[doc(hidden)]
    pub fn end_shader_effect_for_neighbor(&mut self) -> bool {
        let recording = self
            .effect_recordings
            .last()
            .expect("balanced shader effect");
        let owner = recording.owner;
        let local = recording.new_local_source
            && !self.effect_nodes.contains_key(&owner)
            && !self.source_nodes.contains_key(&owner)
            && self
                .effect_captures
                .get(&owner)
                .is_some_and(|capture| !capture.shared_sources);
        self.end_shader_effect();
        local && self.pending_repaint()
    }

    // The last flush excluded this output from the tile. Removing a filter
    // with children can expose them as ordinary draws, even for a program
    // that samples only solid colors. A final mask or stencil receiver
    // also needs a flush to release the clip's GPU resources.
    pub(super) fn culled_leaf_effect(&self, id: u32) -> bool {
        let Some(RetainedNode::Effect(node)) = self.scene.get(&id) else {
            return false;
        };
        !node.visible
            && node
                .clip_stack
                .iter()
                .all(|clip| matches!(clip, ClipReference::Scissor(_)))
            && self
                .effect_captures
                .get(&id)
                .is_some_and(|capture| capture.children.is_empty() && !capture.shared_sources)
            && !self.effect_nodes.contains_key(&id)
            && !self.clip_owner_keys.contains_key(&id)
            && !self.source_captures.contains_key(&id)
            && !self.sampled_outside_viewport(id)
    }

    fn has_zero_opacity_scope(&self, id: u32) -> bool {
        self.opacity_scopes
            .get(&id)
            .is_some_and(|scopes| scopes.iter().any(|scope| scope.opacity == 0.))
    }

    fn can_defer_new_effect_sources(&self, owner: u32, children: &[u32]) -> bool {
        self.output_revision() != 0
            && children.iter().all(|id| {
                !self.scene.contains_key(id)
                    && self
                        .effect_nodes
                        .get(id)
                        .is_none_or(|previous| *previous == owner)
                    && !self.effect_captures.contains_key(id)
                    && !self.source_nodes.contains_key(id)
                    && !self.clip_owner_keys.contains_key(id)
            })
    }

    pub(super) fn defers_effect_source_damage(&self, id: u32) -> bool {
        self.effect_recordings.last().is_some_and(|recording| {
            recording.check_damage_after_replay
                && self.effect_nodes.get(&id) == Some(&recording.owner)
                && !self.source_nodes.contains_key(&id)
        })
    }

    pub(super) fn culled_effect_contains_source(
        &self,
        id: u32,
        previous: Box2D,
        updated: Box2D,
    ) -> bool {
        let Some(owner) = self.effect_nodes.get(&id) else {
            return false;
        };
        // A detached mask can feed several independent visible consumers.
        if self.source_nodes.contains_key(&id) {
            return false;
        }
        let Some(RetainedNode::Effect(node)) = self.scene.get(owner) else {
            return false;
        };
        if node.visible {
            return false;
        }
        if self.effect_recordings.last().is_some_and(|recording| {
            recording.owner == *owner && recording.check_damage_after_replay
        }) {
            return true;
        }
        let capture = &self.effect_captures[owner];
        if capture.shared_sources {
            return false;
        }
        // The last flush tested the layout, overflowing sources and all ancestor
        // filter halos. An unchanged extent cannot increase that sampling domain.
        // An unprojected affine filter also has constant support everywhere, so
        // its source can move freely inside the layout already included in it.
        previous == updated
            || (capture.layout.contains_box(&updated)
                && (capture.effect.outset == 0.
                    || (!capture.projection.clips_depth()
                        && capture.projection.mapping().as_affine().is_some())))
    }

    fn effect_support(&self, id: u32) -> f32 {
        let capture = &self.effect_captures[&id];
        if capture.effect.outset == 0. {
            return 0.;
        }
        let Some(inverse) = capture.projection.mapping().inverse() else {
            return 0.;
        };
        let inverse = ProjectedPlane::affine(kurbo::Affine::IDENTITY).post_mapping(inverse);
        let local = capture
            .sampled_children()
            .iter()
            .filter_map(|id| self.scene.get(id))
            .map(|node| node.bounds())
            .filter_map(|b| {
                inverse.coverage(
                    kurbo::Rect::new(
                        b.min.x as f64,
                        b.min.y as f64,
                        b.max.x as f64,
                        b.max.y as f64,
                    ),
                    None,
                )
            })
            .fold(capture.local_bounds, |a, b| a.union(b));
        // Include overflowing children and the full local sampling halo. Near-plane
        // magnification is bounded before allocation, never sampled only at the center.
        (capture
            .projection
            .magnification_bound(
                local.inflate(capture.effect.outset, capture.effect.outset),
                None,
            )
            .unwrap_or(0.)
            * capture.effect.outset
            * std::f64::consts::SQRT_2) as f32
    }

    // Damage checks can run during replacement, before the new z or bounds have
    // been installed. Keep off-tile changes in a backdrop's draw domain alive.
    pub(super) fn has_backdrop_consumer(&self, id: u32) -> bool {
        self.effect_captures.iter().any(|(&owner, capture)| {
            owner != id
                && capture.effect.program.samples_backdrop()
                && self.effect_nodes.get(&owner) == self.effect_nodes.get(&id)
        })
    }

    // Match draw_spatial_scene: a fixed overlay or transfer flight can be
    // above an ordinary drawing even when its retained z index is smaller.
    fn backdrop_order(&self) -> std::borrow::Cow<'_, [(i32, u32)]> {
        #[cfg(feature = "3d")]
        if self
            .depth_planes
            .values()
            .any(|p| p.presentation_layer != 0)
        {
            let mut order = self.sorted_nodes.clone();
            order.sort_unstable_by_key(|&(z, id)| {
                let layer = self
                    .depth_planes
                    .get(&id)
                    .map_or(0, |p| p.presentation_layer);
                (layer, z, id)
            });
            return std::borrow::Cow::Owned(order);
        }
        std::borrow::Cow::Borrowed(&self.sorted_nodes)
    }

    pub(super) fn effect_plan(&self) -> EffectPlan {
        let mut plan = EffectPlan::default();
        let mut backdrop_order = None;
        let mut consumers: HashMap<u32, Vec<(u32, f32)>> = HashMap::new();
        for (&id, capture) in &self.effect_captures {
            if !capture.effect.program.samples_backdrop() {
                continue;
            }
            let domain = self.effect_nodes.get(&id);
            let bounds = self.effect_output_bounds(id, self.effect_support(id));
            // Overlapping lenses can form a long dependency chain. Earlier draws
            // need only supply the part of this lens's sample rectangle outside
            // the tile, not another full halo per lens.
            let tile = self.viewport_bounds();
            let overhang = (tile.min.x - bounds.min.x)
                .max(tile.min.y - bounds.min.y)
                .max(bounds.max.x - tile.max.x)
                .max(bounds.max.y - tile.max.y)
                .max(0.);
            let mut inputs = Vec::new();
            // A capture sees only the paint prefix in its own domain. Never include
            // the effect itself, a private filter input or a detached mask source.
            let order = backdrop_order.get_or_insert_with(|| self.backdrop_order());
            for &(_, input) in order.iter().take_while(|(_, node)| *node != id) {
                if self.source_nodes.contains_key(&input) || self.effect_nodes.get(&input) != domain
                {
                    continue;
                }
                if let Some(sibling) = self.effect_captures.get(&input) {
                    // Nested outputs can grow beyond last frame's retained bounds.
                    // Test those after their dependencies have rendered.
                    let extent = self.effect_output_bounds(input, self.effect_support(input));
                    if !boxes_intersect(&bounds, &extent)
                        && !sibling
                            .sampled_children()
                            .iter()
                            .any(|c| self.effect_captures.contains_key(c))
                    {
                        continue;
                    }
                    consumers.entry(input).or_default().push((id, overhang));
                } else if !self.scene[&input].intersects_bounds(&bounds) {
                    continue;
                }
                inputs.push(input);
            }
            plan.backdrops.insert(id, inputs);
        }

        fn margin(
            renderer: &WgpuRenderer<'_>,
            id: u32,
            consumers: &HashMap<u32, Vec<(u32, f32)>>,
            margins: &mut HashMap<u32, f32>,
            visiting: &mut HashSet<u32>,
        ) -> f32 {
            if let Some(value) = margins.get(&id) {
                return *value;
            }
            assert!(visiting.insert(id), "shader effect dependency cycle");
            // An inner effect must supply its parent's off-tile samples, but an
            // unrelated sibling must not alter this capture's coordinate domain.
            let demand = renderer
                .effect_nodes
                .get(&id)
                .into_iter()
                .map(|&owner| (owner, f32::INFINITY))
                .chain(consumers.get(&id).into_iter().flatten().copied())
                .map(|(owner, limit)| {
                    margin(renderer, owner, consumers, margins, visiting).min(limit)
                })
                .fold(0., f32::max);
            let value = demand + renderer.effect_support(id);
            visiting.remove(&id);
            margins.insert(id, value);
            value
        }
        for id in self.effect_captures.keys() {
            margin(
                self,
                *id,
                &consumers,
                &mut plan.margins,
                &mut HashSet::new(),
            );
        }
        // One coarse texel of guard space, on the same physical grid on every tile.
        let guard = self.effect_guard();
        for value in plan.margins.values_mut() {
            *value += guard;
        }
        plan
    }

    fn effect_guard(&self) -> f32 {
        16.0 / self
            .render_backend
            .globals
            .dpr
            .into_iter()
            .fold(f32::INFINITY, f32::min)
    }

    fn effect_output_bounds(&self, id: u32, support: f32) -> Box2D {
        let capture = &self.effect_captures[&id];
        let mut bounds = capture
            .sampled_children()
            .iter()
            .filter_map(|child| self.scene.get(child))
            .fold(capture.layout, |bounds, node| bounds.union(&node.bounds()));
        let padding = Vector2D::new(support, support);
        bounds.min -= padding;
        bounds.max += padding;
        bounds
    }

    fn effect_sampling_domain(
        &self,
        margin: f32,
    ) -> Option<(Box2D, crate::render_backend::data::GpuGlobals)> {
        let (globals, _) = self.render_backend.source_domain_geometry(margin)?;
        let viewport = Box2D::new(
            point(globals.origin[0], globals.origin[1]),
            point(
                globals.origin[0] + globals.resolution[0],
                globals.origin[1] + globals.resolution[1],
            ),
        );
        Some((viewport, globals))
    }

    // A positive stencil cannot touch the tile if its vertices are all
    // beyond the same edge. Work in the padded sampling domain and leave
    // ambiguous or projected geometry to the GPU.
    fn clip_excludes_domain(&self, clips: &[ClipReference], domain: &Box2D) -> bool {
        if let Some(r) = scissor_for_clip_stack(clips) {
            if r.min_x <= r.max_x
                && r.min_y <= r.max_y
                && (r.max_x < domain.min.x
                    || r.max_y < domain.min.y
                    || r.min_x > domain.max.x
                    || r.min_y > domain.max.y)
            {
                return true;
            }
        }
        clips.iter().any(|clip| {
            let ClipReference::Stencil { clip_id } = *clip else {
                return false;
            };
            let Some(entry) = self.clip_arena.get(clip_id) else {
                return false;
            };
            let slot = &self.clip_arena.slots[clip_id as usize];
            if slot.projection_mode != 0. {
                return false;
            }
            let [a, b, t] = slot.transform;
            let mut outside = 0b1111;
            for vertex in &entry.geometry.vertices {
                let [x, y] = vertex.position;
                let beyond = |i: usize, lo: f32, hi: f32| {
                    let (u, v) = (x * a[i], y * b[i]);
                    let p = u + v + t[i];
                    // Allow for a fused multiply-add in the vertex shader.
                    let e = 8. * f32::EPSILON * (u.abs() + v.abs() + t[i].abs());
                    u8::from(p + e < lo) | (u8::from(p - e > hi) << 1)
                };
                outside &= beyond(0, domain.min.x, domain.max.x)
                    | (beyond(1, domain.min.y, domain.max.y) << 2);
                if outside == 0 {
                    return false;
                }
            }
            !entry.geometry.vertices.is_empty()
        })
    }

    pub(super) fn render_effects(&mut self, plan: &EffectPlan) -> HashSet<CaptureKey> {
        let mut active = HashSet::new();
        if self.effect_captures.is_empty() {
            return active;
        }
        let mut visited = HashSet::new();
        let ids: Vec<_> = self
            .effect_captures
            .keys()
            .copied()
            .filter(|id| !self.effect_nodes.contains_key(id))
            .collect();
        for id in ids {
            self.render_effect(id, &mut visited, &mut active, plan);
        }
        // An overflowing child can expose a shader without changing its recipe.
        // Recheck which effects consume the next light update after culling.
        self.lighting_dependencies = None;
        active
    }

    fn render_effect(
        &mut self,
        id: u32,
        visited: &mut HashSet<u32>,
        active: &mut HashSet<CaptureKey>,
        plan: &EffectPlan,
    ) {
        if !visited.insert(id) {
            return;
        }
        let children = plan
            .backdrops
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.effect_captures[&id].sampled_children().to_vec());
        for child in &children {
            if self.effect_captures.contains_key(child) {
                self.render_effect(*child, visited, active, plan);
            }
        }
        let capture = &self.effect_captures[&id];
        let program = capture.effect.program;
        let local_size = [
            capture.local_bounds.width() as f32,
            capture.local_bounds.height() as f32,
        ];
        let projection = capture.projection;
        if projection.mapping().inverse().is_none() {
            if let Some(RetainedNode::Effect(node)) = self.scene.get_mut(&id) {
                node.visible = false;
            }
            self.effect_captures.get_mut(&id).unwrap().signature = 0;
            return;
        }
        let mut nodes: Vec<_> = children
            .iter()
            .filter_map(|id| self.scene.get(id).map(|n| (n.z_index(), *id)))
            .collect();
        nodes.sort_unstable();
        let mut nodes: Vec<_> = nodes.into_iter().map(|(_, id)| id).collect();
        let bounds = self.effect_output_bounds(id, self.effect_support(id));
        let root = !self.effect_nodes.contains_key(&id) && !self.source_nodes.contains_key(&id);
        let hidden = root && !capture.shared_sources && self.has_zero_opacity_scope(id);
        if let Some(RetainedNode::Effect(node)) = self.scene.get_mut(&id) {
            node.bounds = bounds;
            node.visible = false;
            // A private root contributes nothing through a fully transparent
            // group. Keep its recipe and source draws for the first nonzero
            // frame. Nested and detached consumers have their own scopes.
            if hidden
                || (root
                    && !program.samples_subtree()
                    && self.clip_arena.has_empty_stencil(&node.clip_stack))
            {
                return;
            }
        }
        let margin = plan.margins[&id];
        let (viewport, globals) = self
            .effect_sampling_domain(margin)
            .expect("shader effect sampling support exceeds GPU texture limits");
        if !boxes_intersect(&bounds, &viewport) {
            return;
        }
        // Only the final private output is clipped here. A nested shader
        // may still supply off-tile pixels to its parent's sampling halo.
        if root
            && !program.samples_subtree()
            && self
                .scene
                .get(&id)
                .is_some_and(|n| self.clip_excludes_domain(n.clip_stack(), &viewport))
            && !self
                .effect_captures
                .values()
                .any(|c| c.sampled_children().contains(&id))
        {
            return;
        }
        let divisor = program.passes.iter().map(|p| p.downsample).max().unwrap() as f32;
        let dpr = globals.dpr;
        // All tiles anchor their coarse sampling grid to the same authored origin.
        // A fixed tile-local zero would shift samples during fractional scrolling.
        let origin = projection
            .mapping()
            .project(kurbo::Point::ZERO)
            .unwrap_or_default();
        let align = |low: f32, high: f32, vlow: f32, vhigh: f32, origin: f32, density: f32| {
            let step = divisor / density;
            let origin = (origin * density).floor() / density;
            let min = ((low - origin) / step)
                .floor()
                .max(((vlow - origin) / step).ceil())
                * step
                + origin;
            let max = ((high - origin) / step)
                .ceil()
                .min(((vhigh - origin) / step).floor())
                * step
                + origin;
            (min, max)
        };
        let (min_x, max_x) = align(
            bounds.min.x,
            bounds.max.x,
            viewport.min.x,
            viewport.max.x,
            origin.x as f32,
            dpr[0],
        );
        let (min_y, max_y) = align(
            bounds.min.y,
            bounds.max.y,
            viewport.min.y,
            viewport.max.y,
            origin.y as f32,
            dpr[1],
        );
        if max_x <= min_x || max_y <= min_y {
            return;
        }
        let bounds = ScissorRect {
            min_x,
            min_y,
            max_x,
            max_y,
        };
        if program.samples_backdrop() {
            let region = Box2D::new(point(min_x, min_y), point(max_x, max_y));
            nodes.retain(|id| self.scene[id].intersects_bounds(&region));
        }
        // A shared fade is applied when the effect and its siblings composite.
        // Applying that prefix inside the sample as well would square the opacity.
        let parent_scopes = if program.samples_backdrop() && self.opacity_scopes.contains_key(&id) {
            let outer = &self.opacity_scopes[&id];
            let relative = nodes
                .iter()
                .filter_map(|input| {
                    let scopes = self.opacity_scopes.get(input)?;
                    let shared = scopes
                        .iter()
                        .zip(outer)
                        .take_while(|(a, b)| a.node_id == b.node_id)
                        .count();
                    (shared < scopes.len()).then(|| (*input, scopes[shared..].to_vec()))
                })
                .collect();
            Some(std::mem::replace(&mut self.opacity_scopes, relative))
        } else {
            None
        };
        let mut hash = DefaultHasher::new();
        bytemuck::bytes_of(&globals).hash(&mut hash);
        for v in [bounds.min_x, bounds.min_y, bounds.max_x, bounds.max_y] {
            v.to_bits().hash(&mut hash);
        }
        for child in &nodes {
            self.hash_capture_content(*child, &mut hash);
            if let Some(scopes) = self.opacity_scopes.get(child) {
                for scope in scopes {
                    scope.node_id.hash(&mut hash);
                    scope.opacity.to_bits().hash(&mut hash);
                }
            }
        }
        active.insert(CaptureKey::EffectOutput(id));
        if program.samples_subtree() || program.samples_backdrop() {
            let source_signature = hash.finish();
            let source_pixels = if self.work_observer.is_some() {
                ((bounds.max_x - bounds.min_x) * dpr[0]).round() as u64
                    * ((bounds.max_y - bounds.min_y) * dpr[1]).round() as u64
            } else {
                0
            };
            let key = CaptureKey::EffectSource(id);
            active.insert(key);
            if !self.render_backend.capture_is_cached(key, source_signature) {
                assert!(self.render_backend.begin_source_domain(margin));
                self.ensure_vector_resources_for_nodes(&nodes);
                // Keep the aligned sampling rectangle, but render its source into
                // bounded attachments instead of clearing the entire padded tile.
                assert!(self.render_backend.begin_bounded_capture(bounds));
                self.draw_capture_scene(key, &nodes, active, true);
                let origin = self.render_backend.globals.origin;
                let x = ((bounds.min_x - origin[0]) * dpr[0]).round().max(0.0) as u32;
                let y = ((bounds.min_y - origin[1]) * dpr[1]).round().max(0.0) as u32;
                let width = ((bounds.max_x - bounds.min_x) * dpr[0]).round() as u32;
                let height = ((bounds.max_y - bounds.min_y) * dpr[1]).round() as u32;
                self.render_backend
                    .end_capture_rect(key, source_signature, (x, y, width, height));
                self.render_backend.end_source_domain();
                self.resource_churn_stats.effect_source_renders += 1;
                self.observe_work(Some(id), "effect source raster", 1, source_pixels);
            } else {
                self.retain_capture_scene(key, &nodes, active);
                self.resource_churn_stats.effect_source_cache_hits += 1;
                self.observe_work(Some(id), "effect source reuse", 1, source_pixels);
            }
        }
        if let Some(scopes) = parent_scopes {
            self.opacity_scopes = scopes;
        }
        let capture = self.effect_captures.get_mut(&id).unwrap();
        let effect = &capture.effect;
        if let Some(lighting) = effect.lighting {
            lighting::LightingDependencies {
                direct: lighting.light_mask,
                lit: true,
                unbounded: true,
                ..Default::default()
            }
            .signature(&self.scene_lighting)
            .hash(&mut hash);
        }
        local_size.map(f32::to_bits).hash(&mut hash);
        capture.recipe_signature.hash(&mut hash);
        projection
            .matrix()
            .coeffs()
            .map(f64::to_bits)
            .hash(&mut hash);
        projection
            .camera_clip_rows()
            .map(|row| row.map(f64::to_bits))
            .hash(&mut hash);
        projection.clips_depth().hash(&mut hash);
        let signature = hash.finish();
        let before = self
            .work_observer
            .as_ref()
            .map(|_| self.resource_churn_stats);
        self.render_backend.render_effect(
            id,
            effect,
            &mut capture.parameters,
            projection,
            signature,
            &globals,
            [min_x, min_y, max_x - min_x, max_y - min_y],
            local_size,
            &self.scene_lighting,
            &mut self.resource_churn_stats,
        );
        if let Some(before) = before {
            self.observe_work(
                Some(id),
                "effect output reuse",
                self.resource_churn_stats.effect_cache_hits - before.effect_cache_hits,
                0,
            );
            self.observe_work(
                Some(id),
                "effect passes",
                self.resource_churn_stats.effect_passes - before.effect_passes,
                self.resource_churn_stats.effect_pixels - before.effect_pixels,
            );
        }
        self.effect_captures.get_mut(&id).unwrap().signature = signature;
        if let Some(RetainedNode::Effect(node)) = self.scene.get_mut(&id) {
            node.visible = true;
            #[cfg(feature = "3d")]
            {
                // The output quad is aligned to the coarsest sampling grid.
                node.paint_bounds = Box2D::new(point(min_x, min_y), point(max_x, max_y));
            }
        }
    }
}
