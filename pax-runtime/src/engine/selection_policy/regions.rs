use super::*;
use crate::engine::surface_preparation::{ObservedExposure, PreparationHost, PreparedHost};
use crate::engine::surface_scheduling::{CoverageRect, HostObservation};
use kurbo::Point;

pub(super) fn coverage(r: Rect) -> CoverageRect {
    CoverageRect {
        left: r.x0,
        top: r.y0,
        right: r.x1,
        bottom: r.y1,
    }
}
fn bounds(r: CoverageRect) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}
#[derive(Clone, Debug)]
pub(super) struct Motion {
    pub tier: Tier,
    pub vector: Vec2,
}
/// Permitted hypothetical local movements. Ancestor depth is immaterial when
/// its scroll does not need to move. Two independent hypotheses are the cold
/// speculation limit; observed simultaneous motion uses the separate exact sweep.
pub(super) fn motions(s: &Scene, h: &Host, lead_viewports: f64) -> Vec<Motion> {
    if lead_viewports > 0. && s.skip_cross_axis_prediction(h) {
        return Vec::new();
    }
    let active = s.active == Some(h.id);
    let moving = active && s.direction != [0, 0];
    let mut out = Vec::new();
    let mut add = |tier, local: [f64; 2]| {
        let v = h.project([h.clamp(0, local[0]), h.clamp(1, local[1])]);
        if v.hypot() > 1e-8 {
            out.push(Motion { tier, vector: v });
        }
    };
    if moving {
        add(
            Tier::Leading,
            [0, 1].map(|i| {
                f64::from(s.direction[i])
                    * ((s.safety * h.viewport[i]).max(h.travel[i].abs())
                        + lead_viewports * h.viewport[i])
            }),
        );
    }
    // At rest, divide the mount lead between the two possible directions.
    // stationary_reach transfers unused room to the other side at a scroll limit.
    let radius = if active && !moving {
        s.safety + lead_viewports / 2.
    } else {
        s.safety
    };
    for i in 0..2 {
        let near = crate::engine::surface_preparation::stationary_reach(
            h.offset[i],
            h.origin[i],
            h.content[i],
            h.viewport[i],
            radius * h.viewport[i],
        );
        for sign in [-1i8, 1] {
            let mut local = [0., 0.];
            let dir = s.direction[i];
            let tier = if moving && sign == dir {
                Tier::Leading
            } else if active {
                Tier::OtherWarm
            } else {
                Tier::NestedVisible
            };
            let side = usize::from(sign > 0);
            local[i] = near[side];
            if moving && sign == -dir && dir != 0 {
                local[i] = f64::from(sign) * local[i].abs().max(s.reverse * h.viewport[i]);
            }
            add(tier, local);
        }
        // Before input, spend spare mounts on a single page movement before
        // predicting a second gesture on a still-hidden nested scroller. Keep
        // exposed children in contention and leave tile residency unchanged.
        if active
            && !moving
            && s.initial_mount_radius > 0.
            && h.parent.is_none()
            && lead_viewports > 0.
        {
            let outer = crate::engine::surface_preparation::stationary_reach(
                h.offset[i],
                h.origin[i],
                h.content[i],
                h.viewport[i],
                radius.max(s.initial_mount_radius) * h.viewport[i],
            );
            for step in outer {
                let mut local = [0.; 2];
                local[i] = step;
                add(Tier::NestedVisible, local);
            }
        }
    }
    if moving {
        let i = if s.direction[0] != 0
            && (s.direction[1] == 0 || h.travel[0].abs() > h.travel[1].abs())
        {
            0
        } else {
            1
        };
        for (tier, sign) in [(Tier::Forward, 1.), (Tier::Reverse, -1.)] {
            let mut local = [0., 0.];
            local[i] = sign * f64::from(s.direction[i]) * h.content[i];
            add(tier, local);
        }
    }
    out
}

const MIN_TWICE_AREA: f64 = 1e-7;

#[derive(Clone, Debug, PartialEq)]
struct Poly(Vec<Point>);
fn cross(o: Point, a: Point, b: Point) -> f64 {
    (a - o).cross(b - o)
}
impl Poly {
    fn rectangle(r: Rect) -> Self {
        if !area(r) {
            return Self(Vec::new());
        }
        Self(vec![
            (r.x0, r.y0).into(),
            (r.x1, r.y0).into(),
            (r.x1, r.y1).into(),
            (r.x0, r.y1).into(),
        ])
    }
    fn bbox(&self) -> Rect {
        let p = self.0[0];
        self.0
            .iter()
            .fold(Rect::from_points(p, p), |r, &p| r.union_pt(p))
    }
    fn valid(&self) -> bool {
        self.0.len() >= 3
            && (1..self.0.len() - 1)
                .map(|i| cross(self.0[0], self.0[i], self.0[i + 1]))
                .sum::<f64>()
                .abs()
                > MIN_TWICE_AREA
    }
    fn shifted(&self, v: Vec2) -> Self {
        Self(self.0.iter().map(|p| *p + v).collect())
    }
    fn swept(&self, v: Vec2) -> Self {
        let mut pts = self.0.clone();
        pts.extend(self.0.iter().map(|p| *p + v));
        pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        pts.dedup();
        let half = |it: Vec<Point>| {
            let mut h = Vec::new();
            for p in it {
                while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], p) <= 1e-9 {
                    h.pop();
                }
                h.push(p);
            }
            h.pop();
            h
        };
        let mut h = half(pts.clone());
        pts.reverse();
        h.extend(half(pts));
        Self(h)
    }
    fn clip(&self, r: Rect) -> Self {
        if !area(r) || self.0.is_empty() || !area(self.bbox().intersect(r)) {
            return Self(Vec::new());
        }
        let mut v = self.0.clone();
        for (axis, side, sign) in [(0, r.x0, 1.), (0, r.x1, -1.), (1, r.y0, 1.), (1, r.y1, -1.)] {
            if v.is_empty() {
                break;
            }
            let coord = |p: Point| ((if axis == 0 { p.x } else { p.y }) - side) * sign;
            let mut out = Vec::new();
            let mut p = *v.last().unwrap();
            let mut u = coord(p);
            for &q in &v {
                let t = coord(q);
                if (u >= 0.) != (t >= 0.) {
                    out.push(p + (q - p) * (u / (u - t)));
                }
                if t >= 0. {
                    out.push(q);
                }
                p = q;
                u = t;
            }
            v = out;
        }
        Self(v)
    }
}

// Clipping, translation and an axis-aligned sweep preserve rectangles. Once a
// projected movement is diagonal, keep its exact hull through subsequent hosts.
#[derive(Clone, Debug)]
enum Region {
    Rect(Rect),
    Polygon(Poly),
}
impl Region {
    fn clipped(&self, clip: Rect) -> Option<Self> {
        if !clip.is_finite() || !area(clip) {
            return None;
        }
        match self {
            Self::Rect(r) => {
                let b = r.intersect(clip);
                // Poly::valid measures twice the area, in addition to the
                // minimum width and height checked by Poly::clip.
                (area(b) && 2. * b.width() * b.height() > MIN_TWICE_AREA).then_some(Self::Rect(b))
            }
            Self::Polygon(p) => {
                let clipped = p.clip(clip);
                clipped.valid().then_some(Self::Polygon(clipped))
            }
        }
    }
    fn swept(&self, v: Vec2) -> Self {
        match self {
            Self::Rect(r) if v.x == 0. || v.y == 0. => Self::Rect(r.union(*r + v)),
            Self::Rect(r) => Self::Polygon(Poly::rectangle(*r).swept(v)),
            Self::Polygon(p) => Self::Polygon(p.swept(v)),
        }
    }
    fn shifted(&self, v: Vec2) -> Self {
        match self {
            Self::Rect(r) => Self::Rect(*r + v),
            Self::Polygon(p) => Self::Polygon(p.shifted(v)),
        }
    }
    fn bbox(&self) -> Rect {
        match self {
            Self::Rect(r) => *r,
            Self::Polygon(p) => p.bbox(),
        }
    }
}
#[derive(Clone, Debug)]
struct Zone {
    tier: Tier,
    steps: u8,
    region: Region,
}
pub(super) struct Plan {
    zones: Vec<Zone>,
    sweep: Option<ObservedExposure>,
    pub bias: Vec2,
    pub origin: Rect,
    pub near: Vec<(Tier, Rect)>,
    visible: Option<Rect>,
    full_aperture: [f64; 2],
    pub far: [Option<Rect>; 2],
}
impl Plan {
    pub fn build(s: &Scene, domain: Domain, lead_viewports: f64) -> Self {
        let bias = s.bias(domain);
        let mut plan = Self {
            zones: Vec::new(),
            sweep: None,
            bias,
            origin: s.viewport + bias,
            near: vec![],
            visible: None,
            full_aperture: [0.; 2],
            far: [None, None],
        };
        let Some(chain) = s.chain(domain) else {
            return plan;
        };
        if !s.viewport.is_finite() || !area(s.viewport) {
            return plan;
        }
        plan.full_aperture = full_aperture_size(s.viewport, &chain);
        let mut zones = vec![Zone {
            tier: Tier::Visible,
            steps: 0,
            region: Region::Rect(s.viewport),
        }];
        for h in &chain {
            let aperture = h.clip.map_or(h.bounds, |clip| h.bounds.intersect(clip));
            let moves = motions(s, h, lead_viewports);
            let mut next = Vec::new();
            for z in zones {
                let Some(region) = z.region.clipped(aperture) else {
                    continue;
                };
                if z.steps < 2 && z.tier.near() {
                    for m in &moves {
                        if z.steps > 0 && !m.tier.near() {
                            continue;
                        }
                        let tier = if z.steps == 0 {
                            m.tier
                        } else {
                            Tier::NestedWarm
                        };
                        // The extended initial lead is for one movement only.
                        // The ordinary near band still admits a second turn.
                        let initial_lead = m.tier == Tier::NestedVisible && s.active == Some(h.id);
                        next.push(Zone {
                            tier,
                            steps: if initial_lead { 2 } else { z.steps + 1 },
                            region: region.swept(m.vector),
                        });
                    }
                }
                next.push(Zone { region, ..z });
            }
            zones = next;
        }
        if chain.iter().any(|h| h.travel != [0., 0.]) {
            let hosts: Vec<_> = chain
                .iter()
                .map(|h| PreparationHost {
                    geometry: HostObservation {
                        id: h.id,
                        parent: h.parent,
                        bounds: coverage(h.bounds),
                        visible: coverage(h.bounds),
                        viewport: h.viewport,
                        offset: h.offset,
                        basis: h.basis,
                        projection: None,
                        active: true,
                    },
                    content: h.content,
                    content_origin: h.origin,
                    intermediate_clip: h.clip.map(coverage),
                })
                .collect();
            let travel: Vec<_> = chain
                .iter()
                .map(|h| [0, 1].map(|i| h.clamp(i, h.travel[i])))
                .collect();
            let sweep = PreparedHost::observed_exposure(
                &hosts.iter().collect::<Vec<_>>(),
                coverage(s.viewport),
                &travel,
            );
            let b = bounds(sweep.bounds) + bias;
            if area(b) {
                plan.near.push((Tier::Leading, b));
                plan.sweep = Some(sweep);
            }
        }
        zones.sort_by_key(|z| z.tier);
        for mut z in zones {
            z.region = z.region.shifted(bias);
            let b = z.region.bbox();
            if z.tier == Tier::Visible {
                plan.origin = b;
                plan.visible = Some(b);
            }
            if z.tier.near() {
                plan.near.push((z.tier, b))
            } else {
                let i = usize::from(z.tier == Tier::Reverse);
                plan.far[i] = Some(plan.far[i].map_or(b, |r| r.union(b)));
            }
            plan.zones.push(z);
        }
        plan
    }
    pub fn priority(&self, host_bounds: Rect) -> (u8, u64) {
        if !host_bounds.is_finite() || !area(host_bounds) {
            return (Tier::Remote as u8, u64::MAX);
        }
        (
            self.tier(host_bounds) as u8,
            px_key(distance(self.origin, host_bounds)),
        )
    }

    pub fn possible(&self, r: Option<Rect>) -> Tier {
        r.and_then(|r| {
            self.near
                .iter()
                .filter(|(_, b)| area(b.intersect(r)))
                .map(|(t, _)| *t)
                .min()
        })
        .unwrap_or(Tier::Forward)
    }
    fn visible_intersection(&self, r: Rect) -> Option<Rect> {
        self.visible.map(|v| v.intersect(r)).filter(|r| area(*r))
    }

    pub(super) fn admission_priority(&self, r: Rect) -> (Tier, bool, u64) {
        if let Some(seen) = self.visible_intersection(r) {
            return (
                Tier::Visible,
                minority_visible(r, seen, self.full_aperture),
                0,
            );
        }
        (
            self.outside_tier(r),
            false,
            px_key(distance(self.origin, r)),
        )
    }

    pub fn tier(&self, r: Rect) -> Tier {
        if self.visible_intersection(r).is_some() {
            Tier::Visible
        } else {
            self.outside_tier(r)
        }
    }

    fn outside_tier(&self, r: Rect) -> Tier {
        let mut tier = self
            .zones
            .iter()
            .find(|z| z.region.clipped(r).is_some())
            .map_or(Tier::Remote, |z| z.tier);
        if tier > Tier::Leading
            && self
                .sweep
                .as_ref()
                .is_some_and(|s| s.intersects(coverage(r - self.bias)))
        {
            tier = Tier::Leading
        }
        tier
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_sweeps_through_nested_clips_match_polygon_intersections() {
        let viewport = rect([0., 0., 100., 80.]);
        let clip = rect([10., -24., 90., 100.]);
        let bias = Vec2::new(0.25, -8.);
        for dy in [-48., 48.] {
            for dx in [-75., 75.] {
                let v = Vec2::new(0., dy);
                let h = Vec2::new(dx, 0.);
                let region = Region::Rect(viewport)
                    .swept(v)
                    .clipped(clip)
                    .unwrap()
                    .swept(h)
                    .shifted(bias);
                let poly = Poly::rectangle(viewport)
                    .swept(v)
                    .clip(clip)
                    .swept(h)
                    .shifted(bias);
                assert!(matches!(region, Region::Rect(_)));
                assert_eq!(region.bbox(), poly.bbox());
                for x in [-40., 10., 60., 90., 120.] {
                    for y in [-32., -16., 0., 72., 96.] {
                        let r = rect([x, y, x + 8., y + 8.]) + bias;
                        assert_eq!(region.clipped(r).is_some(), poly.clip(r).valid());
                    }
                }
            }
        }
    }

    #[test]
    fn rectangle_clipping_keeps_both_tolerances() {
        let viewport = rect([0., 0., 10., 10.]);
        let region = Region::Rect(viewport);
        let poly = Poly::rectangle(viewport);
        for r in [
            rect([10., 0., 12., 1.]),
            rect([0., 0., 1e-7, 10.]),
            rect([0., 0., 1e-4, 1e-4]),
            rect([0., 0., 1e-3, 1e-4]),
            rect([f64::NAN, 0., 2., 2.]),
        ] {
            assert_eq!(region.clipped(r).is_some(), poly.clip(r).valid());
        }
    }

    #[test]
    fn diagonal_then_axis_sweep_keeps_the_missing_corner() {
        let r = rect([0., 0., 10., 10.]);
        let diagonal = Vec2::new(30., 15.);
        let vertical = Vec2::new(0., 5.);
        let region = Region::Rect(r).swept(diagonal).swept(vertical);
        let poly = Poly::rectangle(r).swept(diagonal).swept(vertical);
        assert!(matches!(region, Region::Polygon(_)));
        for probe in [rect([37., 0., 39., 2.]), rect([37., 20., 39., 22.])] {
            assert_eq!(region.clipped(probe).is_some(), poly.clip(probe).valid());
        }
    }
}
