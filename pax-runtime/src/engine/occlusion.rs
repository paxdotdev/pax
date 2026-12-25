use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use kurbo::{Affine, BezPath, Rect, Shape};
use pax_message::{borrow, MaskPathPatch, NativeMaskPatch, ScrollerPatch};
use pax_runtime_api::Layer;
#[cfg(test)]
use pax_runtime_api::{bez_path_to_svg_fill_data, Window};

use crate::scene_geometry::{CoverageBounds, PreparedCanvasGeometry};
#[cfg(test)]
use crate::{node_interface::NodeLocal, TransformAndBounds};
use crate::{ExpandedNode, RuntimeContext};

use super::expanded_node::Occlusion;

mod plan;
#[cfg(test)]
#[path = "occlusion_reconcile_tests.rs"]
mod reconcile_tests;
use plan::{Contribution, Mapping, PathInput};
pub(crate) use plan::{MaskOutput, MaskPlan, MaskPlans};
#[cfg(test)]
pub(super) use reconcile_tests::assert_full_rebuild_matches;

// This pass still carries the historical "occlusion" name, but it no longer builds an
// alternating stack of vector/native compositing layers. It assigns z-order, computes native
// punch-through masks, and partitions canvas work into logical render layers. Layer 0 is the root
// surface stack; non-root layers are reserved for scroller-owned vector islands.

#[derive(Clone, Copy, Debug)]
/// Axis-aligned bounds used by the occlusion and native-mask pass.
pub struct OcclusionBox {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl OcclusionBox {
    fn intersects(&self, other: &Self) -> bool {
        if self.x2 <= other.x1 || other.x2 <= self.x1 {
            return false;
        }
        if self.y2 <= other.y1 || other.y2 <= self.y1 {
            return false;
        }
        true
    }

    #[cfg(test)]
    fn union(&self, other: &Self) -> Self {
        Self {
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
            x2: self.x2.max(other.x2),
            y2: self.y2.max(other.y2),
        }
    }

    fn for_node(node: &ExpandedNode, ctx: &RuntimeContext) -> Self {
        let (width, height) = node.transform_and_bounds.get().bounds;
        let viewport = ctx.shared_globals().viewport.get().bounds;
        let rect = ctx
            .presented_projection_for_node(node)
            .and_then(|p| {
                p.coverage(
                    Rect::new(0., 0., width, height),
                    node.has_perspective_camera()
                        .then_some(Rect::new(0., 0., viewport.0, viewport.1)),
                )
            })
            .unwrap_or(Rect::ZERO);
        Self {
            x1: rect.x0,
            y1: rect.y0,
            x2: rect.x1,
            y2: rect.y1,
        }
    }

    #[cfg(test)]
    fn new_from_transform_and_bounds_with_affine(
        t_and_b: TransformAndBounds<NodeLocal, Window>,
        affine: Affine,
    ) -> Self {
        let corners = t_and_b.corners();
        let mut x1 = f64::MAX;
        let mut y1 = f64::MAX;
        let mut x2 = f64::MIN;
        let mut y2 = f64::MIN;
        for c in corners {
            let c = affine * c;
            x1 = x1.min(c.x);
            y1 = y1.min(c.y);
            x2 = x2.max(c.x);
            y2 = y2.max(c.y);
        }
        OcclusionBox { x1, y1, x2, y2 }
    }

    fn new_from_path(path: &kurbo::BezPath) -> Option<Self> {
        let bounds = path.bounding_box();
        if bounds.is_zero_area() {
            return None;
        }
        Some(Self {
            x1: bounds.x0,
            y1: bounds.y0,
            x2: bounds.x1,
            y2: bounds.y1,
        })
    }

    fn from_viewport(width: f64, height: f64) -> Self {
        Self {
            x1: 0.0,
            y1: 0.0,
            x2: width,
            y2: height,
        }
    }

    fn intersect(&self, other: &Self) -> Option<Self> {
        let intersection = Self {
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
            x2: self.x2.min(other.x2),
            y2: self.y2.min(other.y2),
        };
        (intersection.x2 > intersection.x1 && intersection.y2 > intersection.y1)
            .then_some(intersection)
    }

    fn as_array(&self) -> [f64; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }
}

#[cfg(test)]
#[derive(Clone)]
struct CoverageEntry {
    bounds: OcclusionBox,
    path: BezPath,
    clips: Vec<BezPath>,
    opacity: f64,
}

#[cfg(test)]
#[derive(Default)]
struct LayerCoverage {
    bounds: Option<OcclusionBox>,
    entries: Vec<CoverageEntry>,
}

#[cfg(test)]
impl LayerCoverage {
    fn push(&mut self, mut entry: CoverageEntry) {
        // A path may animate far outside its Frame while its visible paint remains inside.
        // Cull against the intersection of ancestor clip bounds before comparing it with
        // native leaves. Keep the exact clip paths for the eventual mask: bounding boxes
        // only provide a conservative rejection test for rounded/rotated/compound clips.
        let Some(bounds) = clipped_coverage_bounds(entry.bounds, &entry.clips) else {
            return;
        };
        entry.bounds = bounds;
        self.bounds = Some(match self.bounds {
            Some(bounds) => bounds.union(&entry.bounds),
            None => entry.bounds,
        });
        self.entries.push(entry);
    }
}

fn clipped_coverage_bounds(bounds: OcclusionBox, clips: &[BezPath]) -> Option<OcclusionBox> {
    clips.iter().try_fold(bounds, |bounds, clip| {
        bounds.intersect(&OcclusionBox::new_from_path(clip)?)
    })
}

#[cfg(test)]
enum DrawableInfo {
    Canvas {
        layer_id: usize,
        entry: CoverageEntry,
    },
    Native {
        node: Rc<ExpandedNode>,
        layer: Layer,
        layer_id: usize,
        bounds: OcclusionBox,
        presentation_transform: Affine,
    },
}

#[cfg(all(test, debug_assertions))]
#[derive(Default)]
struct NativeMaskStats {
    native_nodes: usize,
    updated_masks: usize,
    mask_entries: usize,
}

#[cfg(all(test, not(debug_assertions)))]
#[derive(Default)]
struct NativeMaskStats;

/// Cumulative native-compositing work, independent of canvas replay counters.
#[derive(Clone, Copy, Default, Debug, pax_message::serde::Serialize)]
#[serde(crate = "pax_message::serde")]
pub struct OcclusionStats {
    /// Reconciliation passes, including incremental passes.
    pub passes: u64,
    /// Full structural/presentation reconciliations.
    pub rebuilds: u64,
    /// Structural edits reconciled without replacing stable coverage records.
    pub structural_reconciliations: u64,
    /// Records reused by those structural reconciliations.
    pub records_retained: u64,
    /// Expanded nodes inspected while reconciling structural edits.
    pub topology_nodes_visited: u64,
    /// Nodes copied from unchanged retained subtrees without inspecting components.
    pub topology_nodes_reused: u64,
    /// Numeric paint-order changes sent without invalidating geometry.
    pub orders_updated: u64,
    /// Dirty/new records refreshed by localized coverage reconciliation.
    pub records_updated: u64,
    /// Native masks evaluated after structural or incremental reconciliation.
    pub masks_evaluated: u64,
    /// Canvas candidates examined for those masks.
    pub mask_candidates: u64,
    /// Unchanged dependency plans reused before path mapping or serialization.
    pub mask_plan_reuses: u64,
    /// Mask contributions mapped after a geometry/chart dependency changed.
    pub mask_path_mappings: u64,
    /// SVG paths serialized, excluding wire-message cloning.
    pub mask_path_serializations: u64,
    /// Scroller lineage compositions after a dependency change.
    pub scroll_lineage_preparations: u64,
    /// Local/source clip shapes prepared after invalidation.
    pub clip_geometry_preparations: u64,
    /// Camera projections rebuilt after pose/view/scroll inputs changed.
    pub projection_preparations: u64,
    /// Exact solid/support front-coverage evaluations (zero without `3d`).
    pub solid_relation_evaluations: u64,
    /// Shared or unchanged solid/support coverage reused.
    pub solid_relation_reuses: u64,
    /// Resident auxiliary relation/plan entries across all presentation domains.
    pub visibility_cache_entries: usize,
    /// Conservatively charged bytes of retained derived coverage and mask plans.
    pub visibility_cache_bytes: usize,
    /// Cause of the most recent full reconciliation, for opt-in profiling.
    pub rebuild_reason: Option<&'static str>,
    /// Triggering expanded node, when the cause was not structural.
    pub rebuild_node: Option<u32>,
    /// Bounded origins of structural invalidation consumed by the last rebuild.
    /// Populated only when diagnostic attribution is enabled.
    pub rebuild_origins: [Option<OcclusionInvalidation>; 8],
    /// Up to eight slowest dirty-record updates in the latest pass, each at least
    /// 0.5 ms. Opt-in CPU wall times include synchronous coverage reads, not GPU
    /// work; full rebuilds are reported by the phase profile instead.
    pub coverage_slowest: [Option<OcclusionCoverageTiming>; 8],
}

/// Diagnostic attribution of an incremental coverage update to an engine node.
#[derive(Clone, Copy, Debug, pax_message::serde::Serialize)]
#[serde(crate = "pax_message::serde")]
pub struct OcclusionCoverageTiming {
    /// Session-local expanded node ID, accepted by `RuntimeContext::inspect_node`.
    pub node: u32,
    /// CPU wall-clock milliseconds spent updating this record.
    pub elapsed_ms: f64,
}

fn record_coverage_timing(stats: &mut OcclusionStats, node: u32, elapsed_ms: f64) {
    if elapsed_ms < 0.5 {
        return;
    }
    let slot = stats
        .coverage_slowest
        .iter_mut()
        .min_by(|a, b| {
            a.map_or(0., |v| v.elapsed_ms)
                .total_cmp(&b.map_or(0., |v| v.elapsed_ms))
        })
        .unwrap();
    if slot.is_none_or(|old| old.elapsed_ms < elapsed_ms) {
        *slot = Some(OcclusionCoverageTiming { node, elapsed_ms });
    }
}

#[derive(Clone, Copy, Debug, pax_message::serde::Serialize)]
#[serde(crate = "pax_message::serde")]
pub struct OcclusionInvalidation {
    pub file: &'static str,
    pub line: u32,
    pub node: Option<u32>,
    pub count: u32,
}

struct OcclusionRecord {
    instance: std::rc::Weak<dyn crate::rendering::InstanceNode>,
    layer: Layer,
    render_layer_id: usize,
    scrolls: bool,
    clips_content: bool,
    before_children: bool,
    unclippable: bool,
    // Clips and custom coverage retain unscrolled world coordinates. Local
    // coverage is mapped only after selection in the shared spatial index.
    clip: Option<Rc<BezPath>>,
    clip_transform: Affine,
    empty_local_clip: bool,
    clips: Vec<u32>,
    // Placement-independent primitives retain their original path. Exact
    // projection happens only for native-mask candidates, in the current pose.
    path: Option<Rc<BezPath>>,
    path_is_local: bool,
    path_bounds: Option<Rect>,
    #[cfg(feature = "3d")]
    mesh_path: Option<Rc<pax_runtime_api::mesh3::ProjectedConvexMesh>>,
    #[cfg(feature = "3d")]
    local_path: Option<Rc<BezPath>>,
    coverage_bounds: CoverageBounds,
    opacity: f64,
    // Pose and surface at the time the coverage was prepared. The paint cache
    // can advance independently before we repair overlaps at the old position.
    geometry: Option<CoveragePlacement>,
}

struct CoveragePlacement {
    layer: usize,
    world_transform: Affine,
    is_native: bool,
}

impl From<&PreparedCanvasGeometry> for CoveragePlacement {
    fn from(geometry: &PreparedCanvasGeometry) -> Self {
        Self {
            layer: geometry.layer,
            world_transform: geometry.world_transform,
            is_native: geometry.is_native,
        }
    }
}

impl OcclusionRecord {
    // Web only consumes presentation rectangles for scrollers. Frames still
    // contribute clips through the container chain and affect leaf status.
    fn needs_container_presentation(&self, web: bool) -> bool {
        self.scrolls || (!web && self.clip.is_some())
    }

    fn participates_in_coverage(&self) -> bool {
        self.layer != Layer::DontCare || self.clip.is_some() || self.scrolls
    }

    fn inherited_coverage_clips(&self) -> &[u32] {
        // Each contributing descendant has its complete inherited clip chain,
        // including through layout-only parents and across presentation transfers.
        if self.participates_in_coverage() {
            &self.clips
        } else {
            &[]
        }
    }

    fn coverage_path(&self) -> Option<Rc<BezPath>> {
        #[cfg(feature = "3d")]
        if let Some(mesh) = &self.mesh_path {
            return Some(mesh.coverage_path());
        }
        self.path.clone()
    }
}

#[derive(Clone)]
struct TopologyBranch {
    id: u32,
    parent: Option<u32>,
    end: usize,
    order_start: usize,
    order_end: usize,
    layer_start: usize,
    layer_end: usize,
    layer: usize,
    container: Option<u32>,
}

// Traversal boundaries belong to the retained compositing records, not a second
// scene graph. They let a localized edit reuse siblings without evaluating their
// component properties. Branch ranges index traversal positions, independently
// of the sparse z values published to native and canvas consumers.
#[derive(Default)]
struct OcclusionTopology {
    branches: Vec<TopologyBranch>,
    positions: HashMap<u32, usize>,
    order: Vec<(u32, Occlusion)>,
    // An unmount can retire coverage before the old traversal is replaced.
    // No branch copied wholesale may contain one of these records.
    retired: Vec<u32>,
    // A Web startup insertion assigned a physical slot out of traversal order.
    // Keep that distinction until a full rebuild recreates canonical slots.
    appended_slots: bool,
}

impl OcclusionTopology {
    fn ancestors(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let parent = |id: &u32| self.branches[*self.positions.get(id)?].parent;
        std::iter::successors(parent(&id), parent)
    }

    fn previous_order_index(&self, id: u32) -> Option<usize> {
        let branch = &self.branches[*self.positions.get(&id)?];
        let range = branch.order_start..branch.order_end;
        // A drawable sorts immediately before or after its own descendants.
        [range.clone().next(), range.last()]
            .into_iter()
            .flatten()
            .find(|&i| self.order[i].0 == id)
    }

    #[cfg(test)]
    fn previous_order(&self, id: u32) -> Option<Occlusion> {
        self.previous_order_index(id).map(|i| self.order[i].1)
    }

    // Most edits insert a few entries into an otherwise unchanged order.
    // Read matching runs sequentially. A move, removal or new drawable can
    // always use its own traversal range instead.
    fn ordered_lookup(&self) -> impl FnMut(u32) -> Option<Occlusion> + '_ {
        let mut next = 0;
        move |id| {
            let index = if self.order.get(next).is_some_and(|entry| entry.0 == id) {
                next
            } else {
                self.previous_order_index(id)?
            };
            // Resume sequentially after a deletion as well as an insertion.
            next = index + 1;
            Some(self.order[index].1)
        }
    }

    fn assign_z_indices(&mut self, previous: &Self) {
        let mut lookup = previous.ordered_lookup();
        // Keep existing keys whenever the intervening run fits. After exhausting
        // a gap, spread that neighborhood out to accommodate future insertions.
        const RUN_SPACING: i64 = 128;
        let mut start = 0;
        let mut left = -1_i64;
        let len = self.order.len();
        let end = i64::from(i32::MAX) + 1;
        assert!(
            len as u64 <= end as u64,
            "scene exceeds the paint order range"
        );
        let mut displaced = None;
        for i in 0..=len {
            let right = if i == len {
                end
            } else if let Some(old) = lookup(self.order[i].0) {
                let key = i64::from(old.z_index);
                let slots = (i - start + 1) as i64;
                if key - left < slots || end - key < (len - i) as i64 {
                    displaced.get_or_insert(i);
                    continue;
                }
                if displaced.is_some() && key - left < slots * 4 * RUN_SPACING {
                    continue;
                }
                self.order[i].1.z_index = old.z_index;
                key
            } else {
                continue;
            };
            if start < i {
                let slots = (i - start + 1) as i64;
                let limit = if i < len {
                    RUN_SPACING
                } else {
                    8 * RUN_SPACING
                };
                let step = ((right - left) / slots).min(limit);
                let mut spare = right - left - slots * step;
                if i == len {
                    // There is no right anchor. Keep the range compact and
                    // reserve at most one extra run if a gap was exhausted.
                    spare = if displaced.is_some() {
                        spare.min(slots * step)
                    } else {
                        0
                    };
                }
                // Staged children normally prepend in paint order. A packed
                // run on the left suggests they are appending instead. Leave
                // the spare space on that growing edge, before any survivors
                // displaced by the insertion. This only affects future churn.
                let growing_right =
                    start >= 2 && left - i64::from(self.order[start - 2].1.z_index) <= RUN_SPACING;
                let gap = if growing_right {
                    displaced.unwrap_or(i)
                } else {
                    start
                };
                for index in start..i {
                    if index == gap {
                        left += spare;
                    }
                    left += step;
                    self.order[index].1.z_index = left as i32;
                }
            }
            left = right;
            start = i + 1;
            displaced = None;
        }
    }

    fn begin(
        &mut self,
        id: u32,
        parent: Option<u32>,
        layer: usize,
        container: Option<u32>,
        next_layer: usize,
    ) -> usize {
        let index = self.branches.len();
        self.positions.insert(id, index);
        self.branches.push(TopologyBranch {
            id,
            parent,
            end: index + 1,
            order_start: self.order.len(),
            order_end: self.order.len(),
            layer_start: next_layer,
            layer_end: next_layer,
            layer,
            container,
        });
        index
    }

    fn end(&mut self, index: usize, next_layer: usize) {
        let end = self.branches.len();
        let branch = &mut self.branches[index];
        branch.end = end;
        branch.order_end = self.order.len();
        branch.layer_end = next_layer;
    }
}

impl OcclusionState {
    pub(crate) fn clear_scene(&mut self) {
        // Replacing the root retains the host capability, never its old IDs.
        *self = Self {
            stats: self.stats,
            dom_affine_scrollers: self.dom_affine_scrollers.as_ref().map(|_| HashSet::new()),
            ..Default::default()
        };
    }

    pub(crate) fn contains_node(&self, id: u32) -> bool {
        self.records.contains_key(&id)
    }

    fn retire_record(&mut self, id: u32) -> Option<OcclusionRecord> {
        let record = self.records.remove(&id)?;
        if record.scrolls {
            if let Some(affine) = &mut self.dom_affine_scrollers {
                affine.remove(&id);
            }
        }
        self.topology.retired.push(id);
        Some(record)
    }

    fn remember_scroller_projection(&mut self, node: &ExpandedNode) {
        if let Some(affine) = &mut self.dom_affine_scrollers {
            if node.has_perspective_camera() {
                affine.remove(&node.id.to_u32());
            } else {
                affine.insert(node.id.to_u32());
            }
        }
    }

    fn dom_tracks_scroll(&self, id: u32, ctx: &RuntimeContext) -> bool {
        // Check both ends of a camera transition. In particular the first
        // affine update must still clear an earlier projective matrix.
        self.dom_affine_scrollers
            .as_ref()
            .is_some_and(|affine| affine.contains(&id))
            && self.isolated_scrollers.contains_key(&id)
            && ctx.scrolls_retained_surface(id)
    }
}

#[derive(Default)]
pub(crate) struct OcclusionState {
    pub(crate) diagnostics: bool,
    pub(crate) invalidations: [Option<OcclusionInvalidation>; 8],
    pub(crate) structural: bool,
    pub(crate) structural_nodes: HashSet<u32>,
    pub(crate) structural_unknown: bool,
    pub(crate) viewport_changed: bool,
    pub(crate) dirty: HashSet<u32>,
    pub(crate) scrolled: HashSet<u32>,
    records: HashMap<u32, OcclusionRecord>,
    topology: OcclusionTopology,
    // Preserve removed coverage until its former native overlaps are repaired.
    removed: Vec<OcclusionRecord>,
    // Reverse index of inherited clips, keyed by stable node identity.
    // Animated clip geometry must not reconcile unrelated scroll islands.
    clip_dependents: HashMap<u32, Vec<u32>>,
    // Topology proof: these scrollers own clipped layers with no escaped or
    // shared-layer descendants. Scrolling changes exposure, not internal masks.
    isolated_scrollers: HashMap<u32, usize>,
    // Presentation bounds still move with ancestor scrolling.
    scroll_containers: HashMap<u32, Vec<u32>>,
    // Only hosts that measure the DOM can omit redundant scroll rectangles.
    // Membership records the last reconciled projection for this mount.
    dom_affine_scrollers: Option<HashSet<u32>>,
    // Their published clip rectangles include the viewport even when the
    // container's own geometry and every ancestor clip remain fixed.
    presentation_containers: HashSet<u32>,
    leaf_scroll_regions: HashSet<u32>,
    owned_layers: HashMap<u32, usize>,
    unsafe_layers: HashSet<usize>,
    canvas_counts: HashMap<usize, usize>,
    culling_dirty: bool,
    culling_rebuild: bool,
    culled: HashSet<u32>,
    warm_native: HashMap<usize, HashSet<u32>>,
    pub(crate) stats: OcclusionStats,
}

impl OcclusionState {
    pub(crate) fn invalidate_frame_clips(&mut self) {
        // A host capability change can alter the proof for an unchanged clip.
        // The coverage pass will also repair its retained native dependents.
        self.dirty
            .extend(self.records.iter().filter_map(|(&id, record)| {
                (record.clips_content && record.clip.is_some() && !record.scrolls).then_some(id)
            }));
    }

    pub(crate) fn layer_has_escaped_content(&self, layer: usize) -> bool {
        self.unsafe_layers.contains(&layer)
    }

    // A newly mounted branch can exit before its first reconciliation. Check
    // its links now, while parent-first teardown still holds the ancestors.
    // Only an explicitly invalidated old branch proves the edit is covered.
    fn transient_removal_is_covered(&self, node: &ExpandedNode) -> bool {
        let removed_parent = |n: &ExpandedNode| {
            if n.attached.get() != 0
                || n.mount_epoch.get() != 1
                || self.records.contains_key(&n.id.to_u32())
                || !n.template_parent.ptr_eq(&n.render_parent.borrow())
            {
                return None;
            }
            n.render_parent_node()
        };
        let mut parent = removed_parent(node);
        while let Some(ancestor) = parent {
            let id = ancestor.id.to_u32();
            if self.topology.positions.contains_key(&id) {
                return self.structural_nodes.contains(&id);
            }
            parent = removed_parent(&ancestor);
        }
        false
    }

    pub(crate) fn remove(&mut self, node: &ExpandedNode) {
        let id = node.id.to_u32();
        // The live parent link disappears during unmount. Retain the old branch
        // origin until reconciliation has repaired its former overlaps/order.
        if let Some(&index) = self.topology.positions.get(&id) {
            if let Some(parent) = self.topology.branches[index].parent {
                self.structural_nodes.insert(parent);
            }
        } else if node.is_render_source() {
            // An off-tree mask source has no visible branch to retire. Its owner
            // carries the coverage change. Drop any pending source mount/edit as
            // well, before its last live ancestry disappears.
            self.structural_nodes.remove(&id);
        } else if self.transient_removal_is_covered(node) {
            // Keep the parent's invalidation, including any surviving siblings.
            // This ID alone has neither a previous nor a current occurrence.
            self.structural_nodes.remove(&id);
        }
        if let Some(record) = self.retire_record(id) {
            self.removed.push(record);
        }
        self.clip_dependents.remove(&id);
        self.dirty.remove(&id);
        self.scrolled.remove(&id);
        self.isolated_scrollers.remove(&id);
        self.scroll_containers.remove(&id);
        self.presentation_containers.remove(&id);
        self.leaf_scroll_regions.remove(&id);
        self.owned_layers.remove(&id);
    }
}

impl RuntimeContext {
    // Opt in before mounting only when the browser measures nested scroller
    // bounds and intervening clips directly from the displayed DOM.
    #[doc(hidden)]
    pub fn enable_dom_scroller_measurements(&self) {
        self.occlusion_state.borrow_mut().dom_affine_scrollers = Some(HashSet::new());
    }

    /// Whether a layer's content shares its scroller owner's clip domain.
    ///
    /// Surface admission must retain the ordinary plan for layers containing
    /// escaped descendants or mixed presentation domains. Pending structural or
    /// node changes are likewise insufficient evidence for removing surfaces.
    /// Call after property effects have settled, as in the engine tick path.
    pub fn layer_allows_scroller_surface_culling(&self, layer: usize) -> bool {
        #[cfg(feature = "3d")]
        if !self.retained_motion.borrow().dirty.is_empty() {
            return false;
        }
        let state = self.occlusion_state.borrow();
        !state.structural
            && state.dirty.is_empty()
            && !state.records.is_empty()
            && !state.unsafe_layers.contains(&layer)
    }
}

/// Reconcile structural changes, otherwise update only dirty geometry and overlapping masks.
pub fn update_node_occlusion(root_node: &Rc<ExpandedNode>, ctx: &RuntimeContext) {
    update_node_occlusion_observed(root_node, ctx, &mut |_| {});
}

pub(crate) fn update_node_occlusion_observed(
    root_node: &Rc<ExpandedNode>,
    ctx: &RuntimeContext,
    completed: &mut dyn FnMut(&'static str),
) {
    // Direct callers may enter after draining effects without preparing paint.
    // Consume pose notifications before borrowing the coverage records they dirty.
    #[cfg(feature = "3d")]
    ctx.flush_retained_motion();
    let mut state_guard = ctx.occlusion_state.borrow_mut();
    let state = &mut *state_guard;
    state.stats.passes += 1;
    state.stats.coverage_slowest = [None; 8];
    state.culling_dirty = true;
    let mut dirty = std::mem::take(&mut state.dirty);
    let scrolled = std::mem::take(&mut state.scrolled);
    let structural = std::mem::take(&mut state.structural);
    let viewport_changed = std::mem::take(&mut state.viewport_changed);
    // A structural origin can carry new presentation data without a separate
    // shape-property effect (for example its first native scroll state). Local
    // reconciliation must repair that data as well as its tree membership.
    dirty.extend(state.structural_nodes.iter().copied());
    let mut affected = HashSet::new();
    let mut containers = HashSet::new();
    let reconciled = structural
        && !state.records.is_empty()
        && try_reconcile_structure(
            root_node,
            ctx,
            state,
            &mut dirty,
            &mut affected,
            &mut containers,
        );
    state.structural_nodes.clear();
    state.structural_unknown = false;
    completed("occlusion.topology");
    let validate = |state: &OcclusionState, dirty: &HashSet<u32>| {
        dirty
            .iter()
            .find_map(|id| {
                let Some(record) = state.records.get(id) else {
                    return Some(("new-record", Some(*id)));
                };
                let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(*id))
                else {
                    return Some(("missing-node", Some(*id)));
                };
                let instance = borrow!(node.instance_node);
                let layer = if instance.materializes_native_surface(&node) {
                    Layer::Native
                } else {
                    instance.base().flags().layer
                };
                // An isolated scroller can move/resize like an existing clip:
                // preserve its content layer and repair the affected branch.
                // Changing ownership or losing an invertible coordinate frame
                // must still reclassify the scene conservatively.
                let reason = if state.unsafe_layers.contains(&record.render_layer_id) {
                    "unsafe-layer"
                } else if record.scrolls != instance.scrolls_content(&node)
                    || record.clips_content != instance.clips_content(&node)
                {
                    "clip-topology"
                } else if record.scrolls
                    && (!state.isolated_scrollers.contains_key(id)
                        || scroll_region(*id, ctx).is_none())
                {
                    "scroll-container"
                } else if record.clip.is_some() != node.world_clip_geometry.get().0.is_some() {
                    "clip-topology"
                } else if record.layer != layer
                    || record.before_children
                        != (instance.materializes_native_surface(&node)
                            && instance.materializes_native_surface_before_children(&node))
                    || record.unclippable
                        != node
                            .get_common_properties()
                            .borrow()
                            .unclippable
                            .get()
                            .unwrap_or(false)
                {
                    "presentation-topology"
                } else {
                    return None;
                };
                Some((reason, Some(*id)))
            })
            .or_else(|| {
                scrolled.iter().find_map(|id| {
                    // Escaped/unclipped content and shared-layer scrolling still require
                    // conservative reconciliation. Nested clipped islands do not.
                    (!state.isolated_scrollers.contains_key(id)
                        || scroll_region(*id, ctx).is_none())
                    .then_some(("unisolated-scroll", Some(*id)))
                })
            })
    };
    let mut rebuild = if (structural && !reconciled) || state.records.is_empty() {
        Some(("structure", None))
    } else {
        validate(state, &dirty)
    };
    // A Frame can become a clip parent without mounting or moving any
    // children. Reuse the structural walk to repair their inherited clips
    // and native parents. Revalidate the whole dirty set, including moves.
    if !structural
        && matches!(rebuild, Some(("clip-topology", _)))
        && try_reconcile_structure(
            root_node,
            ctx,
            state,
            &mut dirty,
            &mut affected,
            &mut containers,
        )
    {
        rebuild = validate(state, &dirty);
    }
    completed("occlusion.coverage.validate");
    if let Some((reason, node)) = rebuild {
        state.stats.rebuild_origins = std::mem::take(&mut state.invalidations);
        state.stats.rebuild_reason = Some(reason);
        state.stats.rebuild_node = node;
        state.culling_rebuild = true;
        state.records.clear();
        if let Some(affine) = &mut state.dom_affine_scrollers {
            affine.clear();
        }
        let previous = std::mem::take(&mut state.topology);
        state.removed.clear();
        ctx.clear_occlusion_bounds();
        state.clip_dependents.clear();
        state.canvas_counts.clear();
        state.isolated_scrollers.clear();
        state.scroll_containers.clear();
        state.leaf_scroll_regions.clear();
        state.owned_layers.clear();
        state.unsafe_layers.clear();
        rebuild_node_occlusion(root_node, ctx, state, &previous);
        refresh_container_membership(ctx, state);
        completed("occlusion.coverage.rebuild");
        ctx.prepare_scene_geometry();
        completed("occlusion.coverage.geometry");
        let ids: Vec<_> = state.records.keys().copied().collect();
        let mut canvas_mappings = HashMap::new();
        for id in ids {
            let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
                state.retire_record(id);
                continue;
            };
            let record = state.records.get_mut(&id).unwrap();
            if record.layer != Layer::DontCare {
                let geometry = ctx.canvas_geometry_for_node(&node);
                if record.path_bounds.is_some() && record.opacity > f64::EPSILON {
                    *state.canvas_counts.entry(geometry.layer).or_default() += 1;
                }
                record.coverage_bounds =
                    occlusion_bounds(&node, record, &geometry, ctx, &mut canvas_mappings);
                ctx.set_occlusion_bounds(id, geometry.layer, record.coverage_bounds);
                record.geometry = Some(CoveragePlacement::from(geometry.as_ref()));
            }
        }
        completed("occlusion.coverage.records");
        // Publish complete topology and geometry before constructing any masks.
        // Both initial/rebuilt and incremental scenes use the same candidate query;
        // a native leaf receives only its final geometric mask for this generation.
        ctx.set_canvas_drawable_layers(state.canvas_counts.keys().copied().collect());
        ctx.mark_lighting_topology_dirty();
        completed("occlusion.coverage");
        let native: Vec<_> = state
            .records
            .iter()
            .filter_map(|(&id, record)| {
                matches!(record.layer, Layer::Native | Layer::NativeNonOccluding).then_some(id)
            })
            .collect();
        for id in native {
            update_indexed_mask(id, ctx, state);
        }
        completed("occlusion.masks");
        state.stats.rebuilds += 1;
        completed("occlusion.index");
        return;
    }

    // Validate roles above before filtering: a formerly layout-only node can
    // start clipping its children or materialize a native backing surface.
    dirty.retain(|id| state.records[id].participates_in_coverage());
    // Clip lineage and layer/z-order remain fixed on this path. Revisit only
    // records inheriting a dirty clip, including their old/new native overlaps.
    // The same index includes nested containers but excludes escaped content.
    let clips: Vec<_> = dirty
        .iter()
        .copied()
        .filter(|id| state.records[id].clip.is_some())
        .collect();
    for id in clips {
        for &child in state.clip_dependents.get(&id).into_iter().flatten() {
            let retained = ctx
                .get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(child))
                .filter(|node| node.local_compositing.get())
                .and_then(|node| node.retained_native_placement())
                .is_some_and(|(owner, _)| owner == id || state.records[&owner].clips.contains(&id));
            // An external clip is enforced at the native host boundary. It
            // cannot alter content-local coverage or cutouts inside that host.
            // Edits to clips *within* the chart still repair their dependents.
            if !retained {
                dirty.insert(child);
            }
            if state.records[&child].scrolls || state.records[&child].clip.is_some() {
                containers.insert(child);
            }
        }
    }
    for &id in &dirty {
        let record = state.records.get_mut(&id).unwrap();
        if record.clip.is_some() || record.scrolls {
            containers.insert(id);
        }
        if record.clip.is_some() {
            let node = ctx
                .get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))
                .unwrap();
            record.clip = node.world_clip_geometry.get().0;
            record.clip_transform =
                Affine::from(node.presentation_transform_and_bounds.get().transform);
            let empty = empty_local_clip(&node, ctx, record.scrolls);
            if empty != record.empty_local_clip {
                record.empty_local_clip = empty;
                // External host motion normally leaves retained content-local masks
                // alone. Closing or reopening the clip must also reach those leaves.
                for &child in state.clip_dependents.get(&id).into_iter().flatten() {
                    if matches!(
                        state.records[&child].layer,
                        Layer::Native | Layer::NativeNonOccluding
                    ) {
                        affected.insert(child);
                    }
                }
            }
        }
    }
    completed("occlusion.coverage.clips");
    ctx.prepare_scene_geometry();
    completed("occlusion.coverage.geometry");
    let mut canvas_mappings = HashMap::new();
    for id in dirty {
        let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
            continue;
        };
        let record = state.records.get_mut(&id).unwrap();
        state.stats.records_updated += 1;
        if record.layer == Layer::DontCare {
            continue;
        }
        let started = state.diagnostics.then(web_time::Instant::now);
        let geometry = ctx.canvas_geometry_for_node(&node);
        if record.layer == Layer::Canvas {
            if let Some(old) = &record.geometry {
                if let Some(bounds) = record.coverage_bounds.query_rect() {
                    affected.extend(ctx.compositing_nodes_intersecting(old.layer, &[bounds], true));
                }
                if record.path_bounds.is_some() && record.opacity > f64::EPSILON {
                    *state.canvas_counts.entry(old.layer).or_default() -= 1;
                }
            }
            refresh_record_path(record, &node, Some(&geometry));
            record.opacity = coverage_opacity(&node);
            record.coverage_bounds =
                occlusion_bounds(&node, record, &geometry, ctx, &mut canvas_mappings);
            ctx.set_occlusion_bounds(id, geometry.layer, record.coverage_bounds);
            if let Some(bounds) = record.coverage_bounds.query_rect() {
                affected.extend(ctx.compositing_nodes_intersecting(
                    geometry.layer,
                    &[bounds],
                    true,
                ));
                if record.path_bounds.is_some() && record.opacity > f64::EPSILON {
                    *state.canvas_counts.entry(geometry.layer).or_default() += 1;
                }
            }
        } else {
            affected.insert(id);
        }
        record.geometry = Some(CoveragePlacement::from(geometry.as_ref()));
        if let Some(started) = started {
            record_coverage_timing(
                &mut state.stats,
                id,
                started.elapsed().as_secs_f64() * 1000.,
            );
        }
    }
    completed("occlusion.coverage.records");
    if viewport_changed {
        containers.extend(&state.presentation_containers);
    }
    for id in scrolled {
        containers.insert(id);
        let measured = state.dom_tracks_scroll(id, ctx);
        for &child in state.scroll_containers.get(&id).into_iter().flatten() {
            // Only omit the inherited scroll notification. Structural, clip,
            // viewport and owner changes already queued above still publish.
            if measured && state.dom_tracks_scroll(child, ctx) {
                continue;
            }
            containers.insert(child);
        }
    }
    // Per-pass scratch only: each ancestor's presented geometry is resolved
    // once, even when hundreds of descendants share its clip chain.
    let mut presented = HashMap::new();
    for id in containers {
        update_container_presentation(id, ctx, state, &mut presented);
    }
    completed("occlusion.coverage.containers");
    // All scroll-only changes reaching this path have isolated content layers.
    // Native containers enforce their shared clips; their cutouts are content-
    // local and do not depend on the sampled viewport or scroll position.
    ctx.set_canvas_drawable_layers(
        state
            .canvas_counts
            .iter()
            .filter_map(|(layer, count)| (*count > 0).then_some(*layer))
            .collect(),
    );
    completed("occlusion.coverage");
    for id in affected {
        update_indexed_mask(id, ctx, state);
    }
    completed("occlusion.masks");
}

// Reclassify retained membership without resolving paths or camera geometry.
// A transferred clip/container must follow its new presentation ancestry on
// subsequent scrolls, and its old ancestors must stop updating it.
fn refresh_container_membership(ctx: &RuntimeContext, state: &mut OcclusionState) {
    let web = ctx.shared_globals().platform.is_web();
    state.clip_dependents.clear();
    state.scroll_containers.clear();
    state.presentation_containers.clear();
    state.isolated_scrollers.clear();
    state.leaf_scroll_regions.clear();
    state.unsafe_layers.clear();
    let mut container_layers = HashSet::new();
    let mut unsafe_branches = HashSet::new();
    for (&id, record) in &state.records {
        for &clip in record.inherited_coverage_clips() {
            state.clip_dependents.entry(clip).or_default().push(id);
        }
        if record.unclippable || (record.scrolls && !state.owned_layers.contains_key(&id)) {
            state.unsafe_layers.insert(record.render_layer_id);
        }
        let is_container = record.scrolls || record.clip.is_some();
        let needs_presentation = record.needs_container_presentation(web);
        if needs_presentation {
            state.presentation_containers.insert(id);
        }
        if is_container || record.unclippable {
            container_layers.insert(record.render_layer_id);
        }
        let unsafe_branch = record.unclippable
            || (record.scrolls && (!record.clips_content || !state.owned_layers.contains_key(&id)));
        if !needs_presentation && !unsafe_branch {
            continue;
        }
        for ancestor in state.topology.ancestors(id) {
            if state.owned_layers.contains_key(&ancestor) {
                if needs_presentation {
                    state
                        .scroll_containers
                        .entry(ancestor)
                        .or_default()
                        .push(id);
                }
                if unsafe_branch {
                    unsafe_branches.insert(ancestor);
                }
            }
        }
    }
    for (&id, &layer) in &state.owned_layers {
        if state.records.get(&id).is_some_and(|r| r.clips_content)
            && !unsafe_branches.contains(&id)
            && !state.unsafe_layers.contains(&layer)
            && scroll_region(id, ctx).is_some()
        {
            state.isolated_scrollers.insert(id, layer);
            if !container_layers.contains(&layer) {
                state.leaf_scroll_regions.insert(id);
            }
        }
    }
    for (&id, record) in &state.records {
        refresh_local_compositing(ctx, state, id, record.render_layer_id);
    }
}

fn refresh_local_compositing(ctx: &RuntimeContext, state: &OcclusionState, id: u32, layer: usize) {
    if let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) {
        let eligible = ctx.get_layer_scroller_owner(layer).is_some_and(|owner| {
            let owner = owner.to_u32();
            state.isolated_scrollers.get(&owner) == Some(&layer)
                && borrow!(node.instance_node).geometry_is_scroller_local()
                // Membership survives a tilt or a singular transform. Each
                // coverage reader also checks for a currently valid local pose.
                && node.native_placement_owner() == Some(owner)
        });
        node.local_compositing.set_if_neq(eligible);
    }
}

// Reuse unchanged subtree boundaries; inspect edited branches without resolving
// paint geometry. No retained state is mutated until the preflight succeeds.
fn try_reconcile_structure(
    root: &Rc<ExpandedNode>,
    ctx: &RuntimeContext,
    state: &mut OcclusionState,
    dirty: &mut HashSet<u32>,
    affected: &mut HashSet<u32>,
    containers: &mut HashSet<u32>,
) -> bool {
    struct Walk {
        added: HashMap<u32, OcclusionRecord>,
        clip_changes: HashMap<u32, Option<Rc<BezPath>>>,
        migrated: HashMap<u32, (usize, Vec<u32>)>,
        // Inspected nodes populate topology.positions. Unchanged branches
        // already have unique traversal indices, independent of node IDs.
        copied: Vec<Option<usize>>,
        topology: OcclusionTopology,
        next_layer: usize,
        inserted_layers: usize,
        append_base: Option<usize>,
        changed_owners: Vec<(u32, usize)>,
        inspected: u64,
        reused: u64,
    }
    // Follow both old and current ancestry: reparenting must open the source and
    // destination branches. Projection's render parents, not lexical parents,
    // define this topology. Unknown notifications retain the full preflight.
    let mut changed = HashMap::new();
    let mut local = !state.structural_unknown
        && state
            .topology
            .branches
            .first()
            .is_some_and(|branch| branch.id == root.id.to_u32())
        && state.unsafe_layers.is_empty();
    if local {
        // False marks an old-only visit. Only a current visit (true) can
        // cover the new ancestry after a transfer, even on a detached path.
        for &origin in dirty.iter() {
            let mut old = Some(origin);
            while let Some(id) = old {
                if changed.insert(id, false).is_some() {
                    break;
                }
                old = state
                    .topology
                    .positions
                    .get(&id)
                    .and_then(|&i| state.topology.branches[i].parent);
            }
        }
        let mut root_children = None;
        for &origin in dirty.iter() {
            // Previous membership proves a path to this root. New origins
            // still need their own proof: a current chain can be detached.
            let mut reaches_root = state.topology.positions.contains_key(&origin);
            let mut in_flight = false;
            let mut node = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(origin));
            while let Some(current) = node {
                reaches_root |= current.id == root.id;
                let traced = changed.insert(current.id.to_u32(), true) == Some(true);
                if traced && reaches_root {
                    break;
                }
                in_flight |= current.move_in_flight.get();
                node = current.render_parent_node();
                // An Overlay has no render parent. Follow its viewport edge only
                // when this exact Overlay is a direct root child in both trees.
                if node.is_none()
                    && !reaches_root
                    && !in_flight
                    && current.instance_node.borrow().is_overlay()
                    && state
                        .topology
                        .positions
                        .get(&current.id.to_u32())
                        .is_some_and(|&i| {
                            state.topology.branches[i].parent == Some(root.id.to_u32())
                        })
                    && root_children
                        .get_or_insert_with(|| root.mounted_presentation_children(ctx))
                        .iter()
                        .any(|child| Rc::ptr_eq(child, &current))
                {
                    node = Some(root.clone());
                }
            }
            if !reaches_root {
                local = false;
                break;
            }
        }
    }
    fn complex(record: &OcclusionRecord) -> bool {
        record.scrolls || record.clip.is_some() || record.before_children || record.unclippable
    }
    fn visit(
        node: &Rc<ExpandedNode>,
        ctx: &RuntimeContext,
        state: &OcclusionState,
        dirty: &HashSet<u32>,
        layer_id: usize,
        previous_layer: Option<usize>,
        container: Option<u32>,
        clips: &[u32],
        parent: Option<u32>,
        changed: Option<&HashMap<u32, bool>>,
        walk: &mut Walk,
    ) -> bool {
        let id = node.id.to_u32();
        if changed.is_some_and(|changed| !changed.contains_key(&id)) {
            if let Some(&index) = state.topology.positions.get(&id) {
                let branch = &state.topology.branches[index];
                let shift = walk.inserted_layers;
                if Some(branch.layer) == previous_layer
                    && branch.container == container
                    && branch.parent == parent
                    && branch.layer_start + shift == walk.next_layer
                    && state.records.get(&id).is_some_and(|r| r.clips == clips)
                {
                    let new_start = walk.topology.branches.len();
                    let new_order_start = walk.topology.order.len();
                    // Insertions always shift traversal ranges. Independent
                    // Web islands can keep their existing physical slots.
                    let slot_shift = if walk.append_base.is_some() { 0 } else { shift };
                    let remap = |old| {
                        if old == branch.layer {
                            layer_id
                        } else {
                            old + slot_shift
                        }
                    };
                    for (old, destination) in state.topology.branches[index..branch.end]
                        .iter()
                        .zip(&mut walk.copied[index..branch.end])
                    {
                        if destination.replace(walk.topology.branches.len()).is_some() {
                            return false;
                        }
                        let mut retained = old.clone();
                        retained.layer = remap(old.layer);
                        retained.layer_start += shift;
                        retained.layer_end += shift;
                        if slot_shift > 0 {
                            if let Some(&owned) = state.owned_layers.get(&old.id) {
                                walk.changed_owners.push((old.id, owned + slot_shift));
                            }
                        }
                        retained.end = new_start + old.end - index;
                        retained.order_start =
                            new_order_start + old.order_start - branch.order_start;
                        retained.order_end = new_order_start + old.order_end - branch.order_start;
                        walk.topology.branches.push(retained);
                    }
                    let orders = &state.topology.order[branch.order_start..branch.order_end];
                    if slot_shift == 0 && layer_id == branch.layer {
                        walk.topology.order.extend_from_slice(orders);
                    } else {
                        walk.topology
                            .order
                            .extend(orders.iter().map(|&(id, mut order)| {
                                order.render_layer_id = remap(order.render_layer_id);
                                (id, order)
                            }));
                    }
                    walk.next_layer = branch.layer_end + shift;
                    walk.reused += (branch.end - index) as u64;
                    return true;
                }
                // Changed inherited ownership is a reason to visit this branch,
                // not to throw away unrelated retained coverage.
            }
        }
        if walk.topology.positions.contains_key(&id) {
            return false;
        }
        walk.inspected += 1;
        let index = walk
            .topology
            .begin(id, parent, layer_id, container, walk.next_layer);
        let instance = borrow!(node.instance_node);
        let native = instance.materializes_native_surface(node);
        let layer = if native {
            Layer::Native
        } else {
            instance.base().flags().layer
        };
        let scrolls = instance.scrolls_content(node);
        let owns_layer = scrolls
            && ctx
                .shared_globals()
                .browser_allows_scroller_vector_layers
                .get()
            && (ctx
                .shared_globals()
                .browser_allows_nested_scroller_vector_layers
                .get()
                || container.is_none());
        let old = state.records.get(&id);
        if old.is_some() && owns_layer != state.owned_layers.contains_key(&id) {
            return false;
        }
        let before = native && instance.materializes_native_surface_before_children(node);
        let unclippable = node
            .get_common_properties()
            .borrow()
            .unclippable
            .get()
            .unwrap_or(false);
        let has_clip = if let Some(old) = old {
            let clips_content = instance.clips_content(node);
            if old.layer != layer
                || old.scrolls != scrolls
                || old.before_children != before
                || old.unclippable != unclippable
                || !old
                    .instance
                    .upgrade()
                    .is_some_and(|i| Rc::ptr_eq(&i, &instance))
                || (dirty.contains(&id) && state.unsafe_layers.contains(&layer_id))
            {
                return false;
            }
            let mut has_clip = old.clip.is_some();
            if clips_content != old.clips_content {
                // Only a non-painting affine clip on an existing island can
                // enter/leave the order without changing layer ownership.
                if !dirty.contains(&id)
                    || layer != Layer::DontCare
                    || layer_id == 0
                    || scrolls
                    || unclippable
                    || node.has_perspective_camera()
                    || has_clip != old.clips_content
                {
                    return false;
                }
                let clip = node.world_clip_geometry.get().0;
                has_clip = clip.is_some();
                if has_clip != clips_content {
                    return false;
                }
                walk.clip_changes.insert(id, clip);
            } else if dirty.contains(&id) {
                let resolved = if node.has_perspective_camera() {
                    ctx.presented_clip_path(node).is_some()
                } else {
                    instance.resolve_effect_clip_path(node).is_some()
                };
                if resolved != has_clip {
                    return false;
                }
            }
            let old_parent = state.topology.positions.get(&id).map(|&i| {
                let branch = &state.topology.branches[i];
                (branch.parent, branch.container)
            });
            if Some(old.render_layer_id) != previous_layer
                || old.clips != clips
                || old_parent != Some((parent, container))
            {
                walk.migrated.insert(id, (layer_id, clips.to_vec()));
            }
            has_clip
        } else {
            // Only a clipped, independently composited scroller can publish a new
            // layer without reclassifying shared or escaped coverage.
            if (scrolls
                && (!owns_layer
                    || !instance.clips_content(node)
                    || !state.unsafe_layers.is_empty()
                    || node.has_perspective_camera()
                    || scroll_region(id, ctx).is_none()))
                || before
                || unclippable
                || state.unsafe_layers.contains(&layer_id)
            {
                return false;
            }
            let clip = node.world_clip_geometry.get().0;
            let has_clip = clip.is_some();
            // An affine Frame on an existing layer only adds a clip ancestor.
            // Projected clips and clips that also paint need the full traversal.
            if (has_clip && layer != Layer::DontCare && !scrolls)
                || (node.has_perspective_camera()
                    && (has_clip || ctx.presented_clip_path(node).is_some()))
            {
                return false;
            }
            walk.added.insert(
                id,
                OcclusionRecord {
                    instance: Rc::downgrade(&instance),
                    layer,
                    render_layer_id: layer_id,
                    scrolls,
                    clips_content: instance.clips_content(node),
                    before_children: false,
                    unclippable: false,
                    clip,
                    // Every added record is dirty. The clip pass captures its
                    // settled transform before any coverage or mask query.
                    clip_transform: Affine::IDENTITY,
                    empty_local_clip: has_clip && empty_local_clip(node, ctx, scrolls),
                    clips: clips.to_vec(),
                    path: None,
                    path_is_local: false,
                    path_bounds: None,
                    #[cfg(feature = "3d")]
                    mesh_path: None,
                    #[cfg(feature = "3d")]
                    local_path: None,
                    coverage_bounds: CoverageBounds::Empty,
                    opacity: 0.0,
                    geometry: None,
                },
            );
            has_clip
        };
        drop(instance);
        let (child_layer, previous_child_layer) = if owns_layer {
            let mut assigned = walk.next_layer;
            if let Some(&previous) = state.owned_layers.get(&id) {
                // The branch begins just before the scroller's own ordinal.
                // Check for a genuine reorder independently of its backing slot.
                let ordinal = if walk.append_base.is_some() {
                    let Some(&position) = state.topology.positions.get(&id) else {
                        return false;
                    };
                    assigned = previous;
                    state.topology.branches[position].layer_start
                } else {
                    previous
                };
                if ordinal + walk.inserted_layers != walk.next_layer {
                    return false;
                }
                if previous != assigned {
                    walk.changed_owners.push((id, assigned));
                }
            } else {
                if let Some(base) = walk.append_base {
                    assigned = base + walk.inserted_layers;
                    walk.topology.appended_slots |= assigned != walk.next_layer;
                }
                walk.inserted_layers += 1;
                walk.changed_owners.push((id, assigned));
            }
            walk.next_layer += 1;
            (assigned, state.owned_layers.get(&id).copied())
        } else {
            (layer_id, previous_layer)
        };
        let child_container = if scrolls || has_clip {
            Some(id)
        } else {
            container
        };
        let mut child_clips = clips.to_vec();
        if has_clip {
            child_clips.push(id);
        }
        if before {
            walk.topology.order.push((
                id,
                Occlusion {
                    render_layer_id: layer_id,
                    parent_frame: container,
                    z_index: 0,
                },
            ));
        }
        for child in node.mounted_presentation_children(ctx).iter().rev() {
            // Escaping branches use the existing full traversal, even when only
            // their siblings changed. Their mixed presentation domains are not
            // represented by this bounded reconciliation's clip lineage.
            if child
                .get_common_properties()
                .borrow()
                .unclippable
                .get()
                .unwrap_or(false)
                || !visit(
                    child,
                    ctx,
                    state,
                    dirty,
                    child_layer,
                    previous_child_layer,
                    child_container,
                    &child_clips,
                    Some(id),
                    changed,
                    walk,
                )
            {
                return false;
            }
        }
        if !before && (layer != Layer::DontCare || has_clip) {
            walk.topology.order.push((
                id,
                Occlusion {
                    render_layer_id: layer_id,
                    parent_frame: container,
                    z_index: 0,
                },
            ));
        }
        walk.topology.end(index, walk.next_layer);
        true
    }
    // A complete, dense map of clipped Web islands keeps canvas and native
    // order local to their respective owners.
    let globals = ctx.shared_globals();
    let isolated_web = globals.platform.is_web()
        && globals.renderer_is_gpu
        && state.unsafe_layers.is_empty()
        && state.isolated_scrollers.len() == state.owned_layers.len()
        && state.owned_layers.len() + 1 == ctx.layer_count.get();
    // Only append during opted-in startup or while preserving earlier
    // appended slots. Never reuse a vacated slot.
    let append = isolated_web
        && (state.topology.appended_slots || {
            let startup = ctx.startup.borrow();
            startup.is_active() && startup.retain_scroller_layers
        });
    if state.topology.appended_slots && !append {
        return false;
    }
    // A whole clip subtree can leave an island without changing any owner,
    // whether its slot was assigned in traversal order or appended at startup.
    let mut retired_clip = false;
    for record in &state.removed {
        if state.unsafe_layers.contains(&record.render_layer_id) {
            return false;
        }
        if complex(record) {
            if !local
                || !isolated_web
                || record.render_layer_id == 0
                || record.layer != Layer::DontCare
                || !record.clips_content
                || record.scrolls
                || record.before_children
                || record.unclippable
            {
                return false;
            }
            retired_clip = true;
        }
    }
    let origins = state.structural_nodes.len();
    let capacity = state.topology.branches.len() + origins;
    let mut walk = Walk {
        added: HashMap::new(),
        clip_changes: HashMap::new(),
        migrated: HashMap::new(),
        copied: if local {
            vec![None; state.topology.branches.len()]
        } else {
            Vec::new()
        },
        topology: OcclusionTopology {
            appended_slots: state.topology.appended_slots,
            branches: Vec::with_capacity(capacity),
            positions: HashMap::with_capacity(if local { origins } else { capacity }),
            order: Vec::with_capacity(state.topology.order.len() + origins),
            retired: Vec::new(),
        },
        next_layer: 1,
        inserted_layers: 0,
        append_base: append.then(|| ctx.layer_count.get()),
        changed_owners: Vec::new(),
        inspected: 0,
        reused: 0,
    };
    if !visit(
        root,
        ctx,
        state,
        dirty,
        0,
        Some(0),
        None,
        &[],
        None,
        local.then_some(&changed),
        &mut walk,
    ) || walk.next_layer != ctx.layer_count.get() + walk.inserted_layers
    {
        return false;
    }
    if !walk.clip_changes.is_empty()
        && (!local || !isolated_web || !walk.changed_owners.is_empty() || retired_clip)
    {
        return false;
    }
    // Reject a copied branch that overlaps an inspected node or contains a
    // detached record. Validate the exceptions instead of hashing every leaf.
    let copied = |id: &u32| {
        state
            .topology
            .positions
            .get(id)
            .and_then(|&index| walk.copied.get(index))
            .is_some_and(Option::is_some)
    };
    if walk.reused != 0
        && (state.topology.positions.len() != state.topology.branches.len()
            || state.topology.positions.len() != state.records.len() + state.topology.retired.len()
            || walk.topology.positions.keys().any(copied)
            || state.topology.retired.iter().any(copied))
    {
        return false;
    }
    let visited =
        |id: &u32| walk.topology.positions.contains_key(id) || (walk.reused != 0 && copied(id));
    // Each visited ID is unique and belongs either to records or to added.
    // Only a shortfall can mean a previously live record disappeared.
    let mut missing = Vec::new();
    if walk.topology.branches.len() != state.records.len() + walk.added.len() {
        for (&id, record) in &state.records {
            if !visited(&id) {
                if complex(record) {
                    return false;
                }
                missing.push(id);
            }
        }
    }

    // Only explicit retirements qualify. A copied branch cannot contain
    // a retired ID, and a surviving descendant with different clips must
    // have been visited as a migration. Keep the full path for both moves
    // and same-ID remounts, and for any concurrent owner change.
    if retired_clip
        && (!missing.is_empty()
            || !walk.migrated.is_empty()
            || !walk.changed_owners.is_empty()
            || state
                .topology
                .retired
                .iter()
                .any(|id| walk.added.contains_key(id)))
    {
        return false;
    }
    if let Some(base) = walk.append_base {
        debug_assert!(
            state.owned_layers.iter().all(|(&id, &slot)| {
                (1..base).contains(&slot)
                    && state.isolated_scrollers.get(&id) == Some(&slot)
                    && ctx.get_layer_scroller_owner(slot) == Some(crate::ExpandedNodeIdentifier(id))
            }),
            "retained islands must own every preexisting slot exactly once"
        );
        debug_assert_eq!(
            walk.changed_owners.len(),
            walk.inserted_layers,
            "an island insertion tried to replace an existing owner"
        );
        debug_assert!(
            walk.changed_owners
                .iter()
                .enumerate()
                .all(|(i, (id, slot))| *slot == base + i && !state.owned_layers.contains_key(id)),
            "new islands must occupy exactly the newly appended slots"
        );
    }

    // Renumbering after insertion/removal is not a relative-order change. For
    // real moves, repair overlaps only in the changed surviving order interval.
    // A rebuild can drop a detached record while keeping its traversal entry.
    let complete = missing.is_empty() && state.topology.positions.len() == state.records.len();
    // A clip toggle preserves the record but inserts or retires its order
    // entry. Neither direction changes the relative order of survivors.
    let is_survivor = |id: &u32| {
        !walk.clip_changes.contains_key(id)
            && (complete || (visited(id) && state.records.contains_key(id)))
    };
    let mut previous = state.topology.order.iter().map(|&(id, _)| id).peekable();
    let mut changed_range = None;
    for (i, &(id, _)) in walk.topology.order.iter().enumerate() {
        // A matching pair can be consumed together, including a same-slot
        // remount. Only a mismatch needs to look up deleted records.
        if previous.next_if_eq(&id).is_some()
            || walk.added.contains_key(&id)
            || walk.clip_changes.contains_key(&id)
        {
            continue;
        }
        let Some(old) = previous.find(is_survivor) else {
            return false;
        };
        if old != id {
            changed_range.get_or_insert(i..i).end = i + 1;
        }
    }
    if previous.any(|id| is_survivor(&id)) {
        return false;
    }
    let reordered: Vec<_> = walk.topology.order[changed_range.unwrap_or_default()]
        .iter()
        .filter_map(|&(id, _)| state.records.contains_key(&id).then_some(id))
        .collect();
    if reordered.iter().any(|id| {
        state
            .unsafe_layers
            .contains(&state.records[id].render_layer_id)
    }) {
        return false;
    }
    ctx.prepare_scene_geometry();
    // Translate all old footprints into the new layer numbering before any
    // overlap query. A concurrent edit/removal still needs its original bounds
    // on the same owner's surface, even when another host takes its old number.
    let renumbered: BTreeMap<_, _> = walk
        .changed_owners
        .iter()
        .filter_map(|(id, new)| state.owned_layers.get(id).map(|&old| (old, *new)))
        .collect();
    if !renumbered.is_empty() {
        ctx.renumber_scroller_layers(&renumbered);
        for (&old, &new) in renumbered.iter().rev() {
            if let Some(count) = state.canvas_counts.remove(&old) {
                state.canvas_counts.insert(new, count);
            }
        }
        for record in state.records.values_mut().chain(&mut state.removed) {
            if let Some(&layer) = renumbered.get(&record.render_layer_id) {
                record.render_layer_id = layer;
            }
            if let Some(geometry) = &mut record.geometry {
                if let Some(&layer) = renumbered.get(&geometry.layer) {
                    geometry.layer = layer;
                }
            }
        }
    }
    for &id in walk.migrated.keys() {
        let record = &state.records[&id];
        include_old_overlaps(record, ctx, affected);
        if matches!(record.layer, Layer::Native | Layer::NativeNonOccluding) {
            affected.insert(id);
        }
    }
    for &id in &reordered {
        let record = &state.records[&id];
        if record.layer == Layer::Canvas {
            include_old_overlaps(record, ctx, affected);
        } else if record.layer != Layer::DontCare {
            affected.insert(id);
        }
    }
    for id in missing {
        state.removed.push(state.records.remove(&id).unwrap());
    }
    let migrated = !walk.migrated.is_empty();
    let refresh_membership = retired_clip || migrated || !walk.clip_changes.is_empty();
    for (id, clip) in walk.clip_changes {
        let record = state.records.get_mut(&id).unwrap();
        record.clips_content = clip.is_some();
        record.clip = clip;
        // The dirty clip pass records the settled transform and emptiness
        // for new clips. A retired clip no longer participates in that pass.
        record.empty_local_clip = false;
    }
    let mut removed_clips = HashSet::new();
    for record in std::mem::take(&mut state.removed) {
        include_old_overlaps(&record, ctx, affected);
        if !refresh_membership {
            removed_clips.extend(record.inherited_coverage_clips().iter().copied());
        }
        if record.path_bounds.is_some() && record.opacity > f64::EPSILON {
            if let Some(geometry) = &record.geometry {
                *state.canvas_counts.entry(geometry.layer).or_default() -= 1;
            }
        }
    }
    for clip in removed_clips {
        if let Some(dependents) = state.clip_dependents.get_mut(&clip) {
            // Prune before indexing additions, including a remount with the same ID.
            dependents.retain(|id| state.records.contains_key(id));
        }
    }
    state.stats.records_retained += state.records.len() as u64;
    let added_ids: HashSet<_> = walk.added.keys().copied().collect();
    for (id, record) in walk.added {
        dirty.insert(id);
        state.records.insert(id, record);
    }
    // Commit the owner map before assigning drawables. Placement and paint
    // invalidation consult the owner of the newly assigned numeric layer.
    for (id, layer) in walk.changed_owners {
        state.owned_layers.insert(id, layer);
        ctx.register_layer_scroller_owner(layer, crate::ExpandedNodeIdentifier(id));
        if !refresh_membership {
            if added_ids.contains(&id) {
                // Preflight admitted a clipped, invertible owner. Its new
                // containers below will clear leaf status on the relevant layer.
                state.isolated_scrollers.insert(id, layer);
                state.leaf_scroll_regions.insert(id);
            } else if let Some(old_layer) = state.isolated_scrollers.get_mut(&id) {
                *old_layer = layer;
            }
        }
        containers.insert(id);
    }
    walk.topology.assign_z_indices(&state.topology);
    // Fresh IDs have no old order. Only a transfer or a same-ID remount
    // can require reassignment even when the numerical order is unchanged.
    let may_reassign = migrated
        || state
            .topology
            .retired
            .iter()
            .any(|id| added_ids.contains(id));
    let mut lookup = state.topology.ordered_lookup();
    for &(id, order) in &walk.topology.order {
        let old = lookup(id);
        let retained = || !walk.migrated.contains_key(&id) && !added_ids.contains(&id);
        if old == Some(order) && (!may_reassign || retained()) {
            continue;
        }
        let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
            continue;
        };
        let same_surface = old.is_some_and(|old| {
            renumbered.get(&old.render_layer_id) == Some(&order.render_layer_id)
        }) && retained();
        let layer = state.records[&id].layer;
        let assignment = if same_surface {
            CanvasAssignment::Renumbered
        } else if append && added_ids.contains(&id) {
            CanvasAssignment::Appended
        } else {
            CanvasAssignment::Ordinary
        };
        if assign_occlusion(&node, order, layer, ctx, assignment) {
            state.stats.orders_updated += 1;
        }
    }
    drop(lookup);
    if walk.reused != 0 {
        // Commit only after validation and all old order lookups. Reuse
        // the old index in place instead of reinserting every copied ID.
        let mut positions = std::mem::take(&mut state.topology.positions);
        positions.retain(|id, index| {
            if let Some(next) = walk.copied[*index].or_else(|| walk.topology.positions.remove(id)) {
                *index = next;
                true
            } else {
                false
            }
        });
        positions.extend(walk.topology.positions);
        if positions.capacity() / 4 > positions.len() {
            positions.shrink_to_fit();
        }
        debug_assert_eq!(positions.len(), walk.topology.branches.len());
        walk.topology.positions = positions;
    }
    for (id, (layer, clips)) in walk.migrated {
        let record = state.records.get_mut(&id).unwrap();
        // Keep the old geometry/coverage until the ordinary dirty-record path
        // repairs both sides of the move, including canvas counts per layer.
        record.render_layer_id = layer;
        record.clips = clips;
        dirty.insert(id);
    }
    dirty.retain(|id| walk.topology.positions.contains_key(id));
    state.stats.topology_nodes_visited += walk.inspected;
    state.stats.topology_nodes_reused += walk.reused;
    state.topology = walk.topology;
    if refresh_membership {
        // Recheck light ancestry and clip dependencies. Losing the last
        // nested clip can also make its parent a leaf scroll region again.
        ctx.mark_lighting_topology_dirty();
        refresh_container_membership(ctx, state);
    } else {
        // Retained records kept their clip lineage and surface owner. Only
        // new containers extend their ancestors' scroll-presentation work.
        for id in added_ids {
            let record = &state.records[&id];
            for &clip in record.inherited_coverage_clips() {
                state.clip_dependents.entry(clip).or_default().push(id);
            }
            if record.scrolls || record.clip.is_some() {
                if let Some(owner) = ctx.get_layer_scroller_owner(record.render_layer_id) {
                    state.leaf_scroll_regions.remove(&owner.to_u32());
                }
            }
            if record.needs_container_presentation(globals.platform.is_web()) {
                state.presentation_containers.insert(id);
                for ancestor in state.topology.ancestors(id) {
                    if state.owned_layers.contains_key(&ancestor) {
                        state
                            .scroll_containers
                            .entry(ancestor)
                            .or_default()
                            .push(id);
                    }
                }
            }
            refresh_local_compositing(ctx, state, id, record.render_layer_id);
        }
    }
    publish_layer_count(ctx, walk.next_layer);
    state.stats.structural_reconciliations += 1;
    state.stats.rebuild_reason = Some("structure-reconciled");
    state.stats.rebuild_node = None;
    state.stats.rebuild_origins = std::mem::take(&mut state.invalidations);
    state.culling_rebuild = true;
    true
}

fn include_old_overlaps(
    record: &OcclusionRecord,
    ctx: &RuntimeContext,
    affected: &mut HashSet<u32>,
) {
    if let (Some(bounds), Some(geometry)) = (record.coverage_bounds.query_rect(), &record.geometry)
    {
        affected.extend(ctx.compositing_nodes_intersecting(geometry.layer, &[bounds], true));
    }
}

enum CanvasAssignment {
    Ordinary,
    Renumbered,
    Appended,
}

// Returns true for order-only changes. Native property subscribers still receive
// the new z value; only canvas content/geometry invalidation is avoided.
fn assign_occlusion(
    node: &Rc<ExpandedNode>,
    new: Occlusion,
    layer: Layer,
    ctx: &RuntimeContext,
    assignment: CanvasAssignment,
) -> bool {
    let owner_changed = node.canvas_owner.set_if_neq(
        ctx.get_layer_scroller_owner(new.render_layer_id)
            .map(|owner| owner.to_u32()),
    );
    if owner_changed {
        node.bind_canvas_paint_placement(ctx);
    }
    let old = node.occlusion.get();
    if new == old && !owner_changed {
        return false;
    }
    let order_only = !owner_changed
        && new.render_layer_id == old.render_layer_id
        && new.parent_frame == old.parent_frame;
    if order_only {
        if layer == Layer::Canvas {
            ctx.queue_canvas_node_order(new.render_layer_id, node.id.to_u32(), new.z_index);
        }
    } else {
        let retain_geometry = matches!(assignment, CanvasAssignment::Renumbered)
            && !owner_changed
            && new.parent_frame == old.parent_frame;
        if !retain_geometry {
            ctx.invalidate_scene_geometry(node.id.to_u32());
        }
        if layer == Layer::Canvas {
            let moves_layer = old.render_layer_id != new.render_layer_id;
            if moves_layer {
                ctx.enqueue_canvas_node_removal(old.render_layer_id, node.id.to_u32());
            }
            // A new surface needs fresh placement and coverage. The node's
            // local shape is still valid unless its content or size changed.
            if retain_geometry
                || (moves_layer && borrow!(node.instance_node).canvas_geometry_is_local())
            {
                ctx.mark_canvas_placement_dirty(node);
            } else {
                ctx.mark_canvas_node_dirty(node.id);
            }
        }
        // Appending an island preserves the existing Web canvases. A new
        // native child has no pixels on its provisional layer or its parent.
        // Drawings and inherited clip changes still carry their own damage.
        let added_without_paint =
            matches!(assignment, CanvasAssignment::Appended) && layer != Layer::Canvas && {
                let instance = borrow!(node.instance_node);
                !instance.has_canvas_drawing() && !instance.has_scene_lighting()
            };
        if !added_without_paint {
            ctx.set_canvas_dirty(old.render_layer_id);
            ctx.set_canvas_dirty(new.render_layer_id);
        }
    }
    if new != old {
        if old.render_layer_id != new.render_layer_id {
            ctx.note_light_recipient(node, Some(old.render_layer_id));
        }
        node.occlusion.set(new);
    }
    order_only
}

// Native view detachment is currently a macOS optimization. Only the already
// classified leaf-only, clipped scroll islands are eligible; containers and
// escaped content retain their existing presentation path.
pub(crate) fn update_native_culling(
    ctx: &RuntimeContext,
    policy: super::layer_tiling::ScrollerTilingPolicy,
) {
    let globals = ctx.shared_globals();
    if globals.platform != pax_runtime_api::Platform::Native || !globals.os.is_macos() {
        return;
    }
    let mut state = ctx.occlusion_state.borrow_mut();
    if !std::mem::take(&mut state.culling_dirty) {
        return;
    }
    let mut warm = HashMap::<usize, HashSet<u32>>::new();
    for (&id, &layer) in &state.isolated_scrollers {
        if !state.leaf_scroll_regions.contains(&id) {
            continue;
        }
        let Some(surface) = ctx.get_scroller_surface_state(id) else {
            continue;
        };
        let Some(region) = scroll_region(id, ctx) else {
            continue;
        };
        let (pad_x, pad_y) = policy.prewarm_padding(
            region.width(),
            region.height(),
            surface.content_width > region.width() + 0.5,
            surface.content_height > region.height() + 0.5,
        );
        let region = Rect::new(
            region.x0 - pad_x,
            region.y0 - pad_y,
            region.x1 + pad_x,
            region.y1 + pad_y,
        );
        warm.insert(
            layer,
            ctx.compositing_nodes_intersecting(layer, &[region], true)
                .into_iter()
                .collect(),
        );
    }
    let mut patch = pax_message::NativeCullPatch::default();
    if std::mem::take(&mut state.culling_rebuild)
        || warm
            .keys()
            .any(|layer| !state.warm_native.contains_key(layer))
        || state
            .warm_native
            .keys()
            .any(|layer| !warm.contains_key(layer))
    {
        // Topology changes already traverse the scene. Ordinary scroll/animation
        // ticks below compare only the small warm sets, never all cold nodes.
        let culled: HashSet<_> = state
            .records
            .iter()
            .filter_map(|(&id, record)| {
                (record.geometry.as_ref().is_some_and(|g| g.is_native)
                    && warm
                        .get(&record.render_layer_id)
                        .is_some_and(|ids| !ids.contains(&id)))
                .then_some(id)
            })
            .collect();
        patch.cull.extend(culled.difference(&state.culled).copied());
        patch
            .restore
            .extend(state.culled.difference(&culled).copied());
        state.culled = culled;
    } else {
        for (&layer, ids) in &warm {
            let previous = &state.warm_native[&layer];
            patch.cull.extend(previous.difference(ids).copied());
            patch.restore.extend(ids.difference(previous).copied());
        }
        for id in &patch.cull {
            state.culled.insert(*id);
        }
        for id in &patch.restore {
            state.culled.remove(id);
        }
    }
    state.warm_native = warm;
    if !patch.cull.is_empty() || !patch.restore.is_empty() {
        patch.cull.sort_unstable();
        patch.restore.sort_unstable();
        ctx.enqueue_native_message(pax_message::NativeMessage::NativeCullUpdate(patch));
    }
}

type PresentedContainerGeometry = (OcclusionBox, Option<OcclusionBox>);

fn presented_container_geometry(
    id: u32,
    ctx: &RuntimeContext,
    state: &OcclusionState,
    presented: &mut HashMap<u32, PresentedContainerGeometry>,
) -> Option<PresentedContainerGeometry> {
    if let Some(geometry) = presented.get(&id) {
        return Some(*geometry);
    }
    let record = state.records.get(&id)?;
    let node = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))?;
    let transform = ctx.presentation_scroll_transform_for_node(&node);
    let geometry = (
        OcclusionBox::for_node(&node, ctx),
        if node.has_perspective_camera() {
            ctx.presented_clip_path(&node)
                .as_ref()
                .and_then(OcclusionBox::new_from_path)
        } else {
            record.clip.as_ref().and_then(|path| {
                OcclusionBox::new_from_path(
                    &(transform
                        * retained_pose_delta(&node, record.clip_transform)
                        * path.as_ref().clone()),
                )
            })
        },
    );
    presented.insert(id, geometry);
    Some(geometry)
}

fn update_container_presentation(
    id: u32,
    ctx: &RuntimeContext,
    state: &mut OcclusionState,
    presented: &mut HashMap<u32, PresentedContainerGeometry>,
) {
    let Some(record) = state.records.get(&id) else {
        return;
    };
    // Web reads presentation rectangles by scroller ID. Frame clip geometry
    // still contributes to the scroller's ancestor intersection below.
    if record.before_children || (!record.scrolls && ctx.shared_globals().platform.is_web()) {
        return;
    }
    let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
        return;
    };
    let Some((bounds, _)) = presented_container_geometry(id, ctx, state, presented) else {
        return;
    };
    let globals = ctx.shared_globals();
    let viewport = globals.viewport.get().bounds;
    let mut clipped = OcclusionBox::from_viewport(viewport.0, viewport.1);
    // Match full reconciliation's conservative clip bounds. Exact paths still
    // belong to Frame/Scroller and native masks; no bbox replaces those masks.
    // A native Scroller can constrain descendants without supplying a vector
    // clip path. Follow container ownership, not only the mask-path lineage.
    let mut lineage = Vec::new();
    let mut container = Some(id);
    while let Some(id) = container {
        lineage.push(id);
        container = state
            .topology
            .positions
            .get(&id)
            .and_then(|&i| state.topology.branches[i].container);
    }
    for clip_id in lineage.into_iter().rev() {
        let Some(owner_record) = state.records.get(&clip_id) else {
            continue;
        };
        let Some((bounds, effect_bounds)) =
            presented_container_geometry(clip_id, ctx, state, presented)
        else {
            continue;
        };
        if owner_record.scrolls {
            clipped = clipped.intersect(&bounds).unwrap_or(clipped);
        }
        if let Some(bounds) = effect_bounds {
            clipped = clipped.intersect(&bounds).unwrap_or(clipped);
        }
    }
    let hash = hash_node_presentation(node.as_ref(), ctx, Some(bounds), Some(clipped));
    let content_layer = state.owned_layers.get(&id).map(|&layer| layer as u32);
    let owner_changed = record.scrolls && node.browser_content_layer_id.get() != content_layer;
    if node.presentation_cache_hash.get() == hash && !owner_changed {
        return;
    }
    if globals.platform == pax_runtime_api::Platform::Native {
        // Native hosts cache surface residency by this generation. Moving a
        // container or its clip can expose cold tiles without any scroll event.
        // Reuse the presentation comparison so paint-only changes keep the plan.
        ctx.mark_layer_canvas_plans_dirty();
    }
    if record.scrolls {
        node.browser_content_layer_id.set(content_layer);
        state.remember_scroller_projection(&node);
        ctx.enqueue_native_message(pax_message::NativeMessage::ScrollerUpdate(ScrollerPatch {
            id,
            content_layer_id: if owner_changed || !globals.platform.is_web() {
                content_layer
            } else {
                None
            },
            presentation_projection: Some(if node.has_perspective_camera() {
                ctx.presented_projection_for_node(&node)
                    .map(|p| p.matrix().coeffs().to_vec())
                    .unwrap_or_default()
            } else {
                vec![]
            }),
            presented_bounds: Some(bounds.as_array()),
            presented_clip_bounds: Some(clipped.as_array()),
            ..Default::default()
        }));
    } else if record.clip.is_some() {
        ctx.enqueue_native_message(pax_message::NativeMessage::FrameUpdate(
            pax_message::FramePatch {
                id,
                presented_bounds: Some(bounds.as_array()),
                presented_clip_bounds: Some(clipped.as_array()),
                ..Default::default()
            },
        ));
    }
    node.presentation_cache_hash.set(hash);
}

fn scroll_region(id: u32, ctx: &RuntimeContext) -> Option<Rect> {
    let node = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))?;
    let bounds = node.presentation_transform_and_bounds.get().bounds;
    let scroll = ctx
        .get_scroller_surface_scroll(id)
        .or_else(|| borrow!(node.instance_node).resolve_scroll_offset(&node))
        .unwrap_or_default();
    // Native mask rejection uses presentation-space AABBs. Under rotation,
    // their conservative overlap can include leaves just outside the local
    // viewport. Query that same envelope rather than dropping those leaves.
    let transform = ctx.presentation_scroll_transform_for_node(&node)
        * Affine::from(node.presentation_transform_and_bounds.get().transform);
    if !transform
        .inverse()
        .as_coeffs()
        .iter()
        .all(|v| v.is_finite())
    {
        return None;
    }
    let region = transform.inverse().transform_rect_bbox(
        transform.transform_rect_bbox(Rect::new(0.0, 0.0, bounds.0, bounds.1)),
    );
    Some(region + kurbo::Vec2::new(scroll.0, scroll.1))
}

fn occlusion_bounds(
    node: &ExpandedNode,
    record: &OcclusionRecord,
    geometry: &PreparedCanvasGeometry,
    ctx: &RuntimeContext,
    canvas_mappings: &mut HashMap<usize, Option<Affine>>,
) -> CoverageBounds {
    if record.layer != Layer::Canvas || node.is_render_source() {
        return CoverageBounds::Empty;
    }
    if node.has_perspective_camera() {
        #[cfg(feature = "3d")]
        if geometry.projected_solid.is_some() {
            return CoverageBounds::conservative(geometry.coverage_bounds);
        }
        // Custom hooks remain conservative unless they explicitly supply bounds
        // and coverage invalidation. Their exact callback stays live in queries.
        let bounds = if record.path_is_local {
            let Some(bounds) = record.path_bounds else {
                return CoverageBounds::Empty;
            };
            Some(bounds)
        } else {
            borrow!(node.instance_node).resolve_local_occlusion_bounds(node)
        };
        let Some(bounds) = bounds else {
            return CoverageBounds::Unbounded;
        };
        let Some(projection) = geometry.projection else {
            return CoverageBounds::Unbounded;
        };
        for point in [
            bounds.origin(),
            kurbo::Point::new(bounds.x1, bounds.y0),
            kurbo::Point::new(bounds.x1, bounds.y1),
            kurbo::Point::new(bounds.x0, bounds.y1),
        ] {
            // A projective horizon needs conservative inclusion, not a finite
            // rectangle made by dropping its undividable vertices.
            if projection.mapping().homogeneous(point)[2] <= 0. {
                return CoverageBounds::Unbounded;
            }
        }
        return CoverageBounds::conservative(projection.coverage(bounds, None));
    }
    let Some(bounds) = record.path_bounds else {
        return CoverageBounds::Empty;
    };
    if record.path_is_local {
        return CoverageBounds::conservative(Some(
            geometry.surface_transform.transform_rect_bbox(bounds),
        ));
    }
    // Use the same presented-to-canvas chart for every contributor. The canvas
    // owner's scroll cancels out, while independently scrolling descendants in
    // a shared canvas retain their actual displacement.
    CoverageBounds::conservative(
        canvas_mappings
            .entry(geometry.layer)
            .or_insert_with(|| {
                ctx.window_to_canvas_mapping(geometry.layer)
                    .and_then(|mapping| mapping.as_affine())
            })
            .map(|mapping| {
                (mapping * ctx.presentation_scroll_transform_for_node(node))
                    .transform_rect_bbox(bounds)
            }),
    )
}

fn native_mask_inverse(world: Affine, presentation: Affine) -> Option<Affine> {
    // A collapsed native surface paints no area and has no local inverse.
    // Clear its previous mask until it expands instead of serializing NaN/inf
    // SVG coordinates. Do not reject small, still-invertible entrance scales.
    let transform = presentation * world;
    let inverse = transform.inverse();
    (transform.as_coeffs().iter().all(|v| v.is_finite())
        && inverse.as_coeffs().iter().all(|v| v.is_finite()))
    .then_some(inverse)
}

// Retained paths keep the pose at which they were prepared. An external or
// changed-neighbor query composes their current placement only when needed;
// host motion alone does not remap every path in the island.
fn retained_pose_delta(node: &ExpandedNode, prepared: Affine) -> Affine {
    if node.local_compositing.get() && node.retained_native_placement().is_some() {
        let current = Affine::from(node.presentation_transform_and_bounds.get().transform);
        if current != prepared {
            return current * prepared.inverse();
        }
    }
    Affine::IDENTITY
}

// Only a zero extent in the actual local clip proves the target stays hidden
// through scroll and projection. A zero-sized layout can still carry a custom
// clip, and a collapsed projection can expand again as the camera moves.
fn empty_local_clip(node: &ExpandedNode, ctx: &RuntimeContext, scrolls: bool) -> bool {
    // Web Frames clip their native descendants independently of punch-through.
    // Other chassis can transfer clipping to a nested scroller, and a delegated
    // scroll host need not constrain its children to the element's own bounds.
    if scrolls || !ctx.synchronous_frame_masks.get() {
        return false;
    }
    node.local_clip_geometry.get().0.is_some_and(|path| {
        let bounds = path.bounding_box();
        bounds.is_finite() && (bounds.width() == 0. || bounds.height() == 0.)
    })
}

fn update_indexed_mask(id: u32, ctx: &RuntimeContext, state: &mut OcclusionState) {
    let Some(record) = state.records.get(&id) else {
        return;
    };
    let Some(node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
        return;
    };
    // The native container owns this clip. Keep the receiver mounted and
    // preserve any camera aperture while dropping obsolete paint cutouts.
    if ctx.synchronous_frame_masks.get()
        && record.clips.iter().any(|id| {
            state.records.get(id).is_some_and(|clip| {
                clip.layer == Layer::DontCare && clip.clips_content && clip.empty_local_clip
            })
        })
    {
        emit_empty_mask(
            &node,
            node.presentation_transform_and_bounds.get().bounds,
            ctx,
        );
        return;
    }
    #[cfg(feature = "3d")]
    if node.has_perspective_camera() {
        update_projected_mask(&node, ctx, state);
        return;
    }
    let geometry = ctx.canvas_geometry_for_node(&node);
    let tab = node.presentation_transform_and_bounds.get();
    let mixed = state.unsafe_layers.contains(&record.render_layer_id);
    let unclipped_owner = ctx
        .get_layer_scroller_owner(record.render_layer_id)
        .and_then(|owner| state.records.get(&owner.to_u32()))
        .is_some_and(|owner| !owner.clips_content);
    if mixed || unclipped_owner {
        // These layers have no shared clipped scroll domain. Reject native
        // surfaces hidden by ancestor clips in presentation space; isolated
        // islands keep their reusable masks in scroll-content coordinates.
        let mut visible = OcclusionBox::for_node(&node, ctx);
        for clip in &record.clips {
            let Some(owner) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(*clip))
            else {
                continue;
            };
            let bounds = if owner.has_perspective_camera() {
                let Some(path) = ctx.presented_clip_path(&owner) else {
                    continue;
                };
                path.bounding_box()
            } else {
                let Some(path) = owner.world_clip_geometry.get().0 else {
                    continue;
                };
                ctx.presentation_scroll_transform_for_node(&owner)
                    .transform_rect_bbox(path.bounding_box())
            };
            let clip = OcclusionBox {
                x1: bounds.x0,
                y1: bounds.y0,
                x2: bounds.x1,
                y2: bounds.y1,
            };
            let Some(intersection) = visible.intersect(&clip) else {
                emit_empty_mask(&node, tab.bounds, ctx);
                return;
            };
            visible = intersection;
        }
    }
    let presentation_for = |node: &ExpandedNode| {
        if mixed {
            ctx.presentation_scroll_transform_for_node(node)
        } else {
            Affine::IDENTITY
        }
    };
    let presentation = presentation_for(&node);
    let Some(inverse) = native_mask_inverse(Affine::from(tab.transform), presentation) else {
        emit_empty_mask(&node, tab.bounds, ctx);
        return;
    };
    let query_bounds = CoverageBounds::conservative(
        ctx.window_to_canvas_mapping(geometry.layer)
            .and_then(|mapping| mapping.as_affine())
            .map(|mapping| {
                (mapping
                    * ctx.presentation_scroll_transform_for_node(&node)
                    * Affine::from(tab.transform))
                .transform_rect_bbox(Rect::new(0., 0., tab.bounds.0, tab.bounds.1))
            }),
    )
    .query_rect()
    .unwrap();
    let candidates = if record.layer == Layer::Native {
        ctx.compositing_nodes_intersecting(geometry.layer, &[query_bounds], false)
    } else {
        Vec::new()
    };
    state.stats.masks_evaluated += 1;
    state.stats.mask_candidates += candidates.len() as u64;
    let bounds = (presentation * Affine::from(tab.transform)).transform_rect_bbox(Rect::new(
        0.,
        0.,
        tab.bounds.0,
        tab.bounds.1,
    ));
    #[cfg(feature = "3d")]
    let renderer_is_gpu = ctx.shared_globals().renderer_is_gpu;
    let mut contributions = Vec::new();
    for candidate in candidates {
        let Some(coverage) = state.records.get(&candidate) else {
            continue;
        };
        if !(coverage.opacity > f64::EPSILON) {
            continue;
        }
        let has_path = coverage.path.is_some();
        #[cfg(feature = "3d")]
        let has_path = has_path || coverage.mesh_path.is_some();
        if !has_path {
            continue;
        }
        let Some(occluder) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(candidate))
        else {
            continue;
        };
        let layer_order = occluder
            .presentation_layer
            .get()
            .cmp(&node.presentation_layer.get());
        if layer_order.is_lt() {
            continue;
        }
        let transform = presentation_for(&occluder);
        #[cfg(feature = "3d")]
        let (front, back, solid) = {
            let presented = transform
                * Affine::from(occluder.presentation_transform_and_bounds.get().transform);
            (
                ctx.presented_depth_plane(&occluder, presented),
                ctx.presented_depth_plane(&node, presentation * Affine::from(tab.transform)),
                ctx.canvas_geometry_for_node(&occluder)
                    .projected_solid
                    .clone()
                    .filter(|_| layer_order.is_eq()),
            )
        };
        #[cfg(feature = "3d")]
        let spatial = renderer_is_gpu && (solid.is_some() || front.is_some() || back.is_some());
        #[cfg(not(feature = "3d"))]
        let spatial = false;
        if layer_order.is_eq()
            && !spatial
            && occluder.occlusion.get().z_index <= node.occlusion.get().z_index
        {
            continue;
        }
        #[allow(unused_mut)]
        let mut mapping = if coverage.path_is_local {
            let Some(projection) = occluder.presentation_projection() else {
                continue;
            };
            if occluder.has_perspective_camera() {
                Mapping::Projected(projection.post_mapping(transform.into()), None)
            } else {
                Mapping::Affine(
                    transform
                        * Affine::from(occluder.presentation_transform_and_bounds.get().transform),
                )
            }
        } else {
            Mapping::Affine(
                transform
                    * coverage.geometry.as_ref().map_or(Affine::IDENTITY, |g| {
                        retained_pose_delta(&occluder, g.world_transform)
                    }),
            )
        };
        #[cfg(feature = "3d")]
        let path = if let Some(solid) = &solid {
            mapping = Mapping::Affine(transform);
            let (support, mut plane) = ctx.support_depth(&node);
            let [a, b, c] = plane.coefficients;
            let t = transform.as_coeffs();
            plane.coefficients = [
                a * t[0] + b * t[1],
                a * t[2] + b * t[3],
                a * t[4] + b * t[5] + c - ctx.presentation_depth_offset(&occluder),
            ];
            ctx.solid_front_coverage(&occluder, support, geometry.layer, solid, plane)
        } else if let Some(path) = coverage.coverage_path() {
            path
        } else {
            continue;
        };
        #[cfg(not(feature = "3d"))]
        let Some(path) = coverage.coverage_path() else {
            continue;
        };
        #[cfg(feature = "3d")]
        let depth = (spatial && solid.is_none()).then(|| {
            (
                front.unwrap_or_default(),
                back.unwrap_or_default(),
                occluder.occlusion.get().z_index,
                node.occlusion.get().z_index,
            )
        });
        #[cfg(not(feature = "3d"))]
        let depth = None;
        #[cfg(feature = "3d")]
        let opacity = if spatial {
            conditional_native_coverage_opacity(
                coverage.opacity,
                occluder.computed_opacity.get(),
                &occluder.computed_opacity_scopes.get(),
                &node.computed_opacity_scopes.get(),
            )
        } else {
            coverage.opacity
        };
        #[cfg(not(feature = "3d"))]
        let opacity = coverage.opacity;
        contributions.push(Contribution {
            owner: (candidate, occluder.mount_epoch.get()),
            path: PathInput { path, mapping },
            clips: mask_clip_inputs(&coverage.clips, false, mixed, ctx, state)
                .into_iter()
                .filter(|((id, _), _)| !record.clips.contains(id))
                .collect(),
            depth,
            opacity,
        });
    }
    emit_plan(
        &node,
        MaskPlan {
            size: tab.bounds,
            bounds,
            inverse: Mapping::Affine(inverse),
            camera: None,
            contributions,
        },
        ctx,
    );
}

fn coverage_opacity(node: &ExpandedNode) -> f64 {
    let alpha = node.local_coverage_alpha.get().or_else(|| {
        let alpha = borrow!(node.instance_node).local_coverage_alpha(node);
        node.local_coverage_alpha.set(alpha);
        alpha
    });
    match alpha {
        Some(alpha) => (alpha * node.computed_opacity.get()).clamp(0., 1.),
        None => borrow!(node.instance_node).resolve_coverage_opacity(node),
    }
}

fn cached_local_occlusion_path(node: &ExpandedNode) -> Option<Option<Rc<BezPath>>> {
    let instance = borrow!(node.instance_node);
    (instance.local_occlusion_path_is_retained()
        && instance.local_occlusion_path_is_placement_independent())
    .then(|| node.local_occlusion_geometry.get().0)
}

#[cfg_attr(not(feature = "3d"), allow(unused_variables))]
fn refresh_record_path(
    record: &mut OcclusionRecord,
    node: &ExpandedNode,
    prepared: Option<&PreparedCanvasGeometry>,
) {
    #[cfg(feature = "3d")]
    {
        let instance = borrow!(node.instance_node);
        record.mesh_path = None;
        if instance.occlusion_is_mesh_silhouette() {
            // Records use pre-scroll coordinates. Prepared perspective projections
            // already include ancestor scrolling, while orthographic ones do not.
            let projected = prepared
                .filter(|_| !node.has_perspective_camera())
                .and_then(|geometry| geometry.projected_solid.clone())
                .or_else(|| {
                    instance
                        .resolve_opaque_mesh(node)
                        .and_then(|solid| node.project_convex_mesh(&solid))
                });
            if let Some(mesh) = projected {
                if let Some(bounds) = mesh.conservative_coverage_bounds() {
                    record.path = None;
                    record.local_path = None;
                    record.path_is_local = false;
                    record.path_bounds = (!bounds.is_zero_area()).then_some(bounds);
                    record.mesh_path = Some(mesh);
                    return;
                }
            }
        }
    }
    let previous = record.path.clone();
    // A deferred mesh may have had bounds without a materialized path.
    if previous.is_none() {
        record.path_bounds = None;
    }
    if let Some(local) = cached_local_occlusion_path(node) {
        record.path_is_local = true;
        record.path = local;
    } else {
        record.path_is_local = false;
        retain_path(
            &mut record.path,
            borrow!(node.instance_node).resolve_occlusion_path(node),
        );
    }
    let same_path = match (&previous, &record.path) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !same_path {
        record.path_bounds = record.path.as_ref().and_then(|path| {
            let bounds = path.bounding_box();
            (!bounds.is_zero_area()).then_some(bounds)
        });
    }
    #[cfg(feature = "3d")]
    retain_local_path(record, node);
}

fn retain_path(slot: &mut Option<Rc<BezPath>>, value: Option<BezPath>) {
    if slot.as_deref() != value.as_ref() {
        *slot = value.map(compact_path);
    }
}

fn compact_path(path: BezPath) -> Rc<BezPath> {
    Rc::new(BezPath::from_vec(
        path.into_iter()
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .into_vec(),
    ))
}

#[cfg(feature = "3d")]
fn retain_local_path(record: &mut OcclusionRecord, node: &ExpandedNode) {
    let instance = borrow!(node.instance_node);
    if node.has_perspective_camera() && instance.local_occlusion_path_is_retained() {
        if record.path_is_local {
            record.local_path = record.path.clone();
        } else {
            retain_path(
                &mut record.local_path,
                instance.resolve_local_occlusion_path(node),
            );
        }
    } else {
        record.local_path = None;
    }
}

fn mask_clip_inputs(
    ids: &[u32],
    projected: bool,
    include_scroll: bool,
    ctx: &RuntimeContext,
    state: &OcclusionState,
) -> Vec<((u32, u64), PathInput)> {
    ids.iter()
        .filter_map(|id| {
            let owner = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(*id))?;
            let path = if projected {
                if let Some(local) = owner.local_clip_geometry.get().0 {
                    PathInput {
                        path: local,
                        mapping: Mapping::Projected(
                            ctx.presented_projection_for_node(&owner)?,
                            None,
                        ),
                    }
                } else {
                    let world = owner.world_clip_geometry.get().0?;
                    let mapping = ctx.presented_projection_for_node(&owner)?.mapping()
                        * owner.presentation_projection()?.mapping().inverse()?;
                    PathInput {
                        path: world,
                        mapping: Mapping::Planar(mapping),
                    }
                }
            } else {
                PathInput {
                    path: state.records.get(id)?.clip.clone()?,
                    mapping: Mapping::Affine(
                        (if include_scroll {
                            ctx.presentation_scroll_transform_for_node(&owner)
                        } else {
                            Affine::IDENTITY
                        }) * retained_pose_delta(&owner, state.records.get(id)?.clip_transform),
                    ),
                }
            };
            Some(((*id, owner.mount_epoch.get()), path))
        })
        .collect()
}

fn emit_plan(node: &ExpandedNode, plan: MaskPlan, ctx: &RuntimeContext) {
    let size = plan.size;
    let output = ctx.prepare_mask_plan(node, plan);
    if node.native_mask_hash.get() != output.hash {
        node.native_mask_hash.set(output.hash);
        ctx.enqueue_native_message(pax_message::NativeMessage::NativeMaskUpdate(
            NativeMaskPatch {
                id: node.id.to_u32(),
                size_x: size.0,
                size_y: size.1,
                entries: output.entries.as_ref().clone(),
            },
        ));
    }
}

#[cfg(feature = "3d")]
fn update_projected_mask(node: &ExpandedNode, ctx: &RuntimeContext, state: &mut OcclusionState) {
    let geometry = ctx.canvas_geometry_for_node(node);
    let size = geometry.bounds;
    let presentation = ctx.prepared_presentation(node);
    let Some(back) = presentation.projection() else {
        return;
    };
    let Some(inverse) = presentation.inverse_mapping() else {
        emit_empty_mask(node, size, ctx);
        return;
    };
    let bounds = Rect::new(0., 0., size.0, size.1);
    // Native controls need no canvas paint bounds. Query their projected layout
    // rectangle, using the same coordinates as the native spatial index.
    let query = geometry.native_bounds().unwrap_or(Rect::ZERO);
    let candidates = if state
        .records
        .get(&node.id.to_u32())
        .is_some_and(|r| r.layer == Layer::Native)
    {
        ctx.compositing_nodes_intersecting(geometry.layer, &[query], false)
    } else {
        vec![]
    };
    state.stats.masks_evaluated += 1;
    state.stats.mask_candidates += candidates.len() as u64;
    let mut contributions = Vec::new();
    let back_bounds = back.coverage(bounds, None).unwrap_or(Rect::ZERO);
    for id in candidates {
        let Some(record) = state.records.get(&id) else {
            continue;
        };
        if record.opacity <= f64::EPSILON {
            continue;
        }
        let Some(front_node) = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))
        else {
            continue;
        };
        let layer_order = front_node
            .presentation_layer
            .get()
            .cmp(&node.presentation_layer.get());
        if layer_order.is_lt() {
            continue;
        }
        let Some(back_depth) = ctx.depth_plane_in_presentation(node, presentation.depth_plane())
        else {
            continue;
        };
        let solid = ctx
            .canvas_geometry_for_node(&front_node)
            .projected_solid
            .clone();
        let (path, depth) = if layer_order.is_gt() && solid.is_some() {
            let Some(path) = record.coverage_path() else {
                continue;
            };
            (
                PathInput {
                    path,
                    mapping: Mapping::Affine(Affine::IDENTITY),
                },
                None,
            )
        } else if let Some(solid) = solid {
            let (support, plane) = ctx.support_depth(node);
            (
                PathInput {
                    path: ctx.solid_front_coverage(
                        &front_node,
                        support,
                        geometry.layer,
                        &solid,
                        plane,
                    ),
                    mapping: Mapping::Affine(Affine::IDENTITY),
                },
                None,
            )
        } else {
            let front_presentation = ctx.prepared_presentation(&front_node);
            let Some(front) = front_presentation.projection() else {
                continue;
            };
            // Custom hooks keep their live callback convention unless they opt into
            // invalidation-driven retention independently of their bounds.
            let local = if borrow!(front_node.instance_node).local_occlusion_path_is_retained() {
                record.local_path.clone()
            } else {
                borrow!(front_node.instance_node)
                    .resolve_local_occlusion_path(&front_node)
                    .map(compact_path)
            };
            let Some(local) = local else {
                continue;
            };
            let Some(front_depth) =
                ctx.depth_plane_in_presentation(&front_node, front_presentation.depth_plane())
            else {
                continue;
            };
            (
                PathInput {
                    path: local,
                    mapping: Mapping::Projected(front, Some(back_bounds)),
                },
                Some((
                    front_depth,
                    back_depth,
                    front_node.occlusion.get().z_index,
                    node.occlusion.get().z_index,
                )),
            )
        };
        contributions.push(Contribution {
            owner: (id, front_node.mount_epoch.get()),
            path,
            clips: mask_clip_inputs(&record.clips, true, true, ctx, state),
            depth,
            opacity: conditional_native_coverage_opacity(
                record.opacity,
                front_node.computed_opacity.get(),
                &front_node.computed_opacity_scopes.get(),
                &node.computed_opacity_scopes.get(),
            ),
        });
    }
    let inverse =
        pax_runtime_api::math::ProjectedPlane::affine(Affine::IDENTITY).post_mapping(inverse);
    emit_plan(
        node,
        MaskPlan {
            size,
            bounds: back_bounds,
            inverse: Mapping::Projected(inverse, Some(bounds.inflate(1., 1.))),
            camera: Some(Some(back)),
            contributions,
        },
        ctx,
    );
}

#[cfg(test)]
fn project_mask_entry(
    path: &BezPath,
    clips: &[BezPath],
    inverse: pax_runtime_api::math::ProjectedPlane,
    bounds: Rect,
    opacity: f64,
) -> Option<MaskPathPatch> {
    // This is a computational viewport, not an authored clip. Keep its edges
    // outside the control's mask texture so antialiasing cannot mix a fully
    // covered border with the white mask backdrop. Authored boundaries are intact.
    let raster_bounds = bounds.inflate(1., 1.);
    let project = |path: &BezPath| {
        let path = inverse.project_path(path, Some(raster_bounds));
        (!path.elements().is_empty()).then(|| bez_path_to_svg_fill_data(&path))
    };
    // Every clip is an intersection. If projection leaves any one empty, this
    // paint cannot occlude the native leaf; omit it on every chassis.
    Some(MaskPathPatch {
        path: project(path)?,
        clips: clips.iter().map(project).collect::<Option<Vec<_>>>()?,
        opacity: Some(opacity),
    })
}

#[cfg(test)]
fn camera_mask_entry(node: &ExpandedNode, ctx: &RuntimeContext) -> Option<MaskPathPatch> {
    if !node.has_perspective_camera() {
        return None;
    }
    let bounds = node.transform_and_bounds.get().bounds;
    let rect = Rect::new(0., 0., bounds.0, bounds.1);
    let corners = vec![
        rect.origin(),
        kurbo::Point::new(rect.x1, rect.y0),
        kurbo::Point::new(rect.x1, rect.y1),
        kurbo::Point::new(rect.x0, rect.y1),
    ];
    let visible = ctx
        .presented_projection_for_node(node)
        .map(|p| p.clip_polygon(corners.clone(), None))
        .unwrap_or_default();
    if visible == corners {
        return None;
    }
    let mut path = rect.to_path(0.1);
    if let Some(last) = visible.last() {
        // Opposite winding removes the visible polygon from this opaque cover.
        path.move_to(*last);
        for p in visible.iter().rev().skip(1) {
            path.line_to(*p);
        }
        path.close_path();
    }
    Some(MaskPathPatch {
        path: bez_path_to_svg_fill_data(&path),
        clips: vec![],
        opacity: Some(1.),
    })
}

fn sort_mask_entries(entries: &mut [MaskPathPatch]) {
    entries.sort_by(|lhs, rhs| {
        lhs.path
            .cmp(&rhs.path)
            .then_with(|| lhs.clips.cmp(&rhs.clips))
            .then_with(|| {
                lhs.opacity
                    .map(f64::to_bits)
                    .cmp(&rhs.opacity.map(f64::to_bits))
            })
    });
}

// A native leaf already carries its ancestor opacity. Condition its cutout on
// those shared ancestors being present, or hidden siblings ghost through a fade.
// Independent native/canvas transparency still uses the platform approximation.
#[cfg(feature = "3d")]
fn conditional_native_coverage_opacity(
    coverage: f64,
    total: f64,
    occluder: &[pax_runtime_api::OpacityScope],
    native: &[pax_runtime_api::OpacityScope],
) -> f64 {
    if total <= f64::EPSILON {
        return 0.;
    }
    let paint = (coverage / total).clamp(0., 1.);
    occluder
        .iter()
        .filter(|scope| !native.iter().any(|other| other.node_id == scope.node_id))
        .fold(paint, |alpha, scope| alpha * scope.opacity as f64)
        .clamp(0., 1.)
}

fn emit_empty_mask(node: &ExpandedNode, size: (f64, f64), ctx: &RuntimeContext) {
    emit_plan(
        node,
        MaskPlan {
            size,
            bounds: Rect::ZERO,
            inverse: Mapping::Affine(Affine::IDENTITY),
            camera: node
                .has_perspective_camera()
                .then(|| ctx.presented_projection_for_node(node)),
            contributions: Vec::new(),
        },
        ctx,
    );
}

/// Resolve z-order, logical layers, clip membership and coverage before mask queries.
fn rebuild_node_occlusion(
    root_node: &Rc<ExpandedNode>,
    ctx: &RuntimeContext,
    state: &mut OcclusionState,
    previous: &OcclusionTopology,
) {
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    let pass_start = std::time::Instant::now();

    let mut ordered_nodes = Vec::new();
    let mut next_layer_id = 1;
    let viewport = ctx.shared_globals().viewport.get();
    let viewport_bounds = OcclusionBox::from_viewport(viewport.bounds.0, viewport.bounds.1);
    ctx.clear_layer_scroller_owners();
    update_node_occlusion_recursive(
        root_node,
        ctx,
        0,
        None,
        viewport_bounds,
        viewport_bounds,
        Affine::IDENTITY,
        &mut ordered_nodes,
        &mut next_layer_id,
        &[],
        None,
        state,
    );

    state.topology.assign_z_indices(previous);
    for (node, &(id, order)) in ordered_nodes.into_iter().zip(&state.topology.order) {
        let record = state.records.get_mut(&id).unwrap();
        if assign_occlusion(&node, order, record.layer, ctx, CanvasAssignment::Ordinary) {
            state.stats.orders_updated += 1;
        }
        if record.layer == Layer::Canvas {
            refresh_record_path(record, &node, None);
            record.opacity = coverage_opacity(&node);
        }
    }

    publish_layer_count(ctx, next_layer_id);

    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    log::trace!(
        "occlusion topology: {}us, layers={}, records={}",
        pass_start.elapsed().as_micros(),
        next_layer_id,
        state.records.len(),
    );
}

fn publish_layer_count(ctx: &RuntimeContext, count: usize) {
    if ctx.layer_count.get() != count {
        ctx.layer_count.set(count);
        ctx.enqueue_native_message(pax_message::NativeMessage::ShrinkLayersTo(count as u32));
    }
}

// Resolve topology and coverage records before querying masks from the spatial index.
fn update_node_occlusion_recursive(
    node: &Rc<ExpandedNode>,
    ctx: &RuntimeContext,
    current_layer_id: usize,
    active_container: Option<u32>,
    viewport_bounds: OcclusionBox,
    active_clip_bounds: OcclusionBox,
    active_scroll_transform: Affine,
    ordered_nodes: &mut Vec<Rc<ExpandedNode>>,
    next_layer_id: &mut usize,
    active_clip_ids: &[u32],
    parent: Option<u32>,
    state: &mut OcclusionState,
) {
    let topology_index = state.topology.begin(
        node.id.to_u32(),
        parent,
        current_layer_id,
        active_container,
        *next_layer_id,
    );
    let instance_node = borrow!(node.instance_node);
    let world_clip = node.world_clip_geometry.get().0;
    let effect_clip_path = if node.has_perspective_camera() {
        ctx.presented_clip_path(node)
    } else {
        world_clip
            .clone()
            .map(|clip| active_scroll_transform * clip.as_ref().clone())
    };
    let has_effect_clip = effect_clip_path.is_some();
    let scrolls_content = instance_node.scrolls_content(node);
    let scroll_transform = if scrolls_content {
        ctx.scroller_content_presentation_transform(node)
    } else {
        Affine::IDENTITY
    };
    let globals = ctx.shared_globals();
    let allow_scroller_vector_layers = globals.browser_allows_scroller_vector_layers.get()
        && (globals.browser_allows_nested_scroller_vector_layers.get()
            || active_container.is_none());
    let materializes_native_surface = instance_node.materializes_native_surface(node);
    let materializes_native_surface_before_children = materializes_native_surface
        && instance_node.materializes_native_surface_before_children(node);
    let layer = if materializes_native_surface {
        Layer::Native
    } else {
        instance_node.base().flags().layer
    };
    state.records.insert(
        node.id.to_u32(),
        OcclusionRecord {
            instance: Rc::downgrade(&instance_node),
            layer,
            render_layer_id: current_layer_id,
            scrolls: scrolls_content,
            clips_content: instance_node.clips_content(node),
            before_children: materializes_native_surface_before_children,
            unclippable: node
                .get_common_properties()
                .borrow()
                .unclippable
                .get()
                .unwrap_or(false),
            empty_local_clip: has_effect_clip && empty_local_clip(node, ctx, scrolls_content),
            clip: world_clip,
            clip_transform: Affine::from(node.presentation_transform_and_bounds.get().transform),
            clips: active_clip_ids.to_vec(),
            path: None,
            path_is_local: false,
            path_bounds: None,
            #[cfg(feature = "3d")]
            mesh_path: None,
            #[cfg(feature = "3d")]
            local_path: None,
            coverage_bounds: CoverageBounds::Empty,
            opacity: 0.0,
            geometry: None,
        },
    );
    drop(instance_node);

    let descendant_layer_id = if scrolls_content && allow_scroller_vector_layers {
        let layer_id = *next_layer_id;
        *next_layer_id += 1;
        layer_id
    } else {
        current_layer_id
    };
    if scrolls_content && allow_scroller_vector_layers {
        ctx.register_layer_scroller_owner(descendant_layer_id, node.id);
        state
            .owned_layers
            .insert(node.id.to_u32(), descendant_layer_id);
    }
    let descendant_container = if scrolls_content {
        Some(node.id.to_u32())
    } else {
        has_effect_clip
            .then(|| node.id.to_u32())
            .or(active_container)
    };
    let descendant_scroll_transform = active_scroll_transform * scroll_transform;
    // Only scrollports contribute their own projected rectangle to descendant
    // clipping. A Frame contributes its clip path, not its layout bounds.
    let scroll_bounds = scrolls_content.then(|| OcclusionBox::for_node(node, ctx));
    let mut descendant_clip_bounds = active_clip_bounds;
    if let Some(bounds) = scroll_bounds {
        descendant_clip_bounds = descendant_clip_bounds
            .intersect(&bounds)
            .unwrap_or(descendant_clip_bounds);
    }
    if let Some(effect_clip_bounds) = effect_clip_path
        .as_ref()
        .and_then(OcclusionBox::new_from_path)
    {
        descendant_clip_bounds = descendant_clip_bounds
            .intersect(&effect_clip_bounds)
            .unwrap_or(descendant_clip_bounds);
    }
    let mut descendant_clip_ids = active_clip_ids.to_vec();
    if effect_clip_path.is_some() {
        descendant_clip_ids.push(node.id.to_u32());
    }

    let presented_clip_bounds = if has_effect_clip || scrolls_content {
        Some(descendant_clip_bounds)
    } else {
        Some(active_clip_bounds)
    };

    if materializes_native_surface_before_children {
        let new_occlusion = Occlusion {
            render_layer_id: current_layer_id,
            z_index: 0,
            parent_frame: active_container,
        };

        ordered_nodes.push(Rc::clone(node));
        state.topology.order.push((node.id.to_u32(), new_occlusion));
    }

    for child in node.mounted_presentation_children(ctx).iter().rev() {
        let cp = child.get_common_properties();
        let cp = borrow!(cp);
        let unclippable = cp.unclippable.get().unwrap_or(false);
        let (child_container, child_clip_bounds) = if unclippable {
            (None, viewport_bounds)
        } else {
            (descendant_container, descendant_clip_bounds)
        };

        update_node_occlusion_recursive(
            child,
            ctx,
            descendant_layer_id,
            child_container,
            viewport_bounds,
            child_clip_bounds,
            descendant_scroll_transform,
            ordered_nodes,
            next_layer_id,
            if unclippable {
                &[]
            } else {
                &descendant_clip_ids
            },
            Some(node.id.to_u32()),
            state,
        );
    }

    if materializes_native_surface_before_children {
        state.topology.end(topology_index, *next_layer_id);
        return;
    }

    if layer == Layer::DontCare && !has_effect_clip {
        state.topology.end(topology_index, *next_layer_id);
        return;
    }

    let new_occlusion = Occlusion {
        render_layer_id: current_layer_id,
        z_index: 0,
        parent_frame: active_container,
    };

    if let Some(presented_bounds) = scroll_bounds {
        let content_layer_id = allow_scroller_vector_layers.then_some(descendant_layer_id as u32);
        state.remember_scroller_projection(node);
        let presentation_hash =
            hash_node_presentation(node, ctx, Some(presented_bounds), presented_clip_bounds);
        let presentation_changed = node.presentation_cache_hash.get() != presentation_hash;
        if node.browser_content_layer_id.get() != content_layer_id || presentation_changed {
            ctx.enqueue_native_message(pax_message::NativeMessage::ScrollerUpdate(ScrollerPatch {
                id: node.id.to_u32(),
                content_layer_id: if globals.platform.is_web()
                    && node.browser_content_layer_id.get() == content_layer_id
                {
                    None
                } else {
                    content_layer_id
                },
                presentation_projection: Some(if node.has_perspective_camera() {
                    ctx.presented_projection_for_node(node)
                        .map(|p| p.matrix().coeffs().to_vec())
                        .unwrap_or_default()
                } else {
                    vec![]
                }),
                presented_bounds: Some(presented_bounds.as_array()),
                presented_clip_bounds: presented_clip_bounds.map(|bounds| bounds.as_array()),
                ..Default::default()
            }));
            node.browser_content_layer_id.set(content_layer_id);
            node.presentation_cache_hash.set(presentation_hash);
        }
    }

    if has_effect_clip && !globals.platform.is_web() {
        let presented_bounds = scroll_bounds.unwrap_or_else(|| OcclusionBox::for_node(node, ctx));
        let presentation_hash =
            hash_node_presentation(node, ctx, Some(presented_bounds), presented_clip_bounds);
        if node.presentation_cache_hash.get() != presentation_hash {
            ctx.enqueue_native_message(pax_message::NativeMessage::FrameUpdate(
                pax_message::FramePatch {
                    id: node.id.to_u32(),
                    presented_bounds: Some(presented_bounds.as_array()),
                    presented_clip_bounds: presented_clip_bounds.map(|bounds| bounds.as_array()),
                    ..Default::default()
                },
            ));
            node.presentation_cache_hash.set(presentation_hash);
        }
    }

    ordered_nodes.push(Rc::clone(node));
    state.topology.order.push((node.id.to_u32(), new_occlusion));
    state.topology.end(topology_index, *next_layer_id);
}

// Retained only as a differential oracle for the pre-indexed affine pass.
#[cfg(test)]
fn update_native_masks(drawables: &[DrawableInfo], ctx: &RuntimeContext) -> NativeMaskStats {
    let mut vector_above = HashMap::<usize, LayerCoverage>::new();
    #[cfg(debug_assertions)]
    let mut stats = NativeMaskStats::default();
    #[cfg(not(debug_assertions))]
    let stats = NativeMaskStats::default();

    for drawable in drawables.iter().rev() {
        match drawable {
            DrawableInfo::Canvas { layer_id, entry } => {
                vector_above
                    .entry(*layer_id)
                    .or_default()
                    .push(entry.clone());
            }
            DrawableInfo::Native {
                node,
                layer,
                layer_id,
                bounds,
                presentation_transform,
            } => {
                #[cfg(debug_assertions)]
                {
                    stats.native_nodes += 1;
                }
                let t_and_b = node.presentation_transform_and_bounds.get();
                let size = t_and_b.bounds;
                let layer_coverage = vector_above.get(layer_id);
                let mut entries = if *layer == Layer::Native {
                    let has_overlap = layer_coverage
                        .and_then(|coverage| coverage.bounds)
                        .is_some_and(|coverage_bounds| coverage_bounds.intersects(bounds));
                    if let Some(inverse) = has_overlap
                        .then(|| {
                            native_mask_inverse(
                                Affine::from(t_and_b.transform),
                                *presentation_transform,
                            )
                        })
                        .flatten()
                    {
                        layer_coverage
                            .into_iter()
                            .flat_map(|coverage| coverage.entries.iter())
                            .filter(|entry| entry.bounds.intersects(bounds))
                            .map(|entry| MaskPathPatch {
                                path: bez_path_to_svg_fill_data(&(inverse * entry.path.clone())),
                                clips: entry
                                    .clips
                                    .iter()
                                    .map(|clip| {
                                        bez_path_to_svg_fill_data(&(inverse * clip.clone()))
                                    })
                                    .collect(),
                                opacity: Some(entry.opacity),
                            })
                            .collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };

                entries.sort_by(|lhs, rhs| {
                    lhs.path
                        .cmp(&rhs.path)
                        .then_with(|| lhs.clips.cmp(&rhs.clips))
                        .then_with(|| {
                            lhs.opacity
                                .map(f64::to_bits)
                                .cmp(&rhs.opacity.map(f64::to_bits))
                        })
                });

                if let Some(clip) = camera_mask_entry(node, ctx) {
                    entries.push(clip);
                }
                let new_hash = if entries.is_empty() {
                    0
                } else {
                    hash_mask_entries(size, &entries)
                };
                if node.native_mask_hash.get() != new_hash {
                    node.native_mask_hash.set(new_hash);
                    #[cfg(debug_assertions)]
                    {
                        stats.updated_masks += 1;
                        stats.mask_entries += entries.len();
                    }
                    ctx.enqueue_native_message(pax_message::NativeMessage::NativeMaskUpdate(
                        NativeMaskPatch {
                            id: node.id.to_u32(),
                            size_x: size.0,
                            size_y: size.1,
                            entries,
                        },
                    ));
                }
            }
        }
    }

    stats
}

fn hash_mask_entries(size: (f64, f64), entries: &[MaskPathPatch]) -> u64 {
    let mut hasher = DefaultHasher::new();
    size.0.to_bits().hash(&mut hasher);
    size.1.to_bits().hash(&mut hasher);
    entries.hash(&mut hasher);
    hasher.finish()
}

fn hash_node_presentation(
    node: &ExpandedNode,
    ctx: &RuntimeContext,
    bounds: Option<OcclusionBox>,
    clips: Option<OcclusionBox>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_presentation_bounds(bounds, clips).hash(&mut hasher);
    node.has_perspective_camera().hash(&mut hasher);
    if node.has_perspective_camera() {
        ctx.presented_projection_for_node(node)
            .map(|p| p.matrix().coeffs().map(f64::to_bits))
            .hash(&mut hasher);
    }
    hasher.finish()
}

fn hash_presentation_bounds(
    presented_bounds: Option<OcclusionBox>,
    presented_clip_bounds: Option<OcclusionBox>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    presented_bounds
        .map(|bounds| bounds.as_array().map(f64::to_bits))
        .hash(&mut hasher);
    presented_clip_bounds
        .map(|bounds| bounds.as_array().map(f64::to_bits))
        .hash(&mut hasher);
    hasher.finish()
}

// Compare the migrated structural path with the former affine pass using the
// same mounted records. This oracle is never present in a production binary.
#[cfg(all(test, feature = "3d"))]
pub(crate) fn assert_affine_masks_match_legacy(ctx: &RuntimeContext) {
    let state = ctx.occlusion_state.borrow();
    let mut ordered: Vec<_> = state
        .records
        .iter()
        .filter_map(|(&id, record)| {
            let node = ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))?;
            Some((node.occlusion.get().z_index, node, record))
        })
        .collect();
    ordered.sort_by_key(|(z, _, _)| *z);
    let mut drawables = Vec::new();
    let mut expected = Vec::new();
    for (_, node, record) in ordered {
        assert!(!node.has_perspective_camera());
        let presentation = ctx.presentation_scroll_transform_for_node(&node);
        match record.layer {
            Layer::Canvas => {
                if let Some(path) = record
                    .path
                    .as_ref()
                    .filter(|_| record.opacity > f64::EPSILON)
                {
                    let path = presentation * path.as_ref().clone();
                    if let Some(bounds) = OcclusionBox::new_from_path(&path) {
                        drawables.push(DrawableInfo::Canvas {
                            layer_id: record.render_layer_id,
                            entry: CoverageEntry {
                                bounds,
                                path,
                                opacity: record.opacity,
                                clips: record
                                    .clips
                                    .iter()
                                    .filter_map(|id| {
                                        let clip = state.records.get(id)?.clip.as_ref()?;
                                        let owner = ctx.get_expanded_node_by_eid(
                                            crate::ExpandedNodeIdentifier(*id),
                                        )?;
                                        Some(
                                            ctx.presentation_scroll_transform_for_node(&owner)
                                                * clip.as_ref().clone(),
                                        )
                                    })
                                    .collect(),
                            },
                        });
                    }
                }
            }
            Layer::Native | Layer::NativeNonOccluding => {
                expected.push((node.clone(), node.native_mask_hash.get()));
                drawables.push(DrawableInfo::Native {
                    layer: record.layer,
                    layer_id: record.render_layer_id,
                    bounds: OcclusionBox::new_from_transform_and_bounds_with_affine(
                        node.presentation_transform_and_bounds.get(),
                        presentation,
                    ),
                    presentation_transform: presentation,
                    node,
                });
            }
            Layer::DontCare => {}
        }
    }
    drop(state);
    update_native_masks(&drawables, ctx);
    for (node, hash) in expected {
        assert_eq!(
            node.native_mask_hash.get(),
            hash,
            "native {:?} differs from affine oracle",
            node.id
        );
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "3d")]
    #[test]
    fn conditional_native_mask_cancels_shared_fade_only() {
        use pax_runtime_api::OpacityScope;
        let shared = OpacityScope {
            node_id: 1,
            opacity: 0.37,
        };
        let private = OpacityScope {
            node_id: 2,
            opacity: 0.5,
        };
        assert_eq!(
            super::conditional_native_coverage_opacity(0.37, 0.37, &[shared], &[shared]),
            1.
        );
        assert_eq!(
            super::conditional_native_coverage_opacity(0.185, 0.185, &[shared, private], &[shared]),
            0.5
        );
        assert_eq!(
            super::conditional_native_coverage_opacity(
                0.0925,
                0.185,
                &[shared, private],
                &[shared]
            ),
            0.25
        );
        assert_eq!(
            super::conditional_native_coverage_opacity(0., 0., &[shared], &[shared]),
            0.
        );
    }
    use super::*;
    use kurbo::{Rect, RoundedRect};

    #[test]
    fn projected_native_mask_preserves_coverage_past_control_edges() {
        use pax_runtime_api::math::ProjectedPlane;
        let bounds = Rect::new(0., 0., 100., 28.);
        let paint = Rect::new(40., -20., 200., 60.).to_path(0.1);
        let clip = Rect::new(-100., -100., 300., 300.).to_path(0.1);
        let entry = project_mask_entry(
            &paint,
            &[clip],
            ProjectedPlane::affine(Affine::IDENTITY),
            bounds,
            1.,
        )
        .unwrap();
        let path = BezPath::from_svg(&entry.path).unwrap();
        let clip = BezPath::from_svg(&entry.clips[0]).unwrap();
        // Samples just outside the control stay black through texture filtering;
        // the authored boundary at x=40 must not expand into visible content.
        for p in [(60., -0.5), (60., 28.5), (100.5, 14.)] {
            assert!(path.contains(p.into()) && clip.contains(p.into()));
        }
        assert!(!path.contains((39.5, 14.).into()));
    }

    #[test]
    fn moving_projected_clips_preserve_native_visibility_through_empty_intersections() {
        use pax_runtime_api::math::{PlanarProjection, ProjectedPlane};

        let mapping = PlanarProjection([1., 0., 0.002, 0.1, 1., 0.001, 50., 30., 1.]);
        let inverse =
            ProjectedPlane::affine(Affine::IDENTITY).post_mapping(mapping.inverse().unwrap());
        let bounds = Rect::new(0., 0., 120., 60.);
        let paint = Rect::new(0., 0., 400., 300.).to_path(0.1);
        let mut empty_frames = 0;
        let mut covered_frames = 0;
        // The paint remains over the control while an ancestor clip sweeps
        // across it and back. Empty intersections must never become full paint.
        for frame in (0..80).chain((0..80).rev()) {
            let x = frame as f64 * 5. - 200.;
            let clip = Rect::new(x, 0., x + 45., 300.);
            let entry = project_mask_entry(&paint, &[clip.to_path(0.1)], inverse, bounds, 1.);
            if entry.is_some() {
                covered_frames += 1;
            } else {
                empty_frames += 1;
            }
            for local_x in [13., 37., 61., 89., 113.] {
                for local_y in [11., 29., 47.] {
                    let local = kurbo::Point::new(local_x, local_y);
                    let screen = mapping.project(local).unwrap();
                    let expected = clip.contains(screen);
                    let actual = entry.as_ref().is_some_and(|entry| {
                        assert!(!entry.path.is_empty());
                        assert!(entry.clips.iter().all(|clip| !clip.is_empty()));
                        BezPath::from_svg(&entry.path).unwrap().contains(local)
                            && entry
                                .clips
                                .iter()
                                .all(|clip| BezPath::from_svg(clip).unwrap().contains(local))
                    });
                    assert_eq!(actual, expected, "frame {frame}, point {local:?}");
                }
            }
        }
        assert!(empty_frames > 0 && covered_frames > 0);
        assert!(project_mask_entry(&paint, &[BezPath::new()], inverse, bounds, 1.).is_none());
    }

    #[test]
    fn collapsed_native_surfaces_have_no_local_mask_until_they_expand() {
        let presentation = Affine::translate((0.0, -400.0));
        for scale in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0)] {
            let world = Affine::translate((200.0, 500.0))
                * Affine::rotate(0.3)
                * Affine::scale_non_uniform(scale.0, scale.1);
            assert!(native_mask_inverse(world, presentation).is_none());
        }
        // Small but invertible transforms must not lose their masks to an
        // arbitrary determinant threshold during an entrance animation.
        for scale in [1e-8, 0.5, 1.0, -1.0] {
            let world = Affine::translate((200.0, 500.0)) * Affine::scale(scale);
            let inverse = native_mask_inverse(world, presentation).unwrap();
            let point = kurbo::Point::new(20.0, 30.0);
            let restored = inverse * (presentation * world * point);
            assert!((restored - point).hypot() < 1e-4);
        }
    }

    #[test]
    fn collapsing_native_surface_clears_old_mask_and_expansion_restores_it() {
        use crate::{ComponentInstance, InstanceNode, InstantiationArgs};
        use pax_runtime_api::{LocalProperty, Platform, OS};

        let mut engine = crate::test_support::empty_engine(
            (400.0, 400.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            Default::default(),
        );
        let root = engine.mount_root_component(ComponentInstance::instantiate(InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Default,
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(std::cell::RefCell::new(
                    pax_runtime_api::pax_value::PaxAny::Builtin(
                        pax_runtime_api::PaxValue::default(),
                    ),
                )))
            })),
            handler_registry: None,
            children: None,
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: crate::PropertiesScopeInit::None,
        }));
        let ctx = &engine.runtime_context;
        let _graph = ctx.property_graph.enter();
        ctx.take_native_messages();
        for (scale, expected_entries) in [(1.0, 1), (0.0, 0), (1.0, 1)] {
            let tab = TransformAndBounds {
                transform: pax_runtime_api::math::Transform2::new(
                    (Affine::translate((50.0, 50.0)) * Affine::scale(scale)).as_coeffs(),
                ),
                bounds: (100.0, 100.0),
            };
            root.presentation_transform_and_bounds
                .replace_with(LocalProperty::new(tab));
            let drawables = [
                DrawableInfo::Native {
                    node: root.clone(),
                    layer: Layer::Native,
                    layer_id: 0,
                    bounds: OcclusionBox::new_from_transform_and_bounds_with_affine(
                        tab,
                        Affine::IDENTITY,
                    ),
                    presentation_transform: Affine::IDENTITY,
                },
                DrawableInfo::Canvas {
                    layer_id: 0,
                    entry: entry(rect(0.0, 0.0, 200.0, 200.0), vec![]),
                },
            ];
            update_native_masks(&drawables, ctx);
            let masks: Vec<_> = ctx
                .take_native_messages()
                .into_iter()
                .filter_map(|message| match message {
                    pax_message::NativeMessage::NativeMaskUpdate(patch) => Some(patch),
                    _ => None,
                })
                .collect();
            assert_eq!(
                masks.len(),
                1,
                "each scale transition updates the existing mask"
            );
            assert_eq!(masks[0].entries.len(), expected_entries);
            assert!(masks[0]
                .entries
                .iter()
                .all(|entry| { !entry.path.contains("NaN") && !entry.path.contains("inf") }));
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(0.1)
    }

    fn entry(path: BezPath, clips: Vec<BezPath>) -> CoverageEntry {
        CoverageEntry {
            bounds: OcclusionBox::new_from_path(&path).unwrap(),
            path,
            clips,
            opacity: 1.0,
        }
    }

    #[test]
    fn clipped_animation_never_becomes_an_occluder_below_its_frame() {
        let frame = rect(0.0, 0.0, 400.0, 420.0);
        let text = OcclusionBox::new_from_path(&rect(0.0, 532.0, 400.0, 784.0)).unwrap();
        for offset in (0..600).step_by(10) {
            let bounds = OcclusionBox::new_from_path(&rect(
                0.0,
                offset as f64,
                400.0,
                offset as f64 + 140.0,
            ))
            .unwrap();
            assert!(!clipped_coverage_bounds(bounds, &[frame.clone()])
                .is_some_and(|b| b.intersects(&text)));
        }
    }

    #[test]
    fn nested_disjoint_and_empty_clips_discard_coverage() {
        for clips in [
            vec![
                rect(0.0, 0.0, 100.0, 100.0),
                rect(200.0, 200.0, 300.0, 300.0),
            ],
            vec![BezPath::new()],
        ] {
            let bounds = OcclusionBox::new_from_path(&rect(0.0, 0.0, 400.0, 400.0)).unwrap();
            assert!(clipped_coverage_bounds(bounds, &clips).is_none());
        }
    }

    #[test]
    fn partial_transformed_clips_keep_conservative_bounds() {
        let transform = Affine::translate((30.0, 80.0)) * Affine::rotate(0.2);
        let clip = transform * RoundedRect::new(0.0, 0.0, 100.0, 100.0, 20.0).to_path(0.1);
        let path = rect(-100.0, -100.0, 400.0, 400.0);
        let expected = OcclusionBox::new_from_path(&clip).unwrap();
        let bounds = OcclusionBox::new_from_path(&path).unwrap();
        assert_eq!(
            clipped_coverage_bounds(bounds, &[clip]).unwrap().as_array(),
            expected.as_array()
        );
    }

    #[test]
    fn unclipped_occluders_keep_their_full_bounds() {
        let path = rect(-20.0, 40.0, 100.0, 200.0);
        let expected = OcclusionBox::new_from_path(&path).unwrap();
        assert_eq!(
            clipped_coverage_bounds(expected, &[]).unwrap().as_array(),
            expected.as_array()
        );
    }
}
