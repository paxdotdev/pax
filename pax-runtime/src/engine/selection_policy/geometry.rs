//! Geometry shared by live admission and checked selection replay.
use crate::{ExpandedNode, RuntimeContext};
use kurbo::{Rect, Shape, Vec2};
use serde::Serialize;
use std::rc::Rc;

fn edges(r: Rect) -> [f64; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

#[derive(Clone, PartialEq, Serialize)]
pub(in crate::engine) struct Footprint {
    pub(in crate::engine) id: u32,
    pub(in crate::engine) epoch: u64,
    pub(in crate::engine) host: Option<u32>,
    pub(in crate::engine) bounds: Option<[f64; 4]>,
    pub(in crate::engine) clip: Option<[f64; 4]>,
    // Translation from this sample's window coordinates into the host's
    // indexed coordinates. The next browser observation can already be newer.
    pub(in crate::engine) host_bias: [f64; 2],
}
impl Footprint {
    pub(in crate::engine) fn host_bounds(&self) -> Option<Rect> {
        let [x, y] = self.host_bias;
        crate::engine::selection_policy::measured_host_bounds(
            self.bounds,
            self.clip,
            Vec2::new(x, y),
        )
    }
}
pub(in crate::engine) fn footprint(ctx: &RuntimeContext, owner: &Rc<ExpandedNode>) -> Footprint {
    GeometrySource::resolve(ctx, owner).presented(ctx, owner)
}

pub(in crate::engine) fn indexed_bounds(
    ctx: &RuntimeContext,
    owner: &Rc<ExpandedNode>,
) -> (Option<u32>, Option<Rect>) {
    let source = GeometrySource::resolve(ctx, owner);
    let bounds = source
        .unclipped_host_bounds()
        .or_else(|| source.presented(ctx, owner).host_bounds());
    (source.host.as_ref().map(|h| h.id.to_u32()), bounds)
}

struct GeometrySource {
    basis: Rc<ExpandedNode>,
    host: Option<Rc<ExpandedNode>>,
    clip: Option<Rect>,
}

impl GeometrySource {
    fn resolve(ctx: &RuntimeContext, owner: &Rc<ExpandedNode>) -> Self {
        // A sized deferred child already has a placement. An unsized one borrows
        // its presentation parent's bounds until it acquires its own.
        let mut basis = owner.clone();
        if owner.attached.get() == 0 {
            let (w, h) = owner.transform_and_bounds.get().bounds;
            let common = owner.get_common_properties();
            let common = common.borrow();
            let sized = common.width.get().is_some()
                && common.height.get().is_some()
                && w.is_finite()
                && h.is_finite()
                && w > 0.
                && h > 0.;
            if !sized {
                if let Some(parent) = owner.presentation_parent_node() {
                    basis = parent;
                }
            }
        }
        let mut clip: Option<Rect> = None;
        let mut host = None;
        let mut n = Some(basis.clone());
        while let Some(node) = n {
            let instance = node.instance_node.borrow();
            if node.id != basis.id && instance.scrolls_content(&node) {
                host = Some(node.clone());
                break;
            }
            if instance.may_supply_clip() {
                if let Some(path) = instance.resolve_effect_clip_path(&node) {
                    let b =
                        (ctx.presentation_scroll_transform_for_node(&node) * path).bounding_box();
                    clip = Some(clip.map_or(b, |prior| prior.intersect(b)));
                }
            }
            if node
                .get_common_properties()
                .borrow()
                .unclippable
                .get()
                .unwrap_or(false)
            {
                break;
            }
            n = node.presentation_parent_node();
        }
        Self { basis, host, clip }
    }

    fn presented(&self, ctx: &RuntimeContext, owner: &ExpandedNode) -> Footprint {
        let (w, h) = self.basis.transform_and_bounds.get().bounds;
        let bias = self
            .host
            .as_ref()
            .map_or(Some(Vec2::ZERO), |h| measured_host_bias(ctx, h));
        let bounds = bias.and_then(|_| {
            ctx.presented_projection_for_node(&self.basis)?
                .coverage(Rect::new(0., 0., w, h), None)
        });
        let bias = bias.unwrap_or_default();
        Footprint {
            id: owner.id.to_u32(),
            epoch: owner.mount_epoch.get(),
            host: self.host.as_ref().map(|h| h.id.to_u32()),
            bounds: bounds.map(edges),
            clip: self.clip.map(edges),
            host_bias: [bias.x, bias.y],
        }
    }

    fn unclipped_host_bounds(&self) -> Option<Rect> {
        if self.clip.is_some() {
            return None;
        }
        let host = self.host.as_ref()?;
        let (id, local) = self.basis.retained_native_placement()?;
        if id != host.id.to_u32() || !host.affine_canvas_domain.get() {
            return None;
        }
        #[cfg(feature = "3d")]
        if host.presentation_view.get() != Default::default()
            || host.spatial_geometry.get().is_spatial()
        {
            return None;
        }
        // Both AABBs share the host's world translation and all ancestor scroll.
        // In the retained affine chart only its linear map and the offset of its
        // transformed viewport corner survive subtraction, including reflections.
        let tab = host.presentation_transform_and_bounds.get();
        let world = kurbo::Affine::from(tab.transform);
        if !world.inverse().is_finite() || !tab.bounds.0.is_finite() || !tab.bounds.1.is_finite() {
            return None;
        }
        let axes = world.with_translation(Vec2::ZERO);
        let viewport = axes.transform_rect_bbox(Rect::new(0., 0., tab.bounds.0, tab.bounds.1));
        let content = (axes * kurbo::Affine::from(local.transform)).transform_rect_bbox(Rect::new(
            0.,
            0.,
            local.bounds.0,
            local.bounds.1,
        ));
        crate::engine::selection_policy::measured_host_bounds(
            Some(edges(content)),
            None,
            -viewport.origin().to_vec2(),
        )
    }
}

fn measured_host_bias(ctx: &RuntimeContext, host: &ExpandedNode) -> Option<Vec2> {
    let (w, h) = host.presentation_transform_and_bounds.get().bounds;
    let plane = ctx.presented_projection_for_node(host)?;
    let viewport = plane.coverage(Rect::new(0., 0., w, h), None)?;
    let pose = host.scroll_state.get();
    // Match the planner's basis: camera-projected hosts use logical scroll
    // axes, affine hosts use their transformed axes. The AABB origin includes
    // ancestor scrolling and also works for rotated or reflected hosts.
    let origin = viewport.origin().to_vec2();
    #[cfg(feature = "3d")]
    if host.has_perspective_camera() {
        let [x, y] = pose.logical_offset;
        return Some(Vec2::new(x, y) - origin);
    }
    Some(-pose.step.translation() - origin)
}
