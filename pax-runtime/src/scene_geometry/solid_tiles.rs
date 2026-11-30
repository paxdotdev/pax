//! Tile membership of opaque solids sharing an orthographic presentation chart.
use super::{finite, intersects, SpatialIndex, TILE_CULL_BOUNDS_PAD};
use kurbo::{Affine, Point, Rect, Vec2};
use pax_runtime_api::math::{Generic, Transform3};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) type Matrix = Transform3<Generic>;
pub(crate) type GroupKey = (usize, u32);

/// Canvas x/y are an affine function of anchor x/y at each anchor-local depth.
#[derive(Clone, Copy)]
pub(crate) struct TileFrame {
    pub world: Matrix,
    pub view: crate::camera::PresentationView,
    pub mapping: Affine,
    xy: Affine,
    z: Vec2,
}

impl TileFrame {
    pub fn new(
        world: Matrix,
        view: crate::camera::PresentationView,
        mapping: Affine,
    ) -> Option<Self> {
        if view.is_perspective() || !world.is_affine() {
            return None;
        }
        let m = view
            .mesh(world.coeffs())?
            .post_mapping(mapping.into())
            .matrix();
        if !m.iter().all(|x| x.is_finite())
            || m[3] != 0.
            || m[7] != 0.
            || m[11] != 0.
            || m[15] != 1.
        {
            return None;
        }
        let xy = Affine::new([m[0], m[1], m[4], m[5], m[12], m[13]]);
        Some(Self {
            world,
            view,
            mapping,
            xy,
            z: Vec2::new(m[8], m[9]),
        })
    }

    fn local_region(&self, region: Rect, depth: [f64; 2], radius: [f64; 3]) -> Option<Rect> {
        let [a, b, c, d, _, _] = self.xy.as_coeffs();
        let scale = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        if !finite(region) || self.xy.determinant().abs() <= 1e-8 * scale * scale {
            // Edge-on and poorly conditioned charts still have drawable solids.
            return None;
        }
        // An oriented solid can have an empty corner in its canvas AABB.
        // A matching AABB still implies that its center lies in this rectangle.
        let region = region.inflate(
            TILE_CULL_BOUNDS_PAD
                + a.abs() * radius[0]
                + c.abs() * radius[1]
                + self.z.x.abs() * radius[2],
            TILE_CULL_BOUNDS_PAD
                + b.abs() * radius[0]
                + d.abs() * radius[1]
                + self.z.y.abs() * radius[2],
        );
        let inv = self.xy.inverse();
        let at = |z| inv.transform_rect_bbox(region - self.z * z);
        let bound = at(depth[0]).union(at(depth[1]));
        if !finite(bound) {
            return None;
        }
        // Include outward rounding in the inversion, including cancellation at
        // large chart origins. The final test uses the actual canvas footprint.
        let magnitude = |r: Rect| r.x0.abs().max(r.y0.abs()).max(r.x1.abs()).max(r.y1.abs());
        let extent = magnitude(region)
            + self.xy.translation().hypot()
            + self.z.hypot() * depth[0].abs().max(depth[1].abs());
        let tolerance = 128.
            * f64::EPSILON
            * (1.
                + magnitude(bound)
                + extent * inv.as_coeffs()[..4].iter().map(|x| x.abs()).sum::<f64>());
        Some(bound.inflate(tolerance, tolerance))
    }
}

struct Group {
    centers: SpatialIndex,
    envelope: Option<Envelope>,
    frame: TileFrame,
}

#[derive(Clone, Copy)]
struct Envelope {
    depth: [f64; 2],
    radius: [f64; 3],
}

impl Envelope {
    fn for_mesh(local: Matrix) -> Self {
        let m = local.coeffs();
        // ConvexMesh's conservative local box spans [-1, 1] on all three axes.
        Self {
            depth: [m[14]; 2],
            radius: std::array::from_fn(|i| m[i].abs() + m[4 + i].abs() + m[8 + i].abs()),
        }
    }

    fn union(mut self, other: Self) -> Self {
        self.depth[0] = self.depth[0].min(other.depth[0]);
        self.depth[1] = self.depth[1].max(other.depth[1]);
        for (radius, other) in self.radius.iter_mut().zip(other.radius) {
            *radius = radius.max(other);
        }
        self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Member {
    pub key: GroupKey,
    pub node_local: Matrix,
    pub mesh_local: Matrix,
    pub motion: Motion,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    Settled,
    Inherited,
    Refit,
}

#[derive(Default)]
pub(crate) struct SolidTiles {
    pub members: HashMap<u32, Member>,
    by_layer: HashMap<usize, HashMap<u32, Group>>,
}

impl SolidTiles {
    pub fn has_layer(&self, layer: usize) -> bool {
        self.by_layer.contains_key(&layer)
    }

    pub fn remove(&mut self, id: u32) {
        let Some(member) = self.members.remove(&id) else {
            return;
        };
        let (layer, anchor) = member.key;
        let groups = self.by_layer.get_mut(&layer).unwrap();
        let group = groups.get_mut(&anchor).unwrap();
        group.centers.remove(id);
        group.envelope = None;
        if group.centers.is_empty() {
            groups.remove(&anchor);
        }
        if groups.is_empty() {
            self.by_layer.remove(&layer);
        }
    }

    pub fn insert(&mut self, id: u32, member: Member, frame: TileFrame) -> bool {
        let key = member.key;
        let m = member.mesh_local.coeffs();
        let center = Point::new(m[12], m[13]);
        let extent = Envelope::for_mesh(member.mesh_local);
        if !member.mesh_local.is_affine() || !m.iter().chain(&extent.radius).all(|v| v.is_finite())
        {
            self.remove(id);
            return false;
        }
        if self.members.get(&id).map(|m| m.key) != Some(key) {
            self.remove(id);
        }
        let old = self.members.insert(id, member);
        let group = self
            .by_layer
            .entry(key.0)
            .or_default()
            .entry(key.1)
            .or_insert_with(|| Group {
                centers: SpatialIndex::default(),
                envelope: Some(extent),
                frame,
            });
        group.frame = frame;
        if old.is_some_and(|m| m.mesh_local != member.mesh_local) {
            group.envelope = None;
        } else {
            group.envelope = group.envelope.map(|prior| prior.union(extent));
        }
        group
            .centers
            .insert(id, Some(Rect::from_points(center, center)));
        true
    }

    pub fn update_frame(&mut self, key: GroupKey, frame: TileFrame) {
        if let Some(group) = self
            .by_layer
            .get_mut(&key.0)
            .and_then(|groups| groups.get_mut(&key.1))
        {
            group.frame = frame;
        }
    }

    pub fn candidates(&mut self, layer: usize, regions: &[Rect], result: &mut HashSet<u32>) {
        let Some(groups) = self.by_layer.get_mut(&layer) else {
            return;
        };
        let mut ids = HashSet::new();
        for group in groups.values_mut() {
            // A removed or refitted outlier must not widen all future queries.
            // Rebuild once after a batch of edits; shared motion preserves this envelope.
            let extent = *group.envelope.get_or_insert_with(|| {
                group
                    .centers
                    .bounds
                    .keys()
                    .map(|id| Envelope::for_mesh(self.members[id].mesh_local))
                    .reduce(Envelope::union)
                    .expect("empty solid groups are retired")
            });
            for &region in regions {
                if region.x1 < region.x0 || region.y1 < region.y0 {
                    continue;
                }
                let Some(local) = group
                    .frame
                    .local_region(region, extent.depth, extent.radius)
                else {
                    result.extend(group.centers.bounds.keys().copied());
                    break;
                };
                group.centers.candidates(local, &mut ids);
                result.extend(
                    ids.drain()
                        .filter(|id| intersects(group.centers.bounds[id], local)),
                );
            }
        }
    }

    pub fn renumber(&mut self, layers: &BTreeMap<usize, usize>) {
        for (&old, &new) in layers.iter().rev() {
            if let Some(groups) = self.by_layer.remove(&old) {
                for (&anchor, group) in &groups {
                    for id in group.centers.bounds.keys() {
                        self.members.get_mut(id).unwrap().key = (new, anchor);
                    }
                }
                self.by_layer.insert(new, groups);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_runtime_api::{math::Vector3, mesh3::ConvexMesh};

    fn leaf(key: GroupKey, x: f64, y: f64, z: f64, extent: f64) -> Member {
        let node_local = Matrix::translate(Vector3::new(x, y, z)) * Matrix::rotate_z(x * 0.03);
        let mesh_local =
            node_local * Matrix::rotate_x(y * 0.03) * Matrix::scale(Vector3::new(extent, 20., 4.));
        Member {
            key,
            node_local,
            mesh_local,
            motion: Motion::Settled,
        }
    }

    // Project the ordinary mesh to obtain the same padded AABB as paint. In particular
    // its corners may lie outside the rotated solid, so a ray/box overlap is insufficient.
    #[test]
    fn parent_queries_cover_exhaustive_projected_boxes_across_reversals() {
        let mut tiles = SolidTiles::default();
        let cube = ConvexMesh::cube();
        let key = (2, 33);
        let mapping = Affine::translate((-313., 87.))
            * Affine::rotate(0.28)
            * Affine::scale_non_uniform(0.7, 1.2);
        let frame = |angle: f64| {
            TileFrame::new(
                Matrix::rotate_z(0.47) * Matrix::rotate_y(angle.to_radians()),
                Default::default(),
                mapping,
            )
            .unwrap()
        };
        for id in 0..120 {
            let m = leaf(
                key,
                f64::from(id % 15) * 82.,
                f64::from(id / 15) * 49.,
                f64::from(id % 9) * 50. - 200.,
                f64::from(id % 5) * 9. + 6.,
            );
            assert!(tiles.insert(id, m, frame(0.)));
        }
        for angle in [0., 35., 89.99999999, 90., 98., 176., -32., 0.] {
            let frame = frame(angle);
            tiles.update_frame(key, frame);
            let boxes: Vec<_> = tiles
                .members
                .iter()
                .map(|(&id, member)| {
                    let pose = cube
                        .posed((frame.world * member.mesh_local).coeffs())
                        .unwrap();
                    let projection = frame
                        .view
                        .mesh(pose.transform)
                        .unwrap()
                        .post_mapping(mapping.into());
                    let r = pose
                        .projected(projection)
                        .conservative_coverage_bounds()
                        .unwrap()
                        .inflate(TILE_CULL_BOUNDS_PAD, TILE_CULL_BOUNDS_PAD);
                    (id, r)
                })
                .collect();
            for (_, r) in &boxes {
                for region in [
                    Rect::new(r.x1, r.y0, r.x1, r.y0),
                    Rect::new(r.x0 - 80., r.y1 - 1., r.x0 + 80., r.y1 + 1.),
                ] {
                    let mut candidates = HashSet::new();
                    tiles.candidates(key.0, &[region], &mut candidates);
                    assert!(
                        boxes
                            .iter()
                            .all(|(id, bounds)| !intersects(Some(*bounds), region)
                                || candidates.contains(id)),
                        "lost tile member at {angle} degrees in {region:?}"
                    );
                }
            }
        }
        let frame = frame(0.);
        tiles.insert(0, leaf(key, 1e5, 1e5, 5e4, 1e6), frame);
        let mut far = HashSet::new();
        let region = Rect::new(9e4, 9e4, 11e4, 11e4);
        tiles.candidates(2, &[region], &mut far);
        assert!(far.contains(&0));
        tiles.remove(0);
        tiles.renumber(&BTreeMap::from([(2, 4)]));
        far.clear();
        tiles.candidates(4, &[region], &mut far);
        assert!(
            far.is_empty(),
            "a retired outlier must release its envelope"
        );
        let all = Rect::new(
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::INFINITY,
        );
        tiles.candidates(2, &[all], &mut far);
        assert!(far.is_empty());
        tiles.candidates(4, &[all], &mut far);
        assert_eq!(far.len(), 119);
    }
}
