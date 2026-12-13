//! Spatial priorities for pending mounts and surface work across nested scroll hosts.
//! Replay checks scheduling decisions against recorded geometry and operation deltas.
mod activity;
pub(in crate::engine) mod geometry;
mod indexed;
pub(in crate::engine) mod live;
mod pending_hosts;
#[cfg(any(test, feature = "profiling", feature = "scroll-selection-shadow"))]
mod reference;
mod regions;
#[cfg(any(test, feature = "scroll-selection-shadow"))]
mod replay;
#[cfg(test)]
mod tests;

use super::surface_preparation::PreparationPolicy;
use kurbo::{Rect, Vec2};
use std::cell::{RefCell, RefMut};
use std::collections::BTreeMap;

type Id = u32;
type Domain = Option<Id>;
type Resource = u8;

// Detached mounts prepare the incoming branch before its canvas surfaces need pixels.
const MOUNT_LEAD_VIEWPORTS: f64 = 1.0;
// Before the first gesture, reserve a single-axis lead for mounts only.
// At a scroll limit the unused half transfers to the other direction.
const INITIAL_MOUNT_RADIUS_VIEWPORTS: f64 = 10.0;
const EXTENDED_MOUNT_RADIUS_VIEWPORTS: f64 = 16.0;

/// Spatial demand for one observed viewport and its nested scroll hosts.
/// Surface residency and publication still validate their individual leases.
pub struct ViewportDemand {
    scene: Scene,
    plans: RefCell<BTreeMap<Domain, regions::Plan>>,
}

impl ViewportDemand {
    fn new(scene: Scene) -> Self {
        Self {
            scene,
            plans: Default::default(),
        }
    }

    /// Returns the spatial tier and distance of a rectangle in viewport coordinates.
    pub fn priority(&self, host: Option<u32>, projected: [f64; 4]) -> (u8, u64) {
        let plan = self.plan(host);
        plan.priority(rect(projected) + plan.bias)
    }

    fn plan(&self, host: Domain) -> RefMut<'_, regions::Plan> {
        RefMut::map(self.plans.borrow_mut(), |plans| {
            plans
                .entry(host)
                .or_insert_with(|| regions::Plan::build(&self.scene, host, 0.))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Host {
    id: Id,
    parent: Domain,
    bounds: Rect,
    clip: Option<Rect>,
    viewport: [f64; 2],
    offset: [f64; 2],
    content: [f64; 2],
    origin: [f64; 2],
    basis: [f64; 4],
    projective: bool,
    travel: [f64; 2],
}
impl Host {
    fn project(&self, local: [f64; 2]) -> Vec2 {
        let [a, b, c, d] = self.basis;
        Vec2::new(a * local[0] + c * local[1], b * local[0] + d * local[1])
    }
    fn clamp(&self, axis: usize, step: f64) -> f64 {
        let min = self.origin[axis];
        let max = min + (self.content[axis] - self.viewport[axis]).max(0.);
        let at = self.offset[axis].clamp(min, max);
        (at + step).clamp(min, max) - at
    }
    fn bias(&self) -> Vec2 {
        self.project(self.offset) - Vec2::new(self.bounds.x0, self.bounds.y0)
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Scene {
    viewport: Rect,
    active: Domain,
    direction: [i8; 2],
    loader: bool,
    initial_mount_radius: f64,
    hosts: BTreeMap<Id, Host>,
    safety: f64,
    reverse: f64,
}
impl Scene {
    fn new(viewport: Rect) -> Self {
        let policy = PreparationPolicy::default();
        Self {
            viewport,
            active: None,
            direction: [0, 0],
            loader: false,
            initial_mount_radius: 0.,
            hosts: BTreeMap::new(),
            safety: policy.safety_viewports,
            reverse: policy.reversal_viewports,
        }
    }
    fn bias(&self, domain: Domain) -> Vec2 {
        domain
            .and_then(|id| self.hosts.get(&id))
            .map_or(Vec2::ZERO, Host::bias)
    }
    // A stationary shelf cannot expose another column by scrolling its parent.
    // Keep its actual aperture and the measured sweep, but stop speculating
    // about an independent gesture on the other axis while ranking mounts.
    fn skip_cross_axis_prediction(&self, child: &Host) -> bool {
        if self.loader || child.parent != self.active || child.parent.is_none() {
            return false;
        }
        let axis = match self.direction {
            [0, -1 | 1] => 1,
            [-1 | 1, 0] => 0,
            _ => return false,
        };
        let Some(parent) = self.active.and_then(|id| self.hosts.get(&id)) else {
            return false;
        };
        let aligned = |h: &Host| !h.projective && h.basis[1] == 0. && h.basis[2] == 0.;
        parent.travel[axis] != 0.
            && child.travel == [0., 0.]
            && aligned(parent)
            && aligned(child)
            && child.content[axis] <= child.viewport[axis]
            && child.content[1 - axis] > child.viewport[1 - axis]
    }
    fn chain(&self, mut domain: Domain) -> Option<Vec<&Host>> {
        let mut chain = Vec::new();
        while let Some(id) = domain {
            let host = self.hosts.get(&id)?;
            if chain.len() >= self.hosts.len() {
                return None;
            }
            domain = host.parent;
            chain.push(host);
        }
        chain.reverse();
        Some(chain)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
enum Tier {
    Visible,
    Leading,
    OtherWarm,
    NestedVisible,
    NestedWarm,
    Forward,
    Reverse,
    Remote,
}
impl Tier {
    fn near(self) -> bool {
        self <= Self::NestedWarm
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Runnable,
    #[cfg(test)]
    Waiting(Wake),
    #[cfg(test)]
    Submitted(u64),
    #[cfg(test)]
    Ready,
    #[cfg(test)]
    Retired,
    Failed(Failure),
}
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wake {
    Measurement(u64),
    Settlement(u64),
    Fence(u64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    MissingOwner,
    #[cfg(test)]
    MissingProducer,
}
#[derive(Clone, Debug, PartialEq)]
struct Job {
    age: u32,
    resource: Resource,
    lifetime: u64,
    content: u64,
    owners: Vec<Id>,
    status: Status,
}
#[cfg(test)]
impl Job {
    fn wake(&mut self, lifetime: u64, content: u64, token: Wake) -> bool {
        if (self.lifetime, self.content) != (lifetime, content) {
            return false;
        }
        self.status = match self.status {
            Status::Waiting(t) if t == token => Status::Runnable,
            Status::Submitted(t) if Wake::Fence(t) == token => Status::Ready,
            _ => return false,
        };
        true
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Owner {
    domain: Domain,
    bounds: Option<Rect>,
    epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
struct Choice {
    tier: Tier,
    // Both portions remain in the visible tier, ahead of any warm work.
    minority_visible: bool,
    distance: u64,
    age: u32,
    id: Id,
    host: Domain,
}
pub(super) fn rect(a: [f64; 4]) -> Rect {
    Rect::new(a[0], a[1], a[2], a[3])
}

pub(super) fn measured_host_bounds(
    bounds: Option<[f64; 4]>,
    clip: Option<[f64; 4]>,
    bias: Vec2,
) -> Option<Rect> {
    let raw = bounds.map(rect)?;
    let bounds = clip.map_or(raw, |c| raw.intersect(rect(c))) + bias;
    (bounds.is_finite() && area(bounds)).then_some(bounds)
}

fn area(r: Rect) -> bool {
    r.x1 > r.x0 + 1e-7 && r.y1 > r.y0 + 1e-7
}
// A tall item can fill its whole scroller. A sliver of a scroller exposed by
// its parent is still a sliver. Use full host extents for the denominator.
fn full_aperture_size(viewport: Rect, hosts: &[&Host]) -> [f64; 2] {
    hosts
        .iter()
        .fold([viewport.width(), viewport.height()], |[w, h], host| {
            [w.min(host.bounds.width()), h.min(host.bounds.height())]
        })
}
fn minority_visible(owner: Rect, seen: Rect, aperture: [f64; 2]) -> bool {
    2. * seen.width() * seen.height()
        < owner.width().min(aperture[0]) * owner.height().min(aperture[1])
}
fn distance(a: Rect, b: Rect) -> f64 {
    (a.x0 - b.x1)
        .max(b.x0 - a.x1)
        .max(a.y0 - b.y1)
        .max(b.y0 - a.y1)
        .max(0.)
}
fn px_key(d: f64) -> u64 {
    (d * 64.).round().max(0.) as u64
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Service {
    visible_grants_in_cycle: u8,
    // A negative balance favors the reverse lane. The caller charges actual
    // bounded microseconds to the lane that consumed the resource.
    weights: [u32; 2],
    max_unit: u32,
    balance: i64,
    serial: u64,
    last: BTreeMap<Domain, u64>,
    visible_turn: Option<Domain>,
    direction: Option<(Domain, [i8; 2])>,
}
impl Default for Service {
    fn default() -> Self {
        Self::new([2, 1], 2000)
    }
}
// Only the first visible attachment on this turn is reserved. Waiting or
// index maintenance cannot spend the opportunity on behalf of an edge item.
const VISIBLE_GRANTS_PER_EDGE_TURN: u8 = 8;

impl Service {
    fn new(weights: [u32; 2], max_unit: u32) -> Self {
        assert!(weights.iter().all(|w| *w > 0) && max_unit > 0);
        Self {
            weights,
            max_unit,
            balance: 0,
            serial: 0,
            last: Default::default(),
            visible_turn: None,
            visible_grants_in_cycle: 0,
            direction: None,
        }
    }
    fn observe(&mut self, scene: &Scene) {
        let next = Some((scene.active, scene.direction));
        if self.direction != next {
            self.balance = 0;
            self.direction = next;
        }
    }
    fn far_order(&self) -> [Tier; 2] {
        if self.balance >= 0 {
            [Tier::Forward, Tier::Reverse]
        } else {
            [Tier::Reverse, Tier::Forward]
        }
    }
    fn begin_grant(&mut self) {
        self.visible_turn = None;
    }
    fn serves_oldest_edge(&self) -> bool {
        self.visible_turn.is_none()
            && self.visible_grants_in_cycle == VISIBLE_GRANTS_PER_EDGE_TURN - 1
    }
    fn charge(&mut self, tier: Tier, host: Domain, micros: u32) {
        if tier == Tier::Visible {
            if self.visible_turn.is_none() {
                self.visible_grants_in_cycle =
                    (self.visible_grants_in_cycle + 1) % VISIBLE_GRANTS_PER_EDGE_TURN;
            }
            self.visible_turn = Some(host);
        }
        self.serial += 1;
        self.last.insert(host, self.serial);
        let n = i64::from(micros.max(1));
        let [ahead, behind] = self.weights.map(i64::from);
        let cap = i64::from(self.max_unit.max(micros));
        self.balance = (self.balance
            + match tier {
                Tier::Forward => -behind * n,
                Tier::Reverse => ahead * n,
                _ => 0,
            })
        .clamp(-behind * cap, ahead * cap);
    }
}

type Order = ((u8, bool), u64, u64, u32, Id, Domain);
impl Service {
    fn order(&self, c: Choice) -> Order {
        if c.tier == Tier::Visible {
            // The grant deadline bounds a scroller's turn. On the next grant
            // a tied scroller that has received less recent service goes first.
            let edge_turn = self.serves_oldest_edge();
            let turn = if edge_turn && c.minority_visible {
                // Work IDs follow actual enqueue order. An animated group can
                // keep donating its older group age to newly discovered children.
                u64::from(c.id)
            } else if self.visible_turn == Some(c.host) {
                0
            } else {
                1 + self.last.get(&c.host).copied().unwrap_or(0)
            };
            return (
                (0, c.minority_visible != edge_turn),
                c.distance,
                turn,
                c.age,
                c.id,
                c.host,
            );
        }
        let (rank, last) = match c.tier {
            Tier::Forward | Tier::Reverse => (if c.tier == self.far_order()[0] { 5 } else { 6 }, 0),
            Tier::Remote => (7, *self.last.get(&c.host).unwrap_or(&0)),
            t => (t as u8, 0),
        };
        ((rank, false), last, c.distance, c.age, c.id, c.host)
    }
}

/// Compare the captured eligible frontier with the read-only proposed selector.
#[cfg(any(test, feature = "scroll-selection-shadow"))]
pub fn replay_capture(input: &str) -> Result<serde_json::Value, String> {
    replay::analyze(input)
}
