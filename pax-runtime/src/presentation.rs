//! Transient placement, independent of authored ownership and reconciliation.

use crate::node_interface::NodeLocal;
use crate::{ExpandedNode, ExpandedNodeIdentifier, NodeError, RuntimeContext};
use pax_runtime_api::math::{Transform2, Vector2};
use pax_runtime_api::{Interpolatable, LocalProperty, NativeLiquidGlassScope, Window};
use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap, HashSet},
    rc::{Rc, Weak},
};

#[derive(Clone)]
pub(crate) struct MoveOrigin {
    pub transform: Transform2<NodeLocal, Window>,
    pub bounds: (f64, f64),
    #[cfg(feature = "3d")]
    pub spatial: Option<Rc<crate::SpatialGeometry>>,
}
impl Interpolatable for MoveOrigin {}

#[cfg(feature = "3d")]
type MoveGeometry = crate::SpatialGeometry;
#[cfg(not(feature = "3d"))]
type MoveGeometry = crate::TransformAndBounds<NodeLocal, Window>;

pub(crate) fn bind_move_geometry(
    node: &Rc<ExpandedNode>,
    context: &Rc<RuntimeContext>,
    target: LocalProperty<MoveGeometry>,
    output: &LocalProperty<MoveGeometry>,
) {
    let origin = node.move_origin.clone();
    let progress = node.move_progress.clone();
    let bounds = node.layout_bounds.clone();
    let deps = [
        target.untyped(),
        origin.untyped(),
        progress.untyped(),
        bounds.untyped(),
    ];
    let weak_node = Rc::downgrade(node);
    let weak_context = Rc::downgrade(context);
    output.replace_with_computed(
        move || {
            let target = target.get();
            let Some(origin) = origin.get() else {
                return target;
            };
            let progress = progress.get();
            if progress == 1.0 && !node_is_flying(&weak_node) {
                return target;
            }
            #[cfg(feature = "3d")]
            let projected = target.orthographic_projection();
            #[cfg(not(feature = "3d"))]
            let projected = Some(target);
            let (Some(node), Some(context), Some(projected)) = (
                weak_node.upgrade(),
                weak_context.upgrade(),
                projected,
            ) else {
                return target;
            };
            let bounds = bounds.get();
            if bounds.0 <= 1e-9 || bounds.1 <= 1e-9 {
                return target;
            }
            #[cfg(feature = "3d")]
            if origin.spatial.is_some() || target.is_spatial() {
                return spatial_move(&node, &origin, target, projected, bounds, progress);
            }
            let scroll: Transform2<Window> = Transform2::new(
                context
                    .destination_scroll_transform_for_node(&node)
                    .as_coeffs(),
            );
            let destination = scroll
                * projected.transform
                * Transform2::scale_sep(Vector2::new(projected.bounds.0, projected.bounds.1));
            let interpolated = origin.transform.interpolate(&destination, progress);
            MoveGeometry::from(crate::TransformAndBounds {
                transform: (if node.move_in_flight.get() {
                    Transform2::identity()
                } else {
                    scroll.inverse()
                }) * interpolated
                    * Transform2::scale_sep(Vector2::new(1.0 / bounds.0, 1.0 / bounds.1)),
                bounds,
            })
        },
        &deps,
        None,
    );
}

// Keep the existing eased XY footprint (including shortest-path rotation),
// but carry the depth at its corners and the local Z axis for solid children.
// Scroll offsets here are world distances, before the shared camera projects.
#[cfg(feature = "3d")]
fn spatial_move(
    node: &ExpandedNode,
    origin: &MoveOrigin,
    target: MoveGeometry,
    projected: crate::TransformAndBounds<NodeLocal, Window>,
    bounds: (f64, f64),
    t: f64,
) -> MoveGeometry {
    use pax_runtime_api::math::Transform3;
    let [x, y, z] = node
        .render_parent_node()
        .map(|p| p.scroll_state.get().children.world)
        .unwrap_or_default();
    let scroll = Transform2::<Window>::translate(Vector2::new(x, y));
    let destination = scroll
        * projected.transform
        * Transform2::scale_sep(Vector2::new(target.bounds.0, target.bounds.1));
    let flying = node.move_in_flight.get();
    let xy: Transform2<NodeLocal, Window> = (if flying {
        Transform2::identity()
    } else {
        scroll.inverse()
    }) * origin.transform.interpolate(&destination, t)
        * Transform2::scale_sep(Vector2::new(1. / bounds.0, 1. / bounds.1));
    let mut world = Transform3::from(xy).coeffs();
    let from = origin
        .spatial
        .as_deref()
        .copied()
        .unwrap_or_default()
        .world_transform()
        .coeffs();
    let to = target.world_transform().coeffs();
    let lerp = |a: f64, b: f64| a + (b - a) * t;
    world[2] = lerp(from[2] * origin.bounds.0, to[2] * target.bounds.0) / bounds.0;
    world[6] = lerp(from[6] * origin.bounds.1, to[6] * target.bounds.1) / bounds.1;
    for i in 8..=10 {
        world[i] = lerp(from[i], to[i]);
    }
    world[14] = lerp(from[14], to[14] + z) - if flying { 0. } else { z };
    MoveGeometry::new(Transform3::new(world), bounds)
}

fn node_is_flying(node: &Weak<ExpandedNode>) -> bool {
    node.upgrade().is_some_and(|node| node.move_in_flight.get())
}

#[derive(Clone)]
pub(crate) struct FlightAnchor {
    // Keep the first surviving lower contribution as the insertion anchor if
    // the departing Overlay disappears. Higher contributions stay above us.
    above: Vec<ExpandedNodeIdentifier>,
    continuing: bool,
}

struct Flight {
    node: Weak<ExpandedNode>,
    anchor: FlightAnchor,
    serial: u64,
    duration: pax_runtime_api::Duration,
    start_frame: u64,
    start_millis: u64,
}

#[derive(Clone)]
pub(crate) struct AuthoredAttachment {
    pub parent: Weak<ExpandedNode>,
    pub frame: LocalProperty<Option<ExpandedNodeIdentifier>>,
    pub glass: LocalProperty<Option<NativeLiquidGlassScope>>,
}

#[derive(Clone)]
struct Placement {
    node: Weak<ExpandedNode>,
    parent: Weak<ExpandedNode>,
    // Anchor only to authored children, so moving two neighbors cannot create
    // circular insertion dependencies. Index is the fallback if the anchor ends.
    before: Option<ExpandedNodeIdentifier>,
    index: usize,
    detached: bool,
}

#[derive(Default)]
struct AuthoredOverlayOrder {
    nodes: Vec<Weak<ExpandedNode>>,
    // Only these mounted ownership branches can affect the cached sequence.
    branches: HashSet<ExpandedNodeIdentifier>,
}

impl AuthoredOverlayOrder {
    fn collect(&mut self, node: &Rc<ExpandedNode>) {
        if node.attached.get() == 0 {
            return;
        }
        let start = self.nodes.len();
        if node.instance_node.borrow().is_overlay() {
            self.nodes.push(Rc::downgrade(node));
        }
        for child in node.mounted_children.borrow().iter() {
            self.collect(child);
        }
        if self.nodes.len() != start {
            self.branches.insert(node.id);
        }
    }

    fn nodes(&self) -> Vec<Rc<ExpandedNode>> {
        self.nodes.iter().filter_map(Weak::upgrade).collect()
    }
}

#[derive(Default)]
pub(crate) struct PresentationState {
    // Overlays can mount before the application root is registered. Keep a
    // stable view binding across that handoff and designer root changes.
    #[cfg(feature = "3d")]
    pub(crate) root_camera: LocalProperty<Option<crate::camera::PresentationView>>,
    placements: HashMap<ExpandedNodeIdentifier, Placement>,
    // Every presented edge checks membership, usually against one or two
    // overlays. Compare their numeric IDs directly and keep authored order separate.
    overlays: BTreeSet<ExpandedNodeIdentifier>,
    overlay_order: OnceCell<AuthoredOverlayOrder>,
    #[cfg(test)]
    pub(crate) overlay_order_walks: std::cell::Cell<usize>,
    flights: HashMap<ExpandedNodeIdentifier, Flight>,
    next_flight: u64,
}

impl PresentationState {
    pub(crate) fn branches_use_authored_order(
        &self,
        branches: impl IntoIterator<Item = ExpandedNodeIdentifier>,
    ) -> bool {
        if !self.placements.is_empty() || !self.flights.is_empty() {
            return false;
        }
        // A complete order includes the receiving root, the overlays and
        // each authored branch leading to one. Membership or order changes
        // still invalidate the snapshot before another local edit.
        self.overlays.is_empty()
            || self
                .overlay_order
                .get()
                .is_some_and(|order| branches.into_iter().all(|id| !order.branches.contains(&id)))
    }

    pub(crate) fn clear_overlay_order(&mut self) {
        self.overlay_order.take();
    }
}

impl RuntimeContext {
    fn authored_overlays(&self) -> Vec<Rc<ExpandedNode>> {
        let state = self.presentation.borrow();
        if state.overlays.is_empty() {
            return Vec::new();
        }
        if let Some(order) = state.overlay_order.get() {
            return order.nodes();
        }
        let Some(root) = self.get_root_expanded_node() else {
            return Vec::new();
        };
        let mut order = AuthoredOverlayOrder::default();
        order.branches.insert(root.id);
        for child in root.mounted_children.borrow().iter() {
            order.collect(child);
        }
        #[cfg(test)]
        state.overlay_order_walks.set(state.overlay_order_walks.get() + 1);
        let nodes = order.nodes();
        // A mount hook can query order before its owner publishes the child list.
        // Return that intermediate order, but only retain a fully reachable set.
        if nodes.len() == state.overlays.len()
            && state.overlays.iter().all(|id| order.branches.contains(id))
        {
            let _ = state.overlay_order.set(order);
        }
        nodes
    }

    pub(crate) fn overlay_children_changing(
        &self,
        old: &[Rc<ExpandedNode>],
        new: &[Rc<ExpandedNode>],
    ) {
        let mut state = self.presentation.borrow_mut();
        if let Some(order) = state.overlay_order.get() {
            // Authored depth-first order depends only on the subsequence of
            // children leading to an Overlay. Ordinary siblings can move freely.
            let contributes = |node: &&Rc<ExpandedNode>| order.branches.contains(&node.id);
            if old
                .iter()
                .filter(contributes)
                .map(|n| n.id)
                .ne(new.iter().filter(contributes).map(|n| n.id))
            {
                state.clear_overlay_order();
            }
        }
    }

    pub(crate) fn overlay_branch_unmounting(&self, id: ExpandedNodeIdentifier) {
        let mut state = self.presentation.borrow_mut();
        if state
            .overlay_order
            .get()
            .is_some_and(|o| o.branches.contains(&id))
        {
            state.clear_overlay_order();
        }
    }

    pub(crate) fn departing_flight(&self, node: &Rc<ExpandedNode>) -> Option<FlightAnchor> {
        let mut current = Some(node.clone());
        while let Some(node) = current {
            if let Some(flight) = self.presentation.borrow().flights.get(&node.id) {
                let mut anchor = flight.anchor.clone();
                anchor.continuing = true;
                return Some(anchor);
            }
            if node.instance_node.borrow().is_overlay() {
                let above = self
                    .authored_overlays()
                    .into_iter()
                    .skip_while(|n| n.id != node.id)
                    .map(|n| n.id)
                    .collect();
                return Some(FlightAnchor {
                    above,
                    continuing: false,
                });
            }
            current = node.render_parent_node();
        }
        None
    }

    pub(crate) fn begin_move_flight(
        self: &Rc<Self>,
        node: &Rc<ExpandedNode>,
        departing: Option<FlightAnchor>,
        duration: pax_runtime_api::Duration,
    ) {
        let destination = self.departing_flight(node);
        let anchor = match (departing, destination) {
            (None, None) => return,
            (Some(from), Some(to)) => {
                if from.above == to.above && !from.continuing {
                    return;
                }
                let contributions = self.viewport_contributions();
                let rank = |anchor: &FlightAnchor| {
                    contributions
                        .iter()
                        .position(|n| anchor.above.contains(&n.id))
                        .unwrap_or(contributions.len())
                };
                if rank(&from) <= rank(&to) {
                    from
                } else {
                    to
                }
            }
            (Some(anchor), None) | (None, Some(anchor)) => anchor,
        };
        node.mark_canvas_subtree_dirty_for_reparent(self, true);
        {
            let mut state = self.presentation.borrow_mut();
            let serial = state.next_flight;
            state.next_flight += 1;
            let globals = self.globals();
            state.flights.insert(
                node.id,
                Flight {
                    node: Rc::downgrade(node),
                    anchor,
                    serial,
                    duration,
                    start_frame: globals.elapsed_frames.get(),
                    start_millis: globals.elapsed_millis.get(),
                },
            );
        }
        node.move_in_flight.set(true);
        node.rebind_move_presentation(self);
        node.mark_canvas_subtree_dirty_for_reparent(self, false);
        self.presentation_changed(Some(node.id));
    }

    pub(crate) fn finish_move_flights(self: &Rc<Self>) {
        if self.presentation.borrow().flights.is_empty() {
            return;
        }
        // Read animation properties outside the registry borrow: completion may
        // drain effects that need the effective tree.
        let globals = self.globals();
        let frames = globals.elapsed_frames.get();
        let millis = globals.elapsed_millis.get();
        let nodes: Vec<_> = self
            .presentation
            .borrow()
            .flights
            .values()
            .filter(|f| {
                let (elapsed, duration) = if f.duration.is_frame_based() {
                    (
                        frames.saturating_sub(f.start_frame) as f64,
                        f.duration.raw_value(),
                    )
                } else {
                    (
                        millis.saturating_sub(f.start_millis) as f64,
                        f.duration.as_milliseconds_f64(),
                    )
                };
                elapsed >= duration.max(0.0)
            })
            .filter_map(|f| f.node.upgrade())
            .collect();
        for node in nodes {
            // Easing curves can cross 1 before their duration ends. Completion
            // follows the animation clock, never an intermediate eased value.
            node.move_progress.get();
            node.mark_canvas_subtree_dirty_for_reparent(self, true);
            self.cancel_move_flight(&node);
            node.move_progress.cancel_transitions();
            node.move_origin.set(None);
            node.rebind_move_presentation(self);
            node.mark_canvas_subtree_dirty_for_reparent(self, false);
        }
    }

    fn cancel_move_flight(&self, node: &ExpandedNode) {
        node.move_in_flight.set(false);
        let removed = self
            .presentation
            .borrow_mut()
            .flights
            .remove(&node.id)
            .is_some();
        if removed {
            self.presentation_changed(Some(node.id));
        }
    }

    fn viewport_contributions(&self) -> Vec<Rc<ExpandedNode>> {
        let mut result = self.authored_overlays();
        let state = self.presentation.borrow();
        let mut flights: Vec<_> = state.flights.values().collect();
        flights.sort_by_key(|f| f.serial);
        for flight in flights {
            let Some(node) = flight.node.upgrade().filter(|n| n.attached.get() > 0) else {
                continue;
            };
            let index = result
                .iter()
                .position(|n| flight.anchor.above.contains(&n.id))
                .unwrap_or(result.len());
            result.insert(index, node);
        }
        result
    }

    pub(crate) fn presentation_domain(&self, id: ExpandedNodeIdentifier) -> u32 {
        let contributions = self.viewport_contributions();
        contributions
            .iter()
            .position(|n| n.id == id)
            .map(|index| (contributions.len() - index) as u32)
            .unwrap_or(0)
    }

    pub(crate) fn flight_children(
        &self,
        parent: &ExpandedNode,
        mut children: Vec<Rc<ExpandedNode>>,
    ) -> Vec<Rc<ExpandedNode>> {
        if self.presentation.borrow().flights.is_empty() {
            return children;
        }
        let is_root = self
            .get_root_expanded_node()
            .is_some_and(|n| n.id == parent.id);
        {
            let state = self.presentation.borrow();
            children.retain(|n| {
                !state.flights.contains_key(&n.id) && !(is_root && state.overlays.contains(&n.id))
            });
        }
        if is_root {
            let mut contributions = self.viewport_contributions();
            contributions.extend(children);
            contributions
        } else {
            children
        }
    }

    pub(crate) fn set_overlay_membership(&self, node: &ExpandedNode, is_overlay: bool) {
        let mut state = self.presentation.borrow_mut();
        if is_overlay {
            state.overlays.insert(node.id);
        } else {
            state.overlays.remove(&node.id);
        }
        state.clear_overlay_order();
        drop(state);
        self.overlay_order_changed();
    }

    pub(crate) fn logical_children_changed(&self, parent: &ExpandedNode) {
        parent
            .presentation_children_generation
            .update(|generation| {
                *generation = generation.wrapping_add(1);
            });
        // Incoming placements flatten transport nodes. Notify the consumer of
        // that flattened sequence too; ordinary ancestors follow the hull DAG.
        if crate::node_query::transparent(parent) {
            if let Some(parent) = parent.render_parent_node() {
                self.logical_children_changed(&parent);
            }
        }
    }

    pub(crate) fn projected_membership_changed(&self, node: &ExpandedNode) {
        let owner = node
            .projected_membership_owner
            .get()
            .and_then(|id| self.get_expanded_node_by_eid(id));
        if let Some(owner) = owner {
            owner.projected_placement_generation.update(|generation| {
                *generation = generation.wrapping_add(1);
            });
        }
    }

    pub(crate) fn authored_order_changed(&self, parent: &ExpandedNode) {
        self.logical_children_changed(parent);
        let overlays: Vec<_> = self
            .presentation
            .borrow()
            .overlays
            .iter()
            .copied()
            .collect();
        // Editing an Overlay's contents cannot reorder that Overlay. Only a
        // reconciliation on an authored ancestor can change viewport order.
        if overlays.into_iter().any(|id| {
            id != parent.id
                && self
                    .get_expanded_node_by_eid(id)
                    .is_some_and(|overlay| authored_within(&overlay, parent.id))
        }) {
            self.overlay_order_changed();
        }
    }

    pub(crate) fn overlay_order_changed(&self) {
        if let Some(root) = self.get_root_expanded_node() {
            self.logical_children_changed(&root);
        }
        self.presentation_changed(None);
    }

    fn placement_changed(&self, node: &ExpandedNode, old_parent: Option<Rc<ExpandedNode>>) {
        let mut parents = old_parent.into_iter().collect::<Vec<_>>();
        parents.extend(node.render_parent_node());
        parents.extend(
            node.authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade()),
        );
        let mut seen = HashSet::new();
        for parent in parents {
            if seen.insert(parent.id) {
                self.logical_children_changed(&parent);
            }
        }
        self.projected_membership_changed(node);
        // Retained ancestry supplies the departure; current placement supplies
        // the destination. Keep the parent DAG updates and occlusion repair local.
        self.mark_occlusion_dirty_for_node(node.id.to_u32());
        self.viewport_structure_changed();
    }

    pub(crate) fn is_transferred(&self, node: ExpandedNodeIdentifier) -> bool {
        self.presentation.borrow().placements.contains_key(&node)
    }

    pub(crate) fn is_detached(&self, node: ExpandedNodeIdentifier) -> bool {
        self.presentation
            .borrow()
            .placements
            .get(&node)
            .is_some_and(|p| p.detached)
    }

    pub(crate) fn detached_nodes(self: &Rc<Self>, owner: &Rc<ExpandedNode>) -> crate::NodeQuery {
        let mut nodes: Vec<_> = self
            .presentation
            .borrow()
            .placements
            .values()
            .filter(|p| p.detached)
            .filter_map(|p| p.node.upgrade())
            .filter(|n| {
                n.containing_component
                    .upgrade()
                    .is_some_and(|c| c.id == owner.id)
            })
            .collect();
        nodes.sort_by_key(|n| n.id.to_u32());
        crate::NodeQuery::from_nodes(nodes.iter().map(|n| crate::NodeRef::new(n, self)).collect())
    }

    pub(crate) fn visiting_nodes(self: &Rc<Self>, host: &Rc<ExpandedNode>) -> crate::NodeQuery {
        let placements: Vec<_> = self
            .presentation
            .borrow()
            .placements
            .values()
            .filter(|p| !p.detached)
            .cloned()
            .collect();
        let mut nodes: Vec<_> = placements
            .into_iter()
            .filter_map(|p| {
                let parent = p.parent.upgrade()?;
                let node = p.node.upgrade()?;
                (authored_within(&parent, host.id) && !authored_within(&node, host.id))
                    .then_some(node)
            })
            .collect();
        nodes.sort_by_key(|n| n.id.to_u32());
        crate::NodeQuery::from_nodes(nodes.iter().map(|n| crate::NodeRef::new(n, self)).collect())
    }

    pub(crate) fn placed_children(
        &self,
        parent: &ExpandedNode,
        children: Vec<Rc<ExpandedNode>>,
    ) -> Vec<Rc<ExpandedNode>> {
        self.placed_children_with(parent, children, ExpandedNode::presentation_children)
    }

    pub(crate) fn placed_children_with(
        &self,
        parent: &ExpandedNode,
        children: Vec<Rc<ExpandedNode>>,
        descend: fn(&ExpandedNode, &RuntimeContext) -> Vec<Rc<ExpandedNode>>,
    ) -> Vec<Rc<ExpandedNode>> {
        let state = self.presentation.borrow();
        if state.placements.is_empty() && state.overlays.is_empty() {
            return children;
        }
        let is_root = self
            .get_root_expanded_node()
            .is_some_and(|n| n.id == parent.id);
        let has_overlays = !state.overlays.is_empty();
        let mut incoming: Vec<_> = state
            .placements
            .values()
            .filter(|p| !p.detached && p.parent.upgrade().is_some_and(|n| n.id == parent.id))
            .cloned()
            .collect();
        let children: Vec<_> = children
            .into_iter()
            .filter(|n| !state.placements.contains_key(&n.id) && !state.overlays.contains(&n.id))
            .collect();
        drop(state);
        if incoming.is_empty() {
            if is_root && has_overlays {
                let mut overlays = self.authored_overlays();
                overlays.extend(children);
                return overlays;
            }
            return children;
        }
        // Control-flow and Slot nodes transport content but contribute no paint
        // or clipping hooks. Their children retain their bound geometry, while
        // this semantic sequence permits insertion between repeated roots.
        let mut result = Vec::new();
        for child in children {
            if crate::node_query::transparent(&child) {
                flatten_presentation_children(&child, self, descend, &mut result);
            } else {
                result.push(child);
            }
        }
        incoming.sort_by_key(|p| p.index);
        for placement in incoming {
            let Some(node) = placement.node.upgrade().filter(|n| n.attached.get() > 0) else {
                continue;
            };
            let index = placement
                .before
                .and_then(|anchor| result.iter().position(|n| n.id == anchor))
                .unwrap_or(placement.index.min(result.len()));
            result.insert(index, node);
        }
        if is_root && has_overlays {
            let mut overlays = self.authored_overlays();
            overlays.extend(result);
            overlays
        } else {
            result
        }
    }

    pub(crate) fn move_node(
        self: &Rc<Self>,
        node: &Rc<ExpandedNode>,
        parent: &Rc<ExpandedNode>,
        index: usize,
    ) -> Result<(), NodeError> {
        if parent.attached.get() == 0
            || !parent.instance_node.borrow().accepts_transferred_children()
            || node.is_render_source()
            || node.instance_node.borrow().is_overlay()
            || parent.is_render_source()
            || crate::node_query::transparent(node)
            || node.authored_attachment.borrow().is_none()
        {
            return Err(NodeError::InvalidDestination);
        }
        // Validate both current placement and authored ancestry. The latter
        // guarantees that a later explicit return-home cannot introduce a cycle.
        if ancestry_contains(parent, node.id) {
            return Err(NodeError::Cycle);
        }
        let mut children = crate::node_query::content_children(parent, self);
        children.retain(|child| child.id != node.id);
        if index > children.len() {
            return Err(NodeError::IndexOutOfBounds {
                index,
                len: children.len(),
            });
        }
        children.insert(index, node.clone());

        let old_parent = node.render_parent_node();
        node.mark_canvas_subtree_dirty_for_reparent(self, true);
        self.cancel_move_flight(node);
        if node.move_origin.get().is_some() {
            node.move_progress.cancel_transitions();
            node.move_origin.set(None);
        }
        {
            let mut state = self.presentation.borrow_mut();
            state.placements.insert(
                node.id,
                Placement {
                    node: Rc::downgrade(node),
                    parent: Rc::downgrade(parent),
                    before: None,
                    index,
                    detached: false,
                },
            );
            let mut anchor = None;
            for (index, child) in children.iter().enumerate().rev() {
                if let Some(placement) = state.placements.get_mut(&child.id) {
                    placement.before = anchor;
                    placement.index = index;
                } else {
                    anchor = Some(child.id);
                }
            }
        }
        node.container_frame.set(None);
        node.ensure_parent_bindings(
            parent,
            self,
            &parent.parent_frame,
            &parent.liquid_glass_scope,
        );
        if node.attached.get() == 0 {
            node.recurse_mount(self);
            // Remount replaces common-property handles, including suspension.
            node.ensure_parent_bindings(
                parent,
                self,
                &parent.parent_frame,
                &parent.liquid_glass_scope,
            );
        }
        node.rebind_parent_bounds_for_mounted_subtree(self);
        node.mark_canvas_subtree_dirty_for_reparent(self, false);
        self.placement_changed(node, old_parent);
        Ok(())
    }

    pub(crate) fn move_home(self: &Rc<Self>, node: &Rc<ExpandedNode>) -> Result<(), NodeError> {
        if !self.is_transferred(node.id) {
            if node.move_in_flight.get() {
                node.mark_canvas_subtree_dirty_for_reparent(self, true);
                self.cancel_move_flight(node);
                node.move_progress.cancel_transitions();
                node.move_origin.set(None);
                node.rebind_move_presentation(self);
                node.mark_canvas_subtree_dirty_for_reparent(self, false);
            }
            return Ok(());
        }
        let attachment = node
            .authored_attachment
            .borrow()
            .clone()
            .ok_or(NodeError::HomeUnavailable)?;
        let parent = attachment
            .parent
            .upgrade()
            .filter(|n| authored_ancestry_mounted(n))
            .ok_or(NodeError::HomeUnavailable)?;
        if parent.id == node.id || parent.is_descendant_of(&node.id) {
            return Err(NodeError::Cycle);
        }
        let old_parent = node.render_parent_node();
        node.mark_canvas_subtree_dirty_for_reparent(self, true);
        self.cancel_move_flight(node);
        if node.move_origin.get().is_some() {
            node.move_progress.cancel_transitions();
            node.move_origin.set(None);
        }
        self.presentation.borrow_mut().placements.remove(&node.id);
        node.container_frame.set(None);
        node.ensure_parent_bindings(&parent, self, &attachment.frame, &attachment.glass);
        if node.attached.get() == 0 {
            node.recurse_mount(self);
            node.ensure_parent_bindings(&parent, self, &attachment.frame, &attachment.glass);
        }
        node.rebind_parent_bounds_for_mounted_subtree(self);
        node.mark_canvas_subtree_dirty_for_reparent(self, false);
        self.placement_changed(node, old_parent);
        Ok(())
    }

    fn presentation_changed(&self, origin: Option<ExpandedNodeIdentifier>) {
        // Only viewport contributions subscribe here. Layout and received
        // children subscribe to their own parent/source membership instead.
        self.presentation_order_generation
            .set(self.presentation_order_generation.get().wrapping_add(1));
        // The retained topology supplies the old ancestry; current placement
        // supplies the destination. A move is not an unknown scene-wide edit.
        if let Some(id) = origin {
            self.mark_occlusion_dirty_for_node(id.to_u32());
        } else {
            self.mark_occlusion_dirty();
        }
        self.viewport_structure_changed();
    }

    /// Called after the node becomes unmounted, before its owned descendants.
    /// Never evaluate structural expressions while tearing down a repeat item.
    pub(crate) fn remove_presentation(
        self: &Rc<Self>,
        node: &ExpandedNode,
        preserve_recovery: bool,
    ) {
        self.cancel_move_flight(node);
        let (removed, overlay_removed, abandoned) = {
            let mut state = self.presentation.borrow_mut();
            let removed = if preserve_recovery {
                None
            } else {
                state.placements.remove(&node.id)
            };
            let overlay_removed = state.overlays.remove(&node.id);
            if overlay_removed {
                state.clear_overlay_order();
            }
            let abandoned: Vec<_> = state
                .placements
                .iter()
                .filter(|(_, p)| {
                    !p.detached && p.parent.upgrade().is_none_or(|parent| parent.id == node.id)
                })
                .map(|(id, p)| (*id, p.node.upgrade()))
                .collect();
            for (id, _) in &abandoned {
                let placement = state.placements.get_mut(id).unwrap();
                placement.detached = true;
                placement.parent = Weak::new();
            }
            (removed, overlay_removed, abandoned)
        };
        self.projected_membership_changed(node);
        if removed.is_none() && !overlay_removed && abandoned.is_empty() {
            return;
        }
        if let Some(placement) = removed {
            self.placement_changed(node, placement.parent.upgrade());
        }
        for (_, child) in abandoned {
            let Some(child) = child.filter(|n| n.attached.get() > 0) else {
                continue;
            };
            let owner_alive = child
                .authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade())
                .is_some_and(|parent| authored_ancestry_mounted(&parent));
            if owner_alive {
                child.clone().unmount_for_recovery(self);
                *child.render_parent.borrow_mut() = Weak::new();
            } else {
                child.recurse_unmount(self);
            }
        }
        if overlay_removed {
            self.overlay_order_changed();
        }
        self.mark_occlusion_dirty();
        self.viewport_structure_changed();
    }
}

pub(crate) fn authored_within(node: &Rc<ExpandedNode>, id: ExpandedNodeIdentifier) -> bool {
    let mut pending = vec![node.clone()];
    let mut seen = HashSet::new();
    while let Some(node) = pending.pop() {
        if node.id == id {
            return true;
        }
        if !seen.insert(node.id) {
            continue;
        }
        pending.extend(node.template_parent.upgrade());
        pending.extend(
            node.authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade()),
        );
    }
    false
}

fn flatten_presentation_children(
    node: &ExpandedNode,
    context: &RuntimeContext,
    descend: fn(&ExpandedNode, &RuntimeContext) -> Vec<Rc<ExpandedNode>>,
    result: &mut Vec<Rc<ExpandedNode>>,
) {
    for child in descend(node, context) {
        if crate::node_query::transparent(&child) {
            flatten_presentation_children(&child, context, descend, result);
        } else {
            result.push(child);
        }
    }
}

fn ancestry_contains(node: &Rc<ExpandedNode>, id: ExpandedNodeIdentifier) -> bool {
    let mut pending = vec![node.clone()];
    let mut seen = HashSet::new();
    while let Some(node) = pending.pop() {
        if node.id == id {
            return true;
        }
        if !seen.insert(node.id) {
            continue;
        }
        pending.extend(node.render_parent.borrow().upgrade());
        pending.extend(node.template_parent.upgrade());
        pending.extend(
            node.authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade()),
        );
    }
    false
}

fn authored_ancestry_mounted(node: &Rc<ExpandedNode>) -> bool {
    let mut pending = vec![node.clone()];
    let mut seen = HashSet::new();
    while let Some(node) = pending.pop() {
        if !seen.insert(node.id) {
            continue;
        }
        if node.attached.get() == 0 {
            return false;
        }
        pending.extend(node.template_parent.upgrade());
        pending.extend(
            node.authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade()),
        );
    }
    true
}

#[test]
fn geometry_handles_follow_parent_and_transform_changes_without_a_tick() {
    use crate::api::{Size, Transform2D};
    use pax_runtime_api::properties::property_has_direct_outbound;

    let (_engine, _, source, destination, _) = crate::node_query::tests::flight_fixture();
    let node = source.resolve().unwrap().0;
    let parent = destination.resolve().unwrap().0;
    let local = node.local_transform_and_bounds.clone();
    let world = node.transform_and_bounds.clone();
    let common = node.get_common_properties();
    let extra = common.borrow().transform.clone();
    common.borrow().width.set(Some(Size::Percent(50.into())));
    let original = world.get();
    #[cfg(feature = "3d")]
    let inherits_from_destination = || {
        property_has_direct_outbound(
            &parent.opaque_mesh_content_allowed().untyped(),
            &node.opaque_mesh_content_allowed().untyped(),
        )
    };

    source.move_to_append_child(&destination).unwrap();
    assert!(property_has_direct_outbound(
        &extra.untyped(),
        &local.untyped()
    ));
    #[cfg(feature = "3d")]
    assert!(inherits_from_destination());
    assert_eq!(world.get().bounds.0, 90.);
    extra.set(Some(Transform2D::translate(
        Size::Pixels(7.into()),
        Size::ZERO(),
    )));
    assert_eq!(local.get().transform.coeffs()[4], 7.);
    assert_eq!(world.get().transform.coeffs()[4], 7.);
    parent
        .get_common_properties()
        .borrow()
        .width
        .set(Some(Size::Pixels(240.into())));
    assert_eq!(world.get().bounds.0, 120.);

    source.move_to_home().unwrap();
    #[cfg(feature = "3d")]
    assert!(!inherits_from_destination());
    extra.set(None);
    assert_eq!(world.get(), original);
}
