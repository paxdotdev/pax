use super::{area, rect, Host, Id, Scene};
use crate::engine::startup::selection_capture::footprint;
use crate::{ExpandedNodeIdentifier, RuntimeContext};
use kurbo::Vec2;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// A new native scroller has a settled engine pose before it has a browser
/// viewport. Keep that pose in its parent's indexed coordinates so a newer
/// parent scroll can move both its bounds and its intermediate clip together.
#[derive(Clone, PartialEq)]
pub(super) struct Sample {
    relative: Host,
    parent_basis: [f64; 4],
    parent_viewport: [f64; 2],
}

impl Sample {
    pub(super) fn capture(ctx: &RuntimeContext, id: Id) -> Option<Self> {
        let node = ctx.get_expanded_node_by_eid(ExpandedNodeIdentifier(id))?;
        let state = ctx.get_scroller_surface_state(id)?;
        let f = footprint(ctx, &node);
        let parent = f.host?;
        let parent_node = ctx.get_expanded_node_by_eid(ExpandedNodeIdentifier(parent))?;
        let parent_state = ctx.get_scroller_surface_state(parent)?;
        // A projected scroll can move different points by different amounts.
        // Wait for the browser to establish such a chart.
        let basis = |n: &crate::ExpandedNode| {
            if n.has_perspective_camera() {
                return None;
            }
            let affine = ctx
                .native_presentation_projection_for_node(n)?
                .mapping()
                .as_affine()?;
            let [a, b, c, d, _, _] = affine.as_coeffs();
            (affine.determinant().is_finite() && affine.determinant() != 0.).then_some([a, b, c, d])
        };
        let bias = Vec2::new(f.host_bias[0], f.host_bias[1]);
        let bounds = rect(f.bounds?) + bias;
        let (x, y) = ctx.get_scroller_surface_scroll(id)?;
        let viewport = [state.viewport_width, state.viewport_height];
        let content = [state.content_width, state.content_height];
        let origin = state.content_origin;
        let offset = [x, y];
        if !bounds.is_finite()
            || !area(bounds)
            || !viewport.iter().all(|v| v.is_finite() && *v > 0.)
            || !content.iter().all(|v| v.is_finite() && *v >= 0.)
            || !offset.iter().chain(&origin).all(|v| v.is_finite())
        {
            return None;
        }
        let clip = f.clip.map(|r| rect(r) + bias);
        if clip.is_some_and(|r| !r.is_finite()) {
            return None;
        }
        Some(Self {
            relative: Host {
                id,
                parent: Some(parent),
                bounds,
                clip,
                viewport,
                offset,
                content,
                origin,
                basis: basis(&node)?,
                projective: false,
                travel: [0.; 2],
            },
            parent_basis: basis(&parent_node)?,
            parent_viewport: [parent_state.viewport_width, parent_state.viewport_height],
        })
    }

    fn against(&self, parent: &Host) -> Option<Host> {
        if parent.projective
            || parent.basis != self.parent_basis
            || parent.viewport != self.parent_viewport
        {
            return None;
        }
        let mut host = self.relative.clone();
        let delta = -parent.bias();
        host.bounds = host.bounds + delta;
        host.clip = host.clip.map(|r| r + delta);
        Some(host)
    }
}

#[derive(Default)]
pub(super) struct PendingHosts(BTreeMap<Id, Option<Sample>>);

impl PendingHosts {
    pub(super) fn lifetime_changed(&mut self, id: Id, pending: bool) -> bool {
        if pending {
            self.0.insert(id, None)
        } else {
            self.0.remove(&id)
        }
        .flatten()
        .is_some()
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        self.0.keys().copied()
    }

    pub(super) fn update(&mut self, id: Id, sample: Option<Sample>) -> bool {
        let Some(previous) = self.0.get_mut(&id) else {
            return false;
        };
        if *previous == sample {
            return false;
        }
        *previous = sample;
        true
    }

    pub(super) fn observed(
        &mut self,
        observed: &BTreeMap<Id, crate::engine::surface_preparation::PreparationHost>,
    ) {
        self.0.retain(|id, _| !observed.contains_key(id));
    }

    pub(super) fn mount_scene<'a>(&self, observed: &'a Scene) -> Cow<'a, Scene> {
        let mut scene = Cow::Borrowed(observed);
        if self.0.is_empty() {
            return scene;
        }
        let mut visited = BTreeSet::new();
        for &id in self.0.keys() {
            self.place(id, &mut scene, &mut visited);
        }
        scene
    }

    fn place(&self, id: Id, scene: &mut Cow<'_, Scene>, visited: &mut BTreeSet<Id>) {
        if scene.hosts.contains_key(&id) || !visited.insert(id) {
            return;
        }
        let Some(Some(sample)) = self.0.get(&id) else {
            return;
        };
        let Some(parent) = sample.relative.parent else {
            return;
        };
        self.place(parent, scene, visited);
        if let Some(host) = scene.hosts.get(&parent).and_then(|p| sample.against(p)) {
            scene.to_mut().hosts.insert(id, host);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::selection_policy::{regions::Plan, Tier, MOUNT_LEAD_VIEWPORTS};
    const BASIS: [f64; 4] = [1., 0., 0., 1.];

    fn host(id: Id, parent: Option<Id>, bounds: [f64; 4], offset: [f64; 2]) -> Host {
        let bounds = rect(bounds);
        Host {
            id,
            parent,
            bounds,
            clip: None,
            viewport: [bounds.width(), bounds.height()],
            offset,
            content: [50000., 12000.],
            origin: [0.; 2],
            basis: BASIS,
            projective: false,
            travel: [0.; 2],
        }
    }

    fn sample(host: Host, parent: &Host) -> Option<Sample> {
        Some(Sample {
            relative: host,
            parent_basis: parent.basis,
            parent_viewport: parent.viewport,
        })
    }

    #[test]
    fn nested_mounts_follow_observed_scroll_reversal_clip_and_handoff() {
        let mut scene = Scene::new(rect([0., 0., 1440., 840.]));
        let root = host(1, None, [0., 0., 1440., 840.], [0., 2780.]);
        let mut carousel = host(9, Some(1), [0., 3006., 1440., 3540.], [16082., 0.]);
        carousel.clip = Some(rect([0., 3006., 1300., 3528.]));
        let inner = host(2, Some(9), [16082., 18., 16432., 492.], [40., 0.]);
        let mut pending = PendingHosts::default();
        pending.0.insert(2, sample(inner, &carousel));
        pending.0.insert(9, sample(carousel, &root));
        scene.hosts.insert(1, root);
        let card = rect([40., 0., 150., 25.]);
        for (outer_y, visible) in [(2780., true), (1910., false), (2720., true)] {
            scene.hosts.get_mut(&1).unwrap().offset[1] = outer_y;
            let with = pending.mount_scene(&scene);
            let f = Plan::build(&with, Some(2), MOUNT_LEAD_VIEWPORTS);
            assert_eq!(f.tier(card) == Tier::Visible, visible);
            assert_eq!(
                with.hosts[&2].bounds,
                rect([0., 3024. - outer_y, 350., 3498. - outer_y])
            );
            assert_eq!(
                with.hosts[&9].clip,
                Some(rect([0., 3006. - outer_y, 1300., 3528. - outer_y]))
            );
            assert_eq!(scene.hosts.len(), 1);
        }
        // A clip acquired before publication must demote the child.
        pending
            .0
            .get_mut(&9)
            .unwrap()
            .as_mut()
            .unwrap()
            .relative
            .clip = Some(rect([500., 3006., 1300., 3528.]));
        assert_ne!(
            Plan::build(&pending.mount_scene(&scene), Some(2), 0.).tier(card),
            Tier::Visible
        );
        // An observed parent wins even if its first measured position differs.
        let measured = host(9, Some(1), [600., 100., 2040., 634.], [16090., 0.]);
        scene.hosts.insert(9, measured.clone());
        let with = pending.mount_scene(&scene);
        assert_eq!(with.hosts[&9], measured);
        assert_eq!(with.hosts[&2].bounds.x0, 592.);
    }

    #[test]
    fn missing_changed_and_cyclic_parent_charts_cannot_promote_a_mount() {
        let mut scene = Scene::new(rect([0., 0., 200., 200.]));
        let root = host(1, None, [0., 0., 200., 200.], [0., 0.]);
        let child = host(2, Some(1), [5., 5., 75., 75.], [0., 0.]);
        let mut pending = PendingHosts::default();
        pending.0.insert(2, sample(child.clone(), &root));
        assert!(pending.mount_scene(&scene).hosts.is_empty());
        scene.hosts.insert(1, root.clone());
        scene.hosts.get_mut(&1).unwrap().projective = true;
        assert!(!pending.mount_scene(&scene).hosts.contains_key(&2));
        scene.hosts.get_mut(&1).unwrap().projective = false;
        scene.hosts.get_mut(&1).unwrap().viewport[0] = 100.;
        assert!(!pending.mount_scene(&scene).hosts.contains_key(&2));
        scene.hosts.clear();
        let mut cyclic = root;
        cyclic.parent = Some(2);
        pending.0.insert(1, sample(cyclic, &child));
        assert!(pending.mount_scene(&scene).hosts.is_empty());
    }
    #[test]
    fn unmount_retires_an_unpublished_pose_and_remount_requires_new_geometry() {
        let root = host(1, None, [0., 0., 200., 200.], [0., 0.]);
        let child = host(2, Some(1), [5., 5., 75., 75.], [0., 0.]);
        let mut scene = Scene::new(root.bounds);
        let mut pending = PendingHosts::default();
        pending.0.insert(2, sample(child, &root));
        scene.hosts.insert(1, root);
        assert!(pending.mount_scene(&scene).hosts.contains_key(&2));
        assert!(pending.lifetime_changed(2, false));
        assert!(!pending.mount_scene(&scene).hosts.contains_key(&2));
        pending.lifetime_changed(2, true);
        assert!(!pending.mount_scene(&scene).hosts.contains_key(&2));
    }
}
