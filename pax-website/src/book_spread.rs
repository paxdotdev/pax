use pax_kit::*;
use std::{cell::RefCell, collections::VecDeque};

#[pax]
#[file("book_spread.pax")]
#[has_helpers]
pub struct BookSpread {
    pub scroll_y: Property<f64>,
    pub animate: Property<bool>,
    pub light_mode: Property<bool>,
    pub pose: Property<BookPose>,
    pub page: Property<BookPageSize>,
}

#[pax]
#[file("book_leaf.pax")]
pub struct BookLeaf {
    pub left: Property<bool>,
    pub show_print: Property<bool>,
    pub page: Property<BookPageSize>,
    pub show_paper: Property<bool>,
    pub light_mode: Property<bool>,
}

#[pax]
#[file("../examples/fixtures/circuit-board/src/circuit_logo.pax")]
pub struct BookCoverLogo {
    pub fill: Property<Vec<Fill>>,
}

#[pax]
#[file("book_stamp.pax")]
pub struct BookStamp {}

#[pax]
#[derive(PartialEq)]
pub struct BookPageSize {
    pub page_width: f64,
    pub page_height: f64,
    pub pane_width: f64,
    pub pane_height: f64,
    pub portrait: bool,
    pub stock_depth: f64,
}

#[pax]
#[derive(PartialEq)]
pub struct BookPose {
    pub center_y: f64,
    pub lift_z: f64,
    pub offset_x: f64,
    pub scale: f64,
    pub roll: f64,
    pub pitch: f64,
    pub yaw: f64,
    pub fold: f64,
    pub hinge: f64,
    pub spine_width: f64,
    pub spine_z: f64,
    pub show_cube: bool,
    pub show_source: bool,
}

const STOCK: f64 = 32.;
const BOARD: f64 = 4.;
const HALF_GUTTER: f64 = 5.;

const SCROLL_EASE_MS: u64 = 90;
const FULL_TURN_MS: u64 = 400;
const MAX_TURN_STEP_MS: u64 = 50;

struct ScrollPlayhead {
    sampled_at: Option<u64>,
    target: f64,
    // Each observed change finishes its own ease, even when newer input reverses direction.
    changes: VecDeque<(u64, f64)>,
}

impl ScrollPlayhead {
    fn new(target: f64) -> Self {
        Self {
            sampled_at: None,
            target,
            changes: VecDeque::new(),
        }
    }

    fn is_settled_at(&self, requested: f64) -> bool {
        self.target == requested && self.changes.is_empty()
    }

    fn sample(&mut self, now: u64, requested: f64) -> f64 {
        // Start on input and discard excess elapsed time after a missed frame,
        // so an idle clock or a stall cannot spend the whole turn in one tick.
        let elapsed = now.saturating_sub(self.sampled_at.unwrap_or(now));
        let step = elapsed.min(MAX_TURN_STEP_MS) as f64 / FULL_TURN_MS as f64;
        let target = requested.clamp(self.target - step, self.target + step);
        let position = self.blend(now, target);
        self.sampled_at = (!self.is_settled_at(requested)).then_some(now);
        position
    }

    fn blend(&mut self, now: u64, target: f64) -> f64 {
        while self
            .changes
            .front()
            .is_some_and(|&(at, _)| now - at >= SCROLL_EASE_MS)
        {
            self.changes.pop_front();
        }
        let delta = target - self.target;
        if delta != 0. {
            if let Some((_, change)) = self.changes.back_mut().filter(|(at, _)| *at == now) {
                *change += delta;
            } else {
                self.changes.push_back((now, delta));
            }
            self.target = target;
        }
        self.changes
            .iter()
            .fold(target, |position, &(at, delta)| {
                let t = (now - at) as f64 / SCROLL_EASE_MS as f64;
                // Uneased fraction. Both endpoint slopes are zero, and its integral
                // of 1/3 preserves OutQuad's mean delay under constant-speed input.
                position - delta * (1. - t).powi(4) * (1. + 4. * t)
            })
            .clamp(0., 1.)
    }
}

struct SpreadSize {
    page_width: f64,
    page_height: f64,
    reading_height: f64,
    available_width: f64,
    viewport_height: f64,
    portrait: bool,
}

impl SpreadSize {
    fn new(width: f64, height: f64) -> Self {
        let portrait = width < 900. && width < height;
        let available_width = width.max(1.);
        let (page_width, page_height) = if portrait {
            ((height * 0.39).min(440.), available_width)
        } else {
            (
                (available_width * 0.5 - HALF_GUTTER).max(1.),
                (height * 0.74).min(width * 0.52),
            )
        };
        let reading_height = if portrait {
            2. * (page_width + HALF_GUTTER)
        } else {
            page_height
        };
        Self {
            page_width,
            page_height,
            reading_height,
            available_width,
            viewport_height: height,
            portrait,
        }
    }

    fn shelf_scale(&self) -> f64 {
        // The spine's long axis is the height of the upright page.
        let width = if self.available_width < 900. {
            self.available_width - 48.
        } else {
            self.available_width * 0.88
        };
        width.max(1.) / self.page_height.max(1.)
    }

    fn title_ink_offset(width: f64) -> f64 {
        // Manrope's first visible capitals start about 0.31 em below the title box.
        let title_size = if width < 760. { 34. } else { 48. };
        0.31 * title_size
    }

    fn shelf_clearance(width: f64) -> f64 {
        let inset = if width < 900. { 16. } else { 24. };
        inset + Self::title_ink_offset(width)
    }

    fn shelf_center(&self) -> f64 {
        (STOCK + BOARD) * self.shelf_scale() + Self::shelf_clearance(self.available_width)
    }

    fn shelf_height(&self) -> f64 {
        2. * self.shelf_center() - Self::title_ink_offset(self.available_width)
    }

    fn pane_size(&self) -> (f64, f64) {
        let inset = (self.page_width - 24., self.page_height - 26.);
        if self.portrait {
            (inset.1, inset.0)
        } else {
            inset
        }
    }
}

#[helpers]
impl BookSpread {
    pub fn reading_width(width: f64, height: f64) -> f64 {
        SpreadSize::new(width, height).pane_size().0
    }

    pub fn reading_height(width: f64, height: f64) -> f64 {
        SpreadSize::new(width, height).reading_height
    }

    pub fn backdrop_z(width: f64, height: f64) -> f64 {
        let size = SpreadSize::new(width, height);
        // Keep the copy behind the furthest fore-edge, including the pitch of the boards.
        -(size.page_width + STOCK + BOARD + size.page_height / 2. * 15_f64.to_radians().sin())
    }

    pub fn shelf_height(width: f64, height: f64) -> f64 {
        SpreadSize::new(width, height).shelf_height()
    }

    pub fn edge_rulings(vertical: bool) -> Vec<PathElement> {
        // All sixteen ink lines on an edge move together and share one stroke.
        let mut lines = Vec::with_capacity(16 * 3);
        for i in 0..16 {
            let at = Size::Pixels((2. * i as f64 + 0.35).into());
            let point = |percent: f64| {
                let along = Size::Percent(percent.into());
                if vertical {
                    PathElement::Point(at, along)
                } else {
                    PathElement::Point(along, at)
                }
            };
            lines.extend([point(0.), PathElement::Line, point(100.)]);
        }
        lines
    }
}

impl BookSpread {
    pub(crate) fn reading_margin(width: f64) -> f64 {
        (2. * SpreadSize::shelf_clearance(width)).round()
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let node = NodeInterface::from(ctx.expanded_node.upgrade().unwrap());
        let geometry = node.transform_and_bounds();
        let viewport = ctx.viewport.clone();
        let scroll = self.scroll_y.local();
        let animate = self.animate.local();
        let deps = [
            geometry.untyped(),
            viewport.untyped(),
            scroll.untyped(),
            animate.untyped(),
        ];
        let target = LocalProperty::computed_with_cutoff(
            move || {
                if !animate.get() {
                    return 1.;
                }
                let stage = geometry.get();
                let height = viewport.get().height;
                let size = SpreadSize::new(stage.bounds.0, height);
                let top = stage.corners()[0].y;
                let start = top + size.shelf_center() - 0.84 * height;
                let finish = top + stage.bounds.1 - size.reading_height / 2. - 0.96 * height;
                ((scroll.get() - start) / (finish - start).max(1.)).clamp(0., 1.)
            },
            &deps,
            PartialEq::eq,
        );
        let animate = self.animate.local();
        let clock = ctx.elapsed_millis.clone();
        let smoother = RefCell::new(ScrollPlayhead::new(target.get()));
        let playhead = LocalProperty::computed_with_optional_inputs_and_cutoff(
            &[target.untyped(), animate.untyped()],
            [clock.untyped()],
            move |[follow_clock]| {
                let next = target.get();
                let mut smoother = smoother.borrow_mut();
                if !animate.get() {
                    follow_clock(false);
                    *smoother = ScrollPlayhead::new(1.);
                    return 1.;
                }
                if smoother.is_settled_at(next) {
                    follow_clock(false);
                    return next;
                }
                follow_clock(true);
                let position = smoother.sample(clock.get(), next);
                if smoother.is_settled_at(next) {
                    follow_clock(false);
                }
                position
            },
            PartialEq::eq,
            "book scroll playhead",
        );

        let bounds = ctx.bounds_self.clone();
        let viewport = ctx.viewport.clone();
        let page_bounds = bounds.clone();
        let page_viewport = viewport.clone();
        self.page.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let size = SpreadSize::new(page_bounds.get().0, page_viewport.get().height);
                let (pane_width, pane_height) = size.pane_size();
                BookPageSize {
                    page_width: size.page_width,
                    page_height: size.page_height,
                    pane_width,
                    pane_height,
                    portrait: size.portrait,
                    stock_depth: STOCK,
                }
            },
            &[bounds.untyped(), viewport.untyped()],
            PartialEq::eq,
        ));
        let deps = [bounds.untyped(), viewport.untyped(), playhead.untyped()];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let (width, height) = bounds.get();
                let size = SpreadSize::new(width, viewport.get().height);
                let reading_y = height - size.reading_height / 2.;
                BookPose::sample(playhead.get(), &size, size.shelf_center(), reading_y)
            },
            &deps,
            PartialEq::eq,
        ));
    }
}

impl BookPose {
    fn sample(progress: f64, size: &SpreadSize, shelf_y: f64, reading_y: f64) -> Self {
        let ease = |value: f64| {
            let t = value.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let draw = ease(progress / 0.46);
        let open_start = if size.portrait { 0.46 } else { 0.37 };
        let open = ease((progress - open_start) / (1. - open_start));
        let yaw = (180. - 114. * draw) * (1. - open);
        let fold = 90. * (1. - open);
        let wrist = 4. * draw * (1. - draw);
        let (roll, pitch) = if size.portrait {
            (90. - 12. * wrist, -10. * wrist)
        } else {
            (
                90. * (1. - ease((progress - 0.10) / 0.55)),
                -15. * draw * (1. - open),
            )
        };
        let travel = ease(progress);
        let lift = size.page_width * 0.30 * draw * (1. - open);
        let shelf_scale = size.shelf_scale();
        let camera_scale = shelf_scale + (1. - shelf_scale) * draw + 0.09 * draw * (1. - open);
        let (s, c) = fold.to_radians().sin_cos();
        let hinge = HALF_GUTTER * c;
        // Join the back face of the spine to the outside hinge corners of both covers.
        let binding_depth = STOCK + BOARD;
        let spine_width = 2. * (hinge + binding_depth * s);
        let spine_z = -binding_depth * c + BOARD / 2.;
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let (sr, cr) = roll.to_radians().sin_cos();
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        // Center the projected silhouette of the boards, paper blocks and binding.
        let mut edge = |x: f64, z: f64, height: f64| {
            let mid_x = cr * x + sr * sp * z;
            let mid_y = sr * x - cr * sp * z;
            let half_x = (sr * cp * height / 2.).abs();
            let half_y = (cr * cp * height / 2.).abs();
            min_x = min_x.min(mid_x - half_x);
            max_x = max_x.max(mid_x + half_x);
            min_y = min_y.min(mid_y - half_y);
            max_y = max_y.max(mid_y + half_y);
        };
        for x in [-spine_width / 2., spine_width / 2.] {
            for z in [spine_z - BOARD / 2., spine_z + BOARD / 2.] {
                edge(x * cy + z * sy, -x * sy + z * cy, size.page_height);
            }
        }
        for side in [-1., 1.] {
            let (sin, cos) = (yaw - side * fold).to_radians().sin_cos();
            for (length, height, front, back) in [
                (size.page_width, size.page_height, -STOCK, -(STOCK + BOARD)),
                (size.page_width - 4., size.page_height - 8., 0., -STOCK),
            ] {
                for x in [0., side * length] {
                    for z in [front, back] {
                        edge(
                            side * hinge * cy + x * cos + z * sin,
                            -side * hinge * sy - x * sin + z * cos,
                            height,
                        );
                    }
                }
            }
        }
        let scale = (size.available_width / (max_x - min_x))
            .min(
                ((0.72 + 0.14 * open) * size.viewport_height)
                    .max(size.reading_height)
                    .max(size.shelf_height())
                    / (max_y - min_y),
            )
            .min(camera_scale);
        // Pivot down from the shelf before carrying the whole book over the copy.
        // Keep the emerging cover inside the section when its projected height grows.
        let shelf_top = shelf_y - (STOCK + BOARD) * shelf_scale;
        let center = shelf_y + (reading_y - shelf_y) * travel;
        let top = (center - scale * (max_y - min_y) / 2.).max(shelf_top);
        Self {
            center_y: top - scale * min_y,
            lift_z: lift,
            offset_x: -scale * (min_x + max_x) * 0.5,
            scale,
            roll,
            pitch,
            yaw,
            fold,
            hinge,
            spine_width,
            spine_z,
            // Once the leaves separate, the nearer cover occludes the print on
            // the other leaf. Clip only closed or back-facing page interiors.
            show_cube: fold < 90. && yaw + fold < 90.,
            show_source: fold < 90. && (yaw - fold).abs() < 90.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_kit::math::{Generic, Point3, Transform3, Vector3};

    #[test]
    fn scroll_reversal_preserves_position_and_velocity_then_settles() {
        let mut playhead = ScrollPlayhead::new(0.2);
        assert!((playhead.blend(0, 0.8) - 0.2).abs() < 1e-14);
        let before = playhead.blend(29, 0.8);
        let turn = playhead.blend(30, 0.8);
        assert!((playhead.blend(30, 0.1) - turn).abs() < 1e-14);
        let after = playhead.blend(31, 0.1);
        let incoming = turn - before;
        let outgoing = after - turn;
        assert!(incoming > 0.01 && (incoming - outgoing).abs() < 0.0015);
        assert!(playhead.blend(70, 0.1) < turn);
        assert_eq!(playhead.blend(120, 0.1), 0.1);
        assert!(playhead.changes.is_empty());
    }

    #[test]
    fn scroll_filter_is_bounded_and_independent_of_tick_spacing() {
        let mut dense = ScrollPlayhead::new(0.);
        let mut sparse = ScrollPlayhead::new(0.);
        let mut previous_time = 0;
        let mut previous_target = 0.;
        for (now, target) in [
            (0, 1.),
            (17, 0.),
            (17, 0.75),
            (43, 1.),
            (110, 0.),
            (540, 0.),
        ] {
            for t in previous_time..now {
                assert!((0.0..=1.0).contains(&dense.blend(t, previous_target)));
            }
            assert_eq!(dense.blend(now, target), sparse.blend(now, target));
            previous_time = now;
            previous_target = target;
        }
        assert_eq!(sparse.blend(541, 0.), 0.);
        assert!(sparse.changes.is_empty());
    }

    #[test]
    fn fast_scroll_gives_a_full_turn_at_least_four_hundred_ms_in_either_direction() {
        for (start, end) in [(0., 1.), (1., 0.)] {
            let mut playhead = ScrollPlayhead::new(start);
            for now in (0..400).step_by(10) {
                let position = playhead.sample(now, end);
                assert!((position - start).abs() <= now as f64 / 400. + 1e-12);
                assert_ne!(position, end);
            }
            assert_ne!(playhead.sample(400, end), end);
            assert_eq!(playhead.sample(490, end), end);
            assert!(playhead.is_settled_at(end));
        }
    }

    #[test]
    fn a_stall_and_reversal_follow_the_latest_input_without_replaying_the_fling() {
        let mut playhead = ScrollPlayhead::new(0.);
        assert_eq!(playhead.sample(1000, 1.), 0.);
        playhead.sample(2000, 1.);
        assert_eq!(playhead.target, 0.125);
        playhead.sample(2010, 0.);
        assert!(playhead.target < 0.125);
        for t in (2020..=2200).step_by(10) {
            assert!(playhead.sample(t, 0.) <= 0.125);
        }
        assert!(playhead.is_settled_at(0.));
        assert_eq!(playhead.sample(3000, 1.), 0.);
        assert_eq!(playhead.target, 0.);
    }

    #[test]
    fn the_projected_binding_and_leaves_stay_centered_and_fit_during_the_turn() {
        for (width, height) in [
            (1440., 900.),
            (2560., 1080.),
            (844., 390.),
            (390., 844.),
            (360., 640.),
        ] {
            let size = SpreadSize::new(width, height);
            let copy_z = BookSpread::backdrop_z(width, height);
            let shelf_y = size.shelf_center();
            for step in 0..=100 {
                let pose = BookPose::sample(step as f64 / 100., &size, shelf_y, 800.);
                let root = Transform3::<Generic>::translate(Vector3::new(
                    pose.offset_x,
                    pose.center_y,
                    pose.lift_z,
                )) * Transform3::<Generic>::scale(Vector3::new(
                    pose.scale, pose.scale, 1.,
                )) * Transform3::<Generic>::rotate_z(pose.roll.to_radians())
                    * Transform3::<Generic>::rotate_x(pose.pitch.to_radians())
                    * Transform3::<Generic>::rotate_y(pose.yaw.to_radians());
                let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
                let mut measure =
                    |transform: Transform3<Generic>, xs: [f64; 2], height: f64, zs: [f64; 2]| {
                        for x in xs {
                            for y in [-height / 2., height / 2.] {
                                for z in zs {
                                    let p = transform.project_point(Point3::new(x, y, z)).unwrap();
                                    assert!(p.y > 0., "{width}×{height}, step {step}");
                                    assert!(p.z > copy_z, "{width}×{height}, step {step}");
                                    left = left.min(p.x);
                                    right = right.max(p.x);
                                    top = top.min(p.y);
                                    bottom = bottom.max(p.y);
                                }
                            }
                        }
                    };
                measure(
                    root,
                    [-pose.spine_width / 2., pose.spine_width / 2.],
                    size.page_height,
                    [pose.spine_z - BOARD / 2., pose.spine_z + BOARD / 2.],
                );
                for side in [-1., 1.] {
                    let hinge = root
                        * Transform3::<Generic>::translate(Vector3::new(side * pose.hinge, 0., 0.))
                        * Transform3::<Generic>::rotate_y(-side * pose.fold.to_radians());
                    let origin = hinge.project_point(Point3::new(0., 0., 0.)).unwrap();
                    let normal_tip = hinge.project_point(Point3::new(0., 0., 1.)).unwrap();
                    let print_visible = if side < 0. {
                        pose.show_cube
                    } else {
                        pose.show_source
                    };
                    assert_eq!(print_visible, pose.fold < 90. && normal_tip.z > origin.z);
                    let cover_corner = hinge
                        .project_point(Point3::new(0., 0., -(STOCK + BOARD)))
                        .unwrap();
                    let spine_corner = root
                        .project_point(Point3::new(
                            side * pose.spine_width / 2.,
                            0.,
                            pose.spine_z - BOARD / 2.,
                        ))
                        .unwrap();
                    assert!((cover_corner.x - spine_corner.x).abs() < 1e-8);
                    assert!((cover_corner.y - spine_corner.y).abs() < 1e-8);
                    assert!((cover_corner.z - spine_corner.z).abs() < 1e-8);
                    measure(
                        hinge,
                        [0., side * size.page_width],
                        size.page_height,
                        [-(STOCK + BOARD), -STOCK],
                    );
                    measure(
                        hinge,
                        [0., side * (size.page_width - 4.)],
                        size.page_height - 8.,
                        [-STOCK, 0.],
                    );
                }
                assert!((left + right).abs() < 1e-8, "{width}×{height}, step {step}");
                assert!(right - left <= size.available_width + 1e-8);
                if step == 0 {
                    let content_width = if width < 900. {
                        width - 48.
                    } else {
                        width * 0.88
                    };
                    assert!((right - left - content_width).abs() < 1e-8);
                    assert_eq!(pose.lift_z, 0.);
                    assert!(((top + bottom) / 2. - shelf_y).abs() < 1e-8);
                    assert_eq!((pose.roll, pose.yaw), (90., 180.));
                } else if step == 100 {
                    assert!((right - left - width).abs() < 1e-8);
                    assert!(((top + bottom) / 2. - 800.).abs() < 1e-8);
                    assert_eq!(pose.fold, 0.);
                    assert_eq!(pose.lift_z, 0.);
                } else {
                    assert!(pose.lift_z > 0.);
                }
                if size.portrait && (pose.show_cube || pose.show_source) {
                    assert_eq!(pose.roll, 90.);
                    assert_eq!(pose.pitch, 0.);
                }
            }
        }
    }
}
