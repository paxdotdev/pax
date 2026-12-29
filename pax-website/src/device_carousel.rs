use crate::{
    reading_area::ReadingArea, showcase_device::ShowcaseDevice, site_theme::ReducedMotion,
    SiteTheme,
};
use pax_kit::*;
use rand::seq::SliceRandom;

const DEVICES: usize = 7;
const SLOT_MS: f64 = 3200. / 0.85;
const MAX_SCROLL_SPEED: f64 = 7.5;
// Take half of native travel, smoothing across sparse momentum samples.
const SCROLL_GAIN: f64 = 0.5;
const SCROLL_RESPONSE_MS: f64 = 65.;
const STAGGER: f64 = 0.28;
// A centered mobile screen hides both neighbors. Enter a fraction of a
// slot before center so the preceding enclosure can descend alongside it.
const MOBILE_LEAD: f64 = 0.27;
// Half the horizontal travel in device_carousel.pax. Only user input
// consumes this space, so the browser can coast freely in either direction.
const SCROLL_CENTER: f64 = 32_768.;

fn spacing(compact: bool) -> f64 {
    if compact {
        0.82
    } else {
        0.50
    }
}

// Measured in slots. Leave the incoming hardware at least one long tick
// offstage to mount. Wider spacing on phones puts both neighbors out of
// view when the middle device is centered.
fn hardware_window(compact: bool) -> f64 {
    if compact {
        0.98
    } else {
        1.49
    }
}

#[pax]
#[derive(PartialEq)]
pub struct DevicePose {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub width: f64,
    pub height: f64,
    pub pitch: f64,
    pub yaw: f64,
    pub roll: f64,
    pub hinge: f64,
    pub visible: bool,
    pub front: bool,
    pub mounted: bool,
}

fn ease(t: f64) -> f64 {
    t * t * (3. - 2. * t)
}

#[derive(Clone, Debug, Default)]
struct Orbit {
    phase: f64,
    delays: [f64; 3],
    stagger_phase: f64,
    previous_x: f64,
    // Signed contribution in multiples of the autoplay rate.
    scroll_speed: f64,
}

impl Orbit {
    fn stagger(&mut self) {
        self.stagger_phase = self.phase;
        self.delays = [0., STAGGER / 2., STAGGER];
        self.delays.shuffle(&mut rand::thread_rng());
    }

    fn arrival(&self, slot: usize, progress: f64) -> f64 {
        // Keep each device's delay even if a swipe crosses the lap seam
        // or moves a different device to the center mid-descent.
        let d = distance(slot, self.stagger_phase);
        let lane = (d + 0.5).ceil().clamp(0., 2.) as usize;
        ease(((progress - self.delays[lane]) / (1. - STAGGER)).clamp(0., 1.))
    }

    fn tick(&mut self, x: f64, stride: f64, dt: f64, playing: bool, still: bool) {
        let travel = (x - self.previous_x) / stride;
        self.previous_x = x;
        let slots = if still {
            // Posters have no clock. A swipe must still reach the next example.
            self.scroll_speed = 0.;
            travel
        } else if dt > 0. {
            // The native pane supplies both drag and momentum. Filter only
            // its contribution, so zero deltas coast smoothly back to idle.
            let base = if playing { 1. } else { 0. };
            let input = travel * SCROLL_GAIN * SLOT_MS / dt;
            let response = -(-dt / SCROLL_RESPONSE_MS).exp_m1();
            let change = (input - self.scroll_speed) * response;
            // Integrate the exponential over the frame, including the tail
            // between samples. Limit both travel and stored speed so a large
            // fling cannot leave a queue of devices to catch up on release.
            let mean = base + input - change * SCROLL_RESPONSE_MS / dt;
            self.scroll_speed = (self.scroll_speed + change)
                .clamp(-MAX_SCROLL_SPEED - base, MAX_SCROLL_SPEED - base);
            if self.scroll_speed.abs() < 1e-6 {
                self.scroll_speed = 0.;
            }
            mean.clamp(-MAX_SCROLL_SPEED, MAX_SCROLL_SPEED) * dt / SLOT_MS
        } else {
            0.
        };
        self.phase = (self.phase + slots).rem_euclid(DEVICES as f64);
    }

    fn step(&mut self, direction: f64) {
        self.phase = (self.phase.round() + direction).rem_euclid(DEVICES as f64);
    }
}

// Signed distance in device slots, independent of the stage width.
fn distance(slot: usize, phase: f64) -> f64 {
    let lap = DEVICES as f64;
    (slot as f64 - phase + lap / 2.).rem_euclid(lap) - lap / 2.
}

#[derive(Clone, Copy)]
struct Device {
    width: f64,
    height: f64,
    deck: bool,
    spin: f64,
    pitch: f64,
    roll: f64,
}

// Show a little of the deck even when the screen faces the viewer squarely.
const OPEN_HINGE_DEG: f64 = 74.;

impl Device {
    const fn new(size: (f64, f64), deck: bool, spin: f64, pitch: f64, roll: f64) -> Self {
        Self {
            width: size.0,
            height: size.1,
            deck,
            spin,
            pitch,
            roll,
        }
    }

    fn pose(self, d: f64, compact: bool, (w, h): (f64, f64), still: bool) -> DevicePose {
        if d.abs() >= hardware_window(compact) || (still && d != 0.) {
            return DevicePose::default();
        }
        self.projected_pose(d, compact, (w, h), still)
    }

    fn projected_pose(self, d: f64, compact: bool, (w, h): (f64, f64), still: bool) -> DevicePose {
        // On phones, leave room for the deck of a folding laptop to swing
        // past the next tablet. Keep the face-on point fixed in stage space.
        let spacing_pct = 100. * spacing(compact);
        let bias_pct = if compact { 4.5 } else { 8. };
        let offset = if still { d } else { d - bias_pct / spacing_pct };
        let turn = ease(((offset.abs() - 0.20) / 0.54).clamp(0., 1.));
        let drift = (offset.abs() - 0.47).max(0.);
        let yaw = self.spin * offset.signum() * (180. * turn + 36. * drift * drift);
        let bank = offset.signum() * (turn * 2.1).sin();
        let front = turn < 0.5;
        let recede = ease(((d.abs() - 0.12) / 0.7).clamp(0., 1.));
        let width = if compact {
            0.76 - 0.40 * recede
        } else {
            0.48 - 0.10 * recede
        };
        let deck = if self.deck {
            self.height * OPEN_HINGE_DEG.to_radians().cos()
        } else {
            0.
        };
        let height = self.height + deck;
        let fit = (w * width / self.width).min(h * (0.79 - 0.19 * recede) / height);
        let open = 1. - ease((turn / 0.57).min(1.));
        // Center the full silhouette (including the deck) between the two mobile text blocks.
        let center_y = if compact { 50. } else { 54. };
        DevicePose {
            width: self.width,
            height: self.height,
            x: 50. + spacing_pct * d,
            y: center_y + 0.18 * self.roll * bank - 50. * deck * fit * open / h,
            zoom: 100. * fit,
            pitch: self.pitch * (turn * 2.7).sin(),
            yaw,
            roll: self.roll * bank,
            hinge: 180. - (180. - OPEN_HINGE_DEG) * open,
            visible: true,
            front,
            // Preload the incoming screen. Pause the outgoing one at the
            // turn, but retire it between the next face and hardware mounts.
            mounted: front || (!still && offset > -0.59 && offset < 0.67),
        }
    }
}

const TABLET: Device = Device::new((1072., 816.), false, 1., -22., 17.);
const PHONE: Device = Device::new((416., 870.), false, -1., 28., -26.);
const NOTEBOOK: Device = Device::new((836., 486.), true, 1., -29., -14.);
const BOARD_TABLET: Device = Device::new((TABLET.width, TABLET.height), false, -1., 22., 19.);
// XPS: a 1152 × 720 desktop (16:10), plus a 20-unit bezel on each edge.
const LAPTOP: Device = Device::new((1192., 760.), true, 1., -24., 16.);
const LINUX: Device = Device::new((1012., 652.), true, -1., -25., 21.);
const ANDROID: Device = Device::new((412., 910.), false, 1., 32., -21.);

#[pax]
#[file("device_carousel.pax")]
pub struct DeviceCarousel {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub suspended: Property<bool>,
    pub active: Property<bool>,
    pub gpu: Property<bool>,
    pub animate: Property<bool>,
    pub playing: Property<bool>,
    pub scroll_x: Property<f64>,
    pub tablet: Property<DevicePose>,
    pub calculator: Property<DevicePose>,
    pub notebook: Property<DevicePose>,
    pub board: Property<DevicePose>,
    pub laptop: Property<DevicePose>,
    pub redo: Property<DevicePose>,
    pub quilt: Property<DevicePose>,
    #[pax(rust)]
    orbit: Orbit,
    // Usable reading fraction and, for the earlier mobile drop, viewport fraction.
    #[pax(rust)]
    coverage: LocalProperty<(f64, Option<f64>)>,
    #[pax(rust)]
    showing: LocalProperty<bool>,
    #[pax(rust)]
    scroll_until: f64,
    #[pax(rust)]
    last: f64,
    #[pax(rust)]
    near: LocalProperty<bool>,
    #[pax(rust)]
    entrance: f64,
}

impl DeviceCarousel {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let web = ctx.platform.is_web();
        let reduced = ctx
            .with_store(|motion: &mut ReducedMotion| motion.0.clone())
            .unwrap_or_else(|_| LocalProperty::new(false));
        let gpu = self.gpu.local();
        let deps = [gpu.untyped(), reduced.untyped()];
        self.animate.replace_with(LocalProperty::computed(
            move || web && gpu.get() && !reduced.get(),
            &deps,
        ));

        let near = self.near.clone();
        let showing = self.showing.clone();
        ctx.watch(&self.coverage, move |_, (reading, mobile)| {
            let active = reading >= if near.get() { 0.50 } else { 0.70 };
            near.set_if_neq(active);
            // On phones the hardware descends before its screen starts playing.
            showing.set_if_neq(mobile.map_or(active, |visible| {
                visible >= if showing.get() { 0.32 } else { 0.45 }
            }));
        });
    }

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        let sample = event.current;
        let area = ReadingArea::from_context(ctx);
        let Some(reading) = area.fraction(sample.bounds.y0, sample.bounds.height()) else {
            return;
        };
        if !sample.is_in_viewport() {
            self.coverage.set_if_neq((0., None));
            self.withdraw();
            return;
        }
        let now = ctx.elapsed_time_millis() as f64;
        if event
            .previous
            .is_none_or(|p| p.bounds.y0 != sample.bounds.y0)
        {
            self.scroll_until = now + crate::site_theme::SCROLL_SETTLE_MS as f64;
        }
        // A fresh entrance starts at the sampling time. Reversing an
        // entrance in flight must keep the original frame interval.
        if !self.showing.get() && self.entrance == 0. {
            self.last = now;
        }
        let mobile = self.compact.get().then(|| {
            let visible = sample.viewport_intersection.map_or(0., |r| r.height());
            let extent = sample.bounds.height().min(ctx.viewport.get().height);
            (visible / extent).clamp(0., 1.)
        });
        self.coverage.set_if_neq((reading, mobile));
    }

    fn withdraw(&mut self) {
        self.active.set_if_neq(false);
        self.playing.set_if_neq(false);
        self.entrance = 0.;
        self.orbit.scroll_speed = 0.;
    }

    pub fn update(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let dt = (now - self.last).clamp(0., 120.);
        self.last = now;
        // Keep observing proximity while the preceding demo owns the frame
        // budget, so resuming doesn't require another scroll event.
        if self.suspended.get() {
            self.withdraw();
            return;
        }
        let still = !self.animate.get();
        let compact = self.compact.get();
        if !self.advance_entrance(dt, still, compact) {
            return;
        }
        let playing = !still
            && self.near.get()
            && self.entrance == 1.
            && (!compact || now >= self.scroll_until);
        let stride = ctx.bounds_self.get().0 * spacing(compact);
        if stride <= 0. {
            return;
        }
        let x = self.scroll_x.get();
        // Replenish the native range only when mounting or at its far
        // edges. Moving the pane and its contents together leaves phase intact.
        if self.active.get() {
            self.orbit.tick(x, stride, dt, playing, still);
        }
        if !self.active.get() || (x - SCROLL_CENTER).abs() > SCROLL_CENTER - 4096. {
            self.scroll_x.set_if_neq(SCROLL_CENTER);
            self.orbit.previous_x = SCROLL_CENTER;
        }
        self.playing.set_if_neq(playing);
        self.present(ctx, compact, still);
    }

    fn advance_entrance(&mut self, dt: f64, still: bool, compact: bool) -> bool {
        let showing = self.showing.get();
        if !showing && self.entrance == 0. {
            return false;
        }
        // Reverse an interrupted transition in place. Only shuffle on a
        // fresh departure from either end, never while a device is moving.
        if !still && ((showing && self.entrance == 0.) || (!showing && self.entrance == 1.)) {
            if compact && showing && self.orbit.phase.fract() == 0. {
                self.orbit.phase -= MOBILE_LEAD;
            }
            self.orbit.stagger();
        }
        self.entrance = if still {
            if showing {
                1.
            } else {
                0.
            }
        } else if showing {
            (self.entrance + dt / 960.).min(1.)
        } else {
            (self.entrance - dt / 580.).max(0.)
        };
        if self.entrance == 0. {
            self.withdraw();
            return false;
        }
        // Devices start one stage above their landing point. During the
        // clipped lead-in, advance the clock without opening video decoders
        // for a stage the reader may already be scrolling past.
        if !still && !self.active.get() && self.entrance < 0.10 {
            return false;
        }
        true
    }

    fn present(&mut self, ctx: &NodeContext, compact: bool, still: bool) {
        let (width, height) = ctx.bounds_self.get();
        let stage = (width, height);
        if width <= 0. || height <= 0. {
            return;
        }
        // On iPhone, let the devices use the frame budget instead of
        // repainting the navigation and source button on every pass.
        if !still && ctx.os.is_iphone() {
            let _ = ctx.with_store(|idle: &mut crate::site_theme::IdleMotion| {
                idle.hold(ctx.elapsed_millis.get());
            });
        }
        let phase = if still {
            self.orbit.phase.round()
        } else {
            self.orbit.phase
        };
        let place = |slot: usize, device: Device| {
            let d = distance(slot, phase);
            let mut pose = device.pose(d, compact, stage, still);
            if pose.visible && self.entrance < 1. {
                pose.y -= 100. * (1. - self.orbit.arrival(slot, self.entrance));
            }
            pose
        };
        self.tablet.set_if_neq(place(0, TABLET));
        self.calculator.set_if_neq(place(1, PHONE));
        self.notebook.set_if_neq(place(2, NOTEBOOK));
        self.board.set_if_neq(place(3, BOARD_TABLET));
        self.laptop.set_if_neq(place(4, LAPTOP));
        self.redo.set_if_neq(place(5, ANDROID));
        self.quilt.set_if_neq(place(6, LINUX));
        self.active.set_if_neq(true);
    }

    pub fn previous(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.orbit.step(-1.);
    }

    pub fn next(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.orbit.step(1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_kit::math::{Generic, Point3, Transform3, Vector3};

    const LINEUP: [Device; DEVICES] = [
        TABLET,
        PHONE,
        NOTEBOOK,
        BOARD_TABLET,
        LAPTOP,
        ANDROID,
        LINUX,
    ];

    #[test]
    fn playback_holds_in_the_band_and_rearms_from_either_edge() {
        use crate::scroll_story::{proximity_at, with_scroll_context};
        with_scroll_context(|ctx, settle| {
            let mut ring = DeviceCarousel::default();
            ring.mount(ctx);
            let area = ReadingArea::from_context(ctx);
            for height in [400., 900.] {
                for from_top in [false, true] {
                    for (fraction, active) in [
                        (0.75, true),
                        (0.50, true),
                        (0.49, false),
                        (0.69, false),
                        (0.70, true),
                        (0.60, true),
                        (0., false),
                    ] {
                        let visible = fraction * area.height().min(height);
                        let top = if from_top {
                            area.top + visible - height
                        } else {
                            area.bottom - visible
                        };
                        ring.visibility(ctx, proximity_at(top, height));
                        settle();
                        assert_eq!(ring.near.get(), active, "{height} {from_top} {fraction}");
                        assert_eq!(ring.showing.get(), active);
                        ring.visibility(ctx, proximity_at(0., 0.));
                        settle();
                        assert_eq!(ring.near.get(), active);
                        assert_eq!(ring.showing.get(), active);
                    }
                }
            }
            ring.compact.local().set(true);
            for (visible, showing, playing) in [
                (180., true, false),
                (128., true, false),
                (127., false, false),
                (340., true, true),
                (200., true, false),
                (0., false, false),
            ] {
                ring.visibility(ctx, proximity_at(840. - visible, 400.));
                settle();
                assert_eq!(ring.showing.get(), showing);
                assert_eq!(ring.near.get(), playing);
            }
        });
    }

    #[test]
    fn fast_swipes_are_time_limited_in_both_directions_without_catch_up() {
        for hz in [30, 60, 120] {
            for stride in [320., 540.] {
                let mut orbit = Orbit::default();
                let dt = 1000. / hz as f64;
                for frame in 1..=hz {
                    orbit.tick(2. * frame as f64 * stride, stride, dt, true, false);
                }
                let cap = MAX_SCROLL_SPEED * 1000. / SLOT_MS;
                assert!((orbit.phase - cap).abs() < 1e-12);
                orbit.tick(0., stride, dt, true, false);
                let reversed = cap - MAX_SCROLL_SPEED * dt / SLOT_MS;
                assert!((orbit.phase - reversed).abs() < 1e-12);
                // Whatever distance the browser covered, the residual
                // impulse can never exceed one time constant at full speed.
                for _ in 0..hz {
                    orbit.tick(0., stride, dt, true, false);
                }
                let idle = reversed + 1000. / SLOT_MS;
                let max_tail = (1. + MAX_SCROLL_SPEED) * SCROLL_RESPONSE_MS / SLOT_MS;
                assert!((orbit.phase - (idle - max_tail)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn reverse_momentum_bridges_sparse_samples_then_eases_through_zero() {
        let mut orbit = Orbit::default();
        let dt = 1000. / 120.;
        for frame in 0..60 {
            let previous = orbit.phase;
            orbit.tick(-30. * (1 + frame / 5) as f64, 400., dt, true, false);
            assert!(distance(0, orbit.phase) > distance(0, previous));
        }
        let mut previous_speed = orbit.scroll_speed + 1.;
        for _ in 0..108 {
            let before = orbit.phase;
            orbit.tick(orbit.previous_x, 400., dt, true, false);
            let speed = (orbit.phase - before) * SLOT_MS / dt;
            assert!(speed > previous_speed && speed < 1.);
            previous_speed = speed;
        }
        assert!(previous_speed > 0.999);
    }

    #[test]
    fn unsaturated_native_travel_is_independent_of_sample_and_render_rate() {
        for hz in [30, 60, 120] {
            for playing in [true, false] {
                let mut orbit = Orbit::default();
                let dt = 1000. / hz as f64;
                // A half-slot over one second, sampled at 30 Hz.
                for frame in 1..=hz {
                    let x = (frame * 30 / hz) as f64 * 6.;
                    orbit.tick(x, 360., dt, playing, false);
                }
                for _ in 0..hz {
                    orbit.tick(180., 360., dt, playing, false);
                }
                let idle = if playing { 2000. / SLOT_MS } else { 0. };
                assert!((orbit.phase - idle - 0.5 * SCROLL_GAIN).abs() < 1e-7);
                let stopped = orbit.phase;
                orbit.tick(240., 360., 0., playing, false);
                assert_eq!(orbit.phase, stopped);
            }
        }
    }

    #[test]
    fn poster_swipes_keep_direct_travel_without_autoplay() {
        let mut orbit = Orbit::default();
        orbit.tick(-300., 400., 16., false, true);
        orbit.tick(-300., 400., 16., false, true);
        assert_eq!(orbit.phase, 6.25);
        orbit.tick(100., 400., 16., false, true);
        assert_eq!(orbit.phase, 0.25);
    }

    #[test]
    fn stagger_separates_neighbors_and_preserves_both_endpoints() {
        let mut orbit = Orbit::default();
        for phase in [0., 1.5, DEVICES as f64 - 0.2] {
            orbit.phase = phase;
            orbit.stagger();
            let center = phase.round() as usize;
            let mut heights = [DEVICES - 1, 0, 1].map(|offset| {
                let slot = (center + offset) % DEVICES;
                assert_eq!(orbit.arrival(slot, 0.), 0.);
                assert_eq!(orbit.arrival(slot, 1.), 1.);
                orbit.arrival(slot, 0.5)
            });
            heights.sort_by(f64::total_cmp);
            assert!(heights[0] < heights[1] && heights[1] < heights[2]);
        }
    }

    #[test]
    fn mobile_descent_shows_two_devices_and_retraces_an_interrupted_entry() {
        let mut ring = DeviceCarousel::default();
        ring.showing.set(true);
        assert!(ring.advance_entrance(480., false, true));
        let heights = |orbit: &Orbit, t| [DEVICES - 1, 0].map(|slot| orbit.arrival(slot, t));
        let midway = heights(&ring.orbit, ring.entrance);
        assert_ne!(midway[0], midway[1]);
        for slot in [DEVICES - 1, 0] {
            let d = distance(slot, ring.orbit.phase);
            let (left, right) = edges(LINEUP[slot], d, (430., 439.), true);
            assert!(left < 100. && right > 0.);
        }
        ring.showing.set(false);
        assert!(ring.advance_entrance(145., false, true));
        ring.showing.set(true);
        assert!(ring.advance_entrance(240., false, true));
        assert_eq!(heights(&ring.orbit, ring.entrance), midway);
        ring.orbit.tick(360., 400., 16., false, false);
        assert_eq!(heights(&ring.orbit, ring.entrance), midway);
        assert!(ring.advance_entrance(480., false, true));
        assert_eq!(ring.entrance, 1.);
        ring.showing.set(false);
        assert!(!ring.advance_entrance(580., false, true));
        assert_eq!(ring.entrance, 0.);
    }

    #[test]
    fn constant_speed_across_the_seam() {
        let mut orbit = Orbit::default();
        for i in 1..=4 * (DEVICES + 1) {
            orbit.tick(0., 400., SLOT_MS / 4., true, false);
            assert_eq!(orbit.phase, (i % (4 * DEVICES)) as f64 / 4.);
        }
    }

    #[test]
    fn static_ring_can_visit_every_device_in_either_direction() {
        let mut orbit = Orbit::default();
        for slot in 1..=DEVICES {
            orbit.step(1.);
            assert_eq!(distance(slot % DEVICES, orbit.phase), 0.);
        }
        orbit.step(-1.);
        assert_eq!(distance(DEVICES - 1, orbit.phase), 0.);
    }

    // Project the full enclosures, including the deck as it swings away
    // from the display. Testing just the video rect misses this collision.
    fn edges(device: Device, d: f64, stage: (f64, f64), compact: bool) -> (f64, f64) {
        // Measure the unclipped pose: checking a culled zero-size body
        // would prove neither clearance nor the offstage warm-up interval.
        let p = device.projected_pose(d, compact, stage, false);
        let body = Transform3::<Generic>::rotate_z(p.roll.to_radians())
            * Transform3::<Generic>::rotate_y(p.yaw.to_radians())
            * Transform3::<Generic>::rotate_x(p.pitch.to_radians());
        let (mut left, mut right) = (p.x, p.x);
        let mut measure = |transform: Transform3<Generic>, ys: [f64; 2], depth: f64| {
            for x in [-p.width / 2., p.width / 2.] {
                for y in ys {
                    for z in [-depth, depth] {
                        let point = transform.project_point(Point3::new(x, y, z)).unwrap();
                        let edge = p.x + point.x * p.zoom / stage.0;
                        left = left.min(edge);
                        right = right.max(edge);
                    }
                }
            }
        };
        // Include the phone's raised lenses as well as the enclosure.
        measure(body, [-p.height / 2., p.height / 2.], 50.);
        if device.deck {
            let deck = body
                * Transform3::<Generic>::translate(Vector3::new(0., p.height / 2., 20.))
                * Transform3::<Generic>::rotate_x(p.hinge.to_radians());
            measure(deck, [0., p.height], 11.);
        }
        (left, right)
    }

    #[test]
    fn mobile_devices_clear_each_other_through_every_handoff() {
        for stage in [(390., 398.), (759., 500.)] {
            for (slot, device) in LINEUP.iter().enumerate() {
                let next = LINEUP[(slot + 1) % DEVICES];
                for tick in 0..=100 {
                    let d = tick as f64 / 100.;
                    let (_, right) = edges(*device, -d, stage, true);
                    let (left, _) = edges(next, 1. - d, stage, true);
                    assert!(
                        left > right,
                        "{stage:?}, slot {slot}, tick {tick}: {right} >= {left}"
                    );
                }
            }
        }
    }

    #[test]
    fn hardware_mounts_before_any_edge_reaches_the_stage() {
        // Maximum stage height/width in each layout. Shorter stages can
        // only reduce the scale of these closed devices.
        for (compact, stage) in [(true, (390., 398.)), (false, (900., 744.))] {
            let buffer = 160. / SLOT_MS;
            let limit = hardware_window(compact);
            for device in LINEUP {
                for sign in [-1., 1.] {
                    for step in 0..=1000 {
                        let d = sign * (limit - buffer + step as f64 * 0.001);
                        let (left, right) = edges(device, d, stage, compact);
                        assert!(right < 0. || left > 100., "{compact} {d}: {left}..{right}");
                    }
                }
            }
        }
    }

    #[test]
    fn outgoing_player_retires_after_the_next_screen_turns_forward() {
        for (compact, stage, d) in [(true, (390., 398.), -0.50), (false, (1440., 684.), -0.40)] {
            let outgoing = TABLET.pose(d, compact, stage, false);
            let incoming = PHONE.pose(d + 1., compact, stage, false);
            assert!(outgoing.mounted && !outgoing.front);
            assert!(incoming.mounted && incoming.front);
            assert!(!TABLET.pose(d - 0.06, compact, stage, false).mounted);
            for slot in [-1., 0., 1.] {
                let poster = TABLET.pose(slot, compact, stage, true);
                assert_eq!(poster.mounted, slot == 0.);
            }
        }
    }

    #[test]
    fn handoff_stays_within_two_players_and_one_front_screen() {
        for (compact, stage) in [(true, (390., 398.)), (false, (1440., 684.))] {
            for tick in 0..=100 * DEVICES {
                let at = tick as f64 / 100.;
                let mut screens = 0;
                let mut players = 0;
                let mut bodies = 0;
                for (slot, device) in LINEUP.iter().enumerate() {
                    let d = distance(slot, at);
                    let p = device.pose(d, compact, stage, false);
                    if !p.visible {
                        continue;
                    }
                    bodies += 1;
                    screens += usize::from(p.front);
                    players += usize::from(p.mounted);
                    let spacing = if compact { 82. } else { 50. };
                    assert_eq!(p.x, 50. + spacing * d);
                    if p.front {
                        assert!(p.mounted && p.yaw.abs() < 90.);
                    }
                    if d == 0. {
                        assert!(p.front);
                        assert_eq!((p.pitch, p.yaw, p.roll), (0., 0., 0.));
                        assert_eq!(p.hinge, OPEN_HINGE_DEG);
                        assert!(p.width * p.zoom < 100. * stage.0);
                    }
                    if d.abs() == 1. {
                        assert!(!p.mounted && !p.front);
                        assert_eq!(p.hinge, 180.);
                    }
                }
                assert!(screens <= 1 && (1..=2).contains(&players));
                let max_bodies = if compact { 2 } else { 3 };
                assert!((max_bodies - 1..=max_bodies).contains(&bodies));
            }
        }
    }

    #[test]
    fn only_the_standalone_route_mounts_paxflix() {
        let ring = include_str!("device_carousel.pax");
        assert!(!ring.contains("<Paxflix "));
        assert!(ring.contains("route=\"/paxflix/\""));
        let demo = include_str!("paxflix_page.pax");
        assert!(demo.contains("<Paxflix "));
        assert!(!demo.contains("shelf_limit"));
        assert!(demo.contains("window_cards={@target.web && @target.iphone}"));
    }
}
