//! Shared, budgeted solid/support coverage for native and GPU consumers. Keys describe mounted identities; values contain
//! no nodes or subscriptions. Only the active version of a pair is retained.

use crate::{
    mesh3::{MeshProjection, ProjectedMesh, TriangleMesh},
    DepthPlane,
};
use kurbo::{BezPath, PathEl};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};

/// Mounted solid/support pair in one projection chart and compositing domain.
/// Node identities include mount epochs so recycled numeric IDs cannot alias.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RelationKey {
    /// Solid node ID and mount epoch.
    pub occluder: (u32, u64),
    /// Certified coplanar support owner ID and mount epoch.
    pub support: (u32, u64),
    /// Compositing domain; relations never cross its isolation boundary.
    pub domain: usize,
    /// Zero is the native/window chart; renderer leases own other chart IDs.
    pub chart: u64,
}

impl RelationKey {
    // Tile teardown supplies a numeric node ID, irrespective of its role or mount epoch.
    fn chart_nodes(&self) -> [(u64, u32); 2] {
        [(self.chart, self.occluder.0), (self.chart, self.support.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        math::{Generic, Transform3},
        mesh3::{ConvexMesh, MeshProjection},
    };

    fn triangulated_grid(missing: [usize; 2]) -> Vec<Vec<[f64; 2]>> {
        let mut triangles = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                if [x, y] == missing {
                    continue;
                }
                let (x, y) = (x as f64, y as f64);
                triangles.push(vec![[x, y], [x + 1., y], [x, y + 1.]]);
                triangles.push(vec![[x + 1., y], [x + 1., y + 1.], [x, y + 1.]]);
            }
        }
        triangles
    }

    #[test]
    fn cancellation_preserves_signed_edge_counts_across_holes_and_overlaps() {
        let signed_edges = |contours: &[Vec<[f64; 2]>]| {
            let mut counts = HashMap::<_, i32>::new();
            for contour in contours {
                for (&p, &q) in contour.iter().zip(contour.iter().cycle().skip(1)) {
                    let [a, b] = [p, q].map(|point| point.map(f64::to_bits));
                    *counts.entry([a, b]).or_default() += 1;
                    *counts.entry([b, a]).or_default() -= 1;
                }
            }
            counts.retain(|_, count| *count != 0);
            counts
        };
        let mut input = triangulated_grid([1, 1]);
        assert_eq!(cancel_edges(input.clone()).len(), 2, "outer rim and hole");

        // A disconnected island with a duplicated face and a one-ULP gap.
        let face = vec![[5., 0.], [6., 0.], [5., 1.]];
        let near = f64::from_bits(6_f64.to_bits() + 1);
        input.extend([
            face.clone(),
            face,
            vec![[6., 0.], [6., 1.], [5., 1.]],
            vec![[near, 0.], [7., 0.], [near, 1.]],
        ]);
        let output = cancel_edges(input.clone());
        assert!(output.len() < input.len());
        assert_eq!(signed_edges(&output), signed_edges(&input));
    }

    #[test]
    fn cancellation_keeps_triangles_when_the_only_outline_is_concave() {
        let input = triangulated_grid([0, 0]);
        assert_eq!(cancel_edges(input.clone()), input);
    }

    #[test]
    fn charts_share_one_budget_and_retire_without_touching_other_consumers() {
        let cache = Rc::new(RefCell::new(Relations::with_budget(2, 8192)));
        let native = RelationKey {
            occluder: (1, 7),
            support: (2, 9),
            domain: 3,
            chart: 0,
        };
        let mesh = ConvexMesh::sphere(12, 6);
        let projection =
            MeshProjection::new(Transform3::<Generic>::identity().coeffs(), false).unwrap();
        let solid = mesh.projected(projection, None);
        let path = cache
            .borrow_mut()
            .front_coverage(native, &solid, DepthPlane::default());
        let tile = RelationChart::new(cache.clone());
        let tile_key = RelationKey {
            chart: tile.id,
            ..native
        };
        let clipped = mesh.projected(projection, Some(kurbo::Rect::new(-0.5, -0.5, 0.5, 0.5)));
        let tile_path =
            cache
                .borrow_mut()
                .front_coverage(tile_key, &clipped, DepthPlane::default());
        assert_ne!(
            path, tile_path,
            "computational viewport is not a reusable window mask"
        );
        assert_eq!(cache.borrow().residency().0, 2);
        tile.remove_node(1);
        assert_eq!(cache.borrow().residency().0, 1);
        assert!(Rc::ptr_eq(
            &path,
            &cache
                .borrow_mut()
                .front_coverage(native, &solid, DepthPlane::default())
        ));
        cache
            .borrow_mut()
            .front_coverage(tile_key, &clipped, DepthPlane::default());
        drop(tile);
        assert_eq!(cache.borrow().residency().0, 1);
        cache.borrow_mut().remove(2);
        assert_eq!(cache.borrow().residency(), (0, 0));
    }

    #[test]
    fn chart_membership_matches_resident_relations_through_retirement_and_eviction() {
        let store = Rc::new(RefCell::new(Relations::with_budget(5, 8192)));
        let tile = RelationChart::new(store.clone());
        let other = RelationChart::new(store.clone());
        let solid = ConvexMesh::cube().projected(
            MeshProjection::new(Transform3::<Generic>::identity().coeffs(), false).unwrap(),
            None,
        );
        let check = || {
            let cache = store.borrow();
            let mut expected = HashMap::new();
            for key in cache.records.keys() {
                *expected.entry((key.chart, key.occluder.0)).or_default() += 1usize;
                *expected.entry((key.chart, key.support.0)).or_default() += 1usize;
            }
            assert_eq!(cache.chart_nodes, expected);
        };
        let insert = |chart, occluder, support, epoch| {
            let key = RelationKey {
                chart,
                domain: 0,
                occluder: (occluder, epoch),
                support: (support, epoch),
            };
            store
                .borrow_mut()
                .front_coverage(key, &solid, DepthPlane::default());
            check();
        };
        insert(tile.id, 1, 2, 1);
        insert(tile.id, 1, 2, 2);
        insert(tile.id, 2, 2, 2);
        insert(other.id, 1, 2, 1);
        insert(0, 1, 2, 1);
        tile.remove_node(99);
        assert_eq!(store.borrow().records.len(), 5);
        tile.remove_node(2);
        check();
        assert_eq!(store.borrow().records.len(), 2);
        for id in 10..20 {
            insert(tile.id, id, 1, 3);
        }
        assert!(store.borrow().stats.evictions > 0);
        drop(tile);
        check();
        insert(other.id, 7, 8, 4);
        insert(0, 8, 9, 5);
        store.borrow_mut().remove(8);
        check();
        assert_eq!(store.borrow().residency(), (0, 0));
    }

    #[test]
    fn active_relation_versions_share_coverage_and_obey_both_budgets() {
        let mesh = ConvexMesh::sphere(12, 6);
        let solid = mesh.projected(
            MeshProjection::new(Transform3::<Generic>::identity().coeffs(), false).unwrap(),
            None,
        );
        let key = RelationKey {
            occluder: (1, 1),
            support: (2, 1),
            domain: 0,
            chart: 0,
        };
        let mut cache = Relations::with_budget(2, 8192);
        let a = cache.front_coverage(key, &solid, DepthPlane::default());
        assert!(Rc::ptr_eq(
            &a,
            &cache.front_coverage(key, &solid, DepthPlane::default())
        ));
        let weak = Rc::downgrade(&a);
        drop(a);
        let changed = DepthPlane {
            presentation_layer: 0,
            coefficients: [0.1, 0., 0.2],
            backface: false,
        };
        let result = cache.front_coverage(key, &solid, changed);
        assert!(
            weak.upgrade().is_none(),
            "only the active pair revision is retained"
        );
        let expected = solid.front_contours(changed);
        assert_eq!(
            result
                .elements()
                .iter()
                .filter(|e| matches!(e, PathEl::MoveTo(_)))
                .count(),
            expected.len()
        );
        for support in 3..30 {
            cache.front_coverage(
                RelationKey {
                    support: (support, 1),
                    ..key
                },
                &solid,
                changed,
            );
            assert!(cache.residency().0 <= 2 && cache.residency().1 <= 8192);
        }
        assert!(cache.stats.evictions > 0);
        assert_eq!(
            cache.front_coverage(key, &solid, changed).as_ref(),
            result.as_ref(),
            "eviction changes work, never coverage"
        );
        cache.remove(1);
        assert_eq!(cache.residency(), (0, 0));
        let mut tiny = Relations::with_budget(2, 1);
        assert_eq!(
            tiny.front_coverage(key, &solid, changed).as_ref(),
            result.as_ref()
        );
        assert_eq!(tiny.residency(), (0, 0));
        assert_eq!(tiny.stats.oversized, 1);
    }
}

struct Relation {
    mesh: Weak<TriangleMesh>,
    projection: MeshProjection,
    viewport: Option<kurbo::Rect>,
    plane: [f64; 3],
    path: Rc<BezPath>,
    used: u64,
    bytes: usize,
}

/// Cumulative coverage work across all consumers of a relation store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelationStats {
    pub evaluations: u64,
    pub reuses: u64,
    pub evictions: u64,
    pub oversized: u64,
}

/// Exact coverage cache shared by native masks and GPU computational charts.
///
/// The default ceiling is 2,048 entries / 4 MiB of charged record and path data.
/// Eviction or an oversized result changes work, never geometric correctness.
/// Values contain no live nodes; mesh ownership is weak. GPU resources and
/// caller-owned copies are separate from this auxiliary cache budget.
pub struct Relations {
    records: HashMap<RelationKey, Relation>,
    // A support may still be referenced by another drawable on the same tile.
    // Count both ends of every resident relation, including shared or identical ends.
    chart_nodes: HashMap<(u64, u32), usize>,
    bytes: usize,
    clock: u64,
    max_entries: usize,
    max_bytes: usize,
    next_chart: u64,
    pub stats: RelationStats,
}

impl Default for Relations {
    fn default() -> Self {
        Self::with_budget(2048, 4 * 1024 * 1024)
    }
}

// The two directions of an interior edge contribute zero net winding.
// Cancel only bit-identical endpoints. This leaves holes, coincident faces
// and tiny gaps intact without having to infer whether a bevel is convex.
fn cancel_edges(input: Vec<Vec<[f64; 2]>>) -> Vec<Vec<[f64; 2]>> {
    // Skip small paths and bound temporary storage for large meshes.
    // Each clipped triangle contributes at most four edges.
    if !(16..=2048).contains(&input.len()) {
        return input;
    }

    struct Edge {
        from: [f64; 2],
        next: usize,
        keep: bool,
    }
    let size: usize = input.iter().map(Vec::len).sum();
    let mut edges: Vec<Edge> = Vec::with_capacity(size);
    let mut pending = HashMap::<_, usize>::with_capacity(size / 2);
    let mut matched = false;
    for contour in &input {
        let start = edges.len();
        for (i, &from) in contour.iter().enumerate() {
            let next = (i + 1) % contour.len();
            let a = from.map(f64::to_bits);
            let b = contour[next].map(f64::to_bits);
            let mut edge = Edge {
                from,
                next: start + next,
                keep: true,
            };
            if let Some(other) = pending.remove(&(b, a)) {
                // Swapping successors keeps every walk closed, even when
                // more than two triangles share an edge.
                std::mem::swap(&mut edges[other].next, &mut edge.next);
                edges[other].keep = false;
                edge.keep = false;
                matched = true;
            } else {
                pending.insert((a, b), start + i);
            }
            edges.push(edge);
        }
    }
    if !matched {
        return input;
    }
    let mut output = Vec::new();
    for start in 0..edges.len() {
        if !edges[start].keep {
            continue;
        }
        let mut contour = Vec::new();
        let mut i = start;
        loop {
            let edge = &mut edges[i];
            if std::mem::take(&mut edge.keep) {
                contour.push(edge.from);
            }
            i = edge.next;
            if i == start {
                break;
            }
        }
        if contour.len() >= 3 {
            output.push(contour);
        }
    }
    // The GPU clips a single piece as a convex polygon without running
    // the winding tessellator. A joined boundary can be concave.
    if output.len() < 2 {
        input
    } else {
        output
    }
}

impl Relations {
    /// Current entry count and charged bytes, excluding allocator overhead.
    pub fn residency(&self) -> (usize, usize) {
        (self.records.len(), self.bytes)
    }
    /// Creates one budget shared by every chart attached to this store.
    pub fn with_budget(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            records: HashMap::new(),
            chart_nodes: HashMap::new(),
            bytes: 0,
            clock: 0,
            max_entries,
            max_bytes,
            next_chart: 1,
            stats: RelationStats::default(),
        }
    }

    /// Returns projected solid coverage strictly in front of the support plane.
    /// Validates mesh identity, projection (including camera clips), computational
    /// viewport and plane coefficients before reusing the active pair revision.
    pub fn front_coverage(
        &mut self,
        key: RelationKey,
        solid: &Rc<ProjectedMesh>,
        plane: DepthPlane,
    ) -> Rc<BezPath> {
        self.clock += 1;
        if let Some(old) = self.records.get_mut(&key) {
            if old.mesh.ptr_eq(&Rc::downgrade(&solid.mesh))
                && old.projection == solid.projection
                && old.viewport == solid.projection_viewport()
                && old.plane == plane.coefficients
            {
                self.stats.reuses += 1;
                old.used = self.clock;
                return old.path.clone();
            }
        }
        self.stats.evaluations += 1;
        let contours = cancel_edges(solid.compute_front_contours(plane));
        // Charge exactly one element per vertex and a closing element per contour.
        let count = contours.iter().map(|points| points.len() + 1).sum();
        let mut path = BezPath::with_capacity(count);
        for contour in contours {
            path.move_to((contour[0][0], contour[0][1]));
            for p in &contour[1..] {
                path.line_to((p[0], p[1]));
            }
            path.close_path();
        }
        // Charge even shared index entries to each record to keep the existing byte ceiling.
        let bytes = std::mem::size_of::<Relation>()
            + std::mem::size_of::<RelationKey>()
            + 2 * std::mem::size_of::<((u64, u32), usize)>()
            + path.elements().len() * std::mem::size_of::<PathEl>();
        let path = Rc::new(path);
        if bytes > self.max_bytes || self.max_entries == 0 {
            self.remove_key(key);
            self.stats.oversized += 1;
            return path;
        }
        let previous = self.records.insert(
            key,
            Relation {
                mesh: Rc::downgrade(&solid.mesh),
                projection: solid.projection,
                viewport: solid.projection_viewport(),
                plane: plane.coefficients,
                path: path.clone(),
                used: self.clock,
                bytes,
            },
        );
        if let Some(previous) = previous {
            self.bytes -= previous.bytes;
        } else {
            for node in key.chart_nodes() {
                *self.chart_nodes.entry(node).or_default() += 1;
            }
        }
        self.bytes += bytes;
        // The newest revision fits by itself. Evicting after replacement keeps
        // both endpoint counts intact while this pair remains resident.
        while self.records.len() > self.max_entries || self.bytes > self.max_bytes {
            let key = *self
                .records
                .iter()
                .min_by_key(|(_, value)| value.used)
                .unwrap()
                .0;
            self.remove_key(key);
            self.stats.evictions += 1;
        }
        path
    }

    fn remove_key(&mut self, key: RelationKey) {
        if let Some(old) = self.records.remove(&key) {
            self.bytes -= old.bytes;
            Self::release_chart_nodes(&mut self.chart_nodes, &key);
        }
    }

    fn release_chart_nodes(chart_nodes: &mut HashMap<(u64, u32), usize>, key: &RelationKey) {
        for node in key.chart_nodes() {
            let count = chart_nodes
                .get_mut(&node)
                .expect("resident relation endpoint");
            *count -= 1;
            if *count == 0 {
                chart_nodes.remove(&node);
            }
        }
    }

    /// Retires all dependencies on an unmounted node across every chart.
    pub fn remove(&mut self, node: u32) {
        self.retain(|key| key.occluder.0 != node && key.support.0 != node);
    }

    fn retain(&mut self, keep: impl Fn(&RelationKey) -> bool) {
        self.records.retain(|key, record| {
            if keep(key) {
                true
            } else {
                self.bytes -= record.bytes;
                Self::release_chart_nodes(&mut self.chart_nodes, key);
                false
            }
        });
    }
}

/// Mounted geometry identity and shared cache, carried by retained drawing programs.
/// Contains no reactive node or platform resource ownership.
#[derive(Clone)]
pub struct CoverageContext {
    /// Drawable ID and mount epoch.
    pub node: (u32, u64),
    /// Certified coplanar support owner ID and mount epoch.
    pub support: (u32, u64),
    /// Compositing domain containing the drawable.
    pub domain: usize,
    /// Runtime-wide coverage owner shared with native presentation.
    pub relations: Rc<RefCell<Relations>>,
}

/// A renderer's computational chart. Dropping a tile/capture retires its entries
/// without invalidating native/window coverage or other live tiles.
pub struct RelationChart {
    pub relations: Rc<RefCell<Relations>>,
    pub id: u64,
}

impl RelationChart {
    /// Allocates a chart ID unique within this store for the renderer's lifetime.
    pub fn new(relations: Rc<RefCell<Relations>>) -> Self {
        let id = {
            let mut cache = relations.borrow_mut();
            let id = cache.next_chart;
            cache.next_chart = id.checked_add(1).expect("visibility chart ID overflow");
            id
        };
        Self { relations, id }
    }

    /// Tile eviction removes only this chart's dependence on a mounted node.
    pub fn remove_node(&self, node: u32) {
        let mut cache = self.relations.borrow_mut();
        if cache.chart_nodes.contains_key(&(self.id, node)) {
            cache.retain(|key| {
                key.chart != self.id || (key.occluder.0 != node && key.support.0 != node)
            });
        }
    }
}

impl Drop for RelationChart {
    fn drop(&mut self) {
        self.relations
            .borrow_mut()
            .retain(|key| key.chart != self.id);
    }
}
