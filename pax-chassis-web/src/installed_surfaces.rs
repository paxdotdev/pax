use pax_message::serde::Deserialize;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(crate) type InstalledSurfaces = Rc<RefCell<InstalledSurfacePlan>>;

// A committed DOM transaction, not a wish list. Pending allocations never
// occupy a GPU initialization slot. Priority revisions are not lease identity.
#[derive(Default, Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct InstalledSurfacePlan {
    #[serde(skip)]
    pub updating: bool,
    #[serde(skip)]
    pub has_incoming_first_draw: bool,
    #[serde(skip)]
    borrowed_scratch: HashMap<usize, HashSet<String>>,
    #[serde(skip)]
    unknown_scratch_layers: HashSet<usize>,
    pub version: u32,
    pub revision: u32,
    pub surfaces: Vec<InstalledSurface>,
    pub pending: Vec<String>,
    // The host can classify a layer before any of its canvases have a GPU lease.
    // An older host or a layer absent from this revision leaves its demand unknown.
    #[serde(default)]
    pub layers_without_visible_tiles: HashSet<usize>,
}

#[derive(Clone, Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct InstalledSurface {
    pub id: String,
    pub layer_id: usize,
    pub generation: String,
    pub key: String,
    pub host_signature: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub backing_width: u32,
    pub backing_height: u32,
    pub density_clamped: bool,
    pub replay_priority: i32,
    #[serde(default)]
    pub borrowed_scratch: Option<bool>,
    pub active: bool,
}

impl InstalledSurfacePlan {
    pub fn prepare_residency(&mut self) {
        self.has_incoming_first_draw = false;
        self.borrowed_scratch.clear();
        self.unknown_scratch_layers.clear();
        for surface in self.surfaces.iter().filter(|s| s.active) {
            self.has_incoming_first_draw |= surface.replay_priority
                == pax_runtime::engine::surface_work::INCOMING_FIRST_DRAW_RANK;
            if surface.borrowed_scratch.is_none() {
                self.unknown_scratch_layers.insert(surface.layer_id);
            } else if surface.borrowed_scratch == Some(true) && surface.replay_priority > 0 {
                self.borrowed_scratch
                    .entry(surface.layer_id)
                    .or_default()
                    .insert(surface.key.clone());
            }
        }
    }

    pub fn surface_borrows_scratch(&self, layer: usize, key: &str) -> Option<bool> {
        (!self.updating && !self.unknown_scratch_layers.contains(&layer)).then(|| {
            self.borrowed_scratch
                .get(&layer)
                .is_some_and(|keys| keys.contains(key))
        })
    }

    pub fn layer_outside_viewport(&self, layer: usize) -> bool {
        !self.updating && self.layers_without_visible_tiles.contains(&layer)
    }

    // Re-read at dispatch and after waits. A priority belongs to the current
    // committed demand, never to a job's enqueue time or an expired deadline.
    pub fn initialization_priority(
        &self,
        layer: Option<usize>,
        available: impl Fn(&InstalledSurface) -> bool,
    ) -> i32 {
        if self.updating {
            return i32::MAX;
        }
        self.surfaces
            .iter()
            .filter(|s| s.active && layer.is_none_or(|layer| s.layer_id == layer))
            .filter(|s| available(s))
            .map(|s| s.replay_priority)
            .min()
            .unwrap_or(i32::MAX)
    }

    pub fn accepts(&self, next: &Self) -> bool {
        let mut identities = HashSet::new();
        next.version == 2
            && next.revision > self.revision
            && next.surfaces.iter().all(|s| {
                !s.id.is_empty()
                    && !s.generation.is_empty()
                    && !s.host_signature.is_empty()
                    && identities.insert(s.id.as_str())
            })
            && next.pending.iter().all(|id| identities.insert(id.as_str()))
            && next
                .pending
                .iter()
                .all(|id| !next.surfaces.iter().any(|surface| surface.id == *id))
            && next.surfaces.iter().all(|s| {
                s.width.is_finite()
                    && s.height.is_finite()
                    && s.width > 0.0
                    && s.height > 0.0
                    && s.backing_width > 0
                    && s.backing_height > 0
                    && s.left.is_finite()
                    && s.top.is_finite()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(revision: u32) -> InstalledSurfacePlan {
        InstalledSurfacePlan {
            version: 2,
            revision,
            surfaces: vec![InstalledSurface {
                id: "1-tile-0".into(),
                layer_id: 1,
                generation: "7".into(),
                key: "tile-0".into(),
                host_signature: "scroller:3".into(),
                left: 0.0,
                top: 0.0,
                width: 100.0,
                height: 100.0,
                backing_width: 200,
                backing_height: 200,
                density_clamped: false,
                replay_priority: -1,
                borrowed_scratch: Some(false),
                active: true,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn only_a_committed_optional_borrower_can_release_scratch() {
        let mut p = plan(1);
        p.surfaces[0].borrowed_scratch = Some(true);
        p.prepare_residency();
        assert_eq!(p.surface_borrows_scratch(1, "tile-0"), Some(false));
        p.surfaces[0].replay_priority = 12;
        p.prepare_residency();
        assert_eq!(p.surface_borrows_scratch(1, "tile-0"), Some(true));
        assert_eq!(p.surface_borrows_scratch(0, "tile-0"), Some(false));
        p.surfaces[0].borrowed_scratch = None;
        p.prepare_residency();
        assert_eq!(p.surface_borrows_scratch(1, "tile-0"), None);
        p.updating = true;
        assert_eq!(p.surface_borrows_scratch(1, "tile-0"), None);
        p.updating = false;
        p.surfaces[0].borrowed_scratch = Some(false);
        p.prepare_residency();
        assert_eq!(p.surface_borrows_scratch(1, "tile-0"), Some(false));
    }

    #[test]
    fn viewport_exclusions_expire_as_soon_as_a_replacement_plan_begins() {
        let mut current = plan(1);
        assert!(!current.layer_outside_viewport(2));
        current.layers_without_visible_tiles.insert(2);
        assert!(current.layer_outside_viewport(2));
        assert!(!current.layer_outside_viewport(1));
        current.updating = true;
        assert!(!current.layer_outside_viewport(2));
    }

    #[test]
    fn publication_is_monotonic_and_priority_is_not_identity() {
        let current = plan(3);
        assert!(!current.accepts(&plan(3)));
        let mut next = plan(4);
        next.surfaces[0].replay_priority = 27;
        assert!(current.accepts(&next));
        assert_eq!(next.surfaces[0].generation, current.surfaces[0].generation);
        next.version = 3;
        assert!(!current.accepts(&next));
    }

    #[test]
    fn invalid_or_duplicate_assignments_cannot_be_published() {
        let current = InstalledSurfacePlan::default();
        let mut next = plan(1);
        next.pending.push("1-tile-0".into());
        assert!(!current.accepts(&next));
        next.pending.clear();
        next.surfaces.push(next.surfaces[0].clone());
        assert!(!current.accepts(&next));
        next.surfaces.pop();
        next.surfaces[0].width = f64::NAN;
        assert!(!current.accepts(&next));
    }

    #[test]
    fn pending_allocations_and_empty_teardown_are_explicit() {
        let current = plan(2);
        let mut next = plan(3);
        next.pending.push("2-tile-0".into());
        assert!(current.accepts(&next));
        next.surfaces.clear();
        next.pending.clear();
        assert!(current.accepts(&next));
        // A newly mounted chassis has an independent revision lifetime.
        assert!(InstalledSurfacePlan::default().accepts(&plan(1)));
    }

    #[test]
    fn waiting_initialization_yields_to_current_demand_not_old_priority() {
        let mut current = plan(1);
        let mut next = current.surfaces[0].clone();
        next.id = "2-tile-0".into();
        next.layer_id = 2;
        next.replay_priority = 10;
        current.surfaces.push(next);
        assert_eq!(current.initialization_priority(None, |_| true), -1);
        // Simulate a scroll while a job is waiting for the GPU-context lock.
        current.surfaces[0].replay_priority = 20;
        current.surfaces[1].replay_priority = -2;
        assert!(
            current.initialization_priority(Some(1), |_| true)
                > current.initialization_priority(None, |_| true)
        );
        // Already-owned backings and parked/retired work cannot block new work.
        assert_eq!(
            current.initialization_priority(None, |s| s.layer_id != 2),
            20
        );
        current.surfaces[0].active = false;
        assert_eq!(current.initialization_priority(Some(1), |_| true), i32::MAX);
        current.surfaces.clear();
        assert_eq!(current.initialization_priority(None, |_| true), i32::MAX);
        current = plan(2);
        current.updating = true;
        assert_eq!(current.initialization_priority(None, |_| true), i32::MAX);
    }
}
