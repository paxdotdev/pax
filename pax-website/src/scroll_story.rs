use pax_kit::LocalProperty;
use std::{cell::RefCell, collections::VecDeque};

/// Stable chapter geometry and local clocks. Animated children never feed back
/// into these extents; changing scroll direction simply samples an earlier pose.
pub struct OpeningStory {
    pub hero_span: f64,
    pub authoring_span: f64,
    pub runtime_span: f64,
    pub gallery_offset: f64,
}

impl OpeningStory {
    pub fn sample(
        scroll: f64,
        viewport: (f64, f64),
        hero: f64,
        authoring: f64,
        runtime: f64,
    ) -> Self {
        let height = viewport.1.max(1.0);
        // Reserve space before staged mounting, then start the runtime section
        // at the measured bottom edge of the language section.
        let hero_span = height.max(if hero > 0.0 { hero } else { 580.0 });
        let editorial_floor = if viewport.0 < 900. && viewport.0 < height {
            1.5 * height
        } else {
            height
        };
        let authoring_span = if authoring > 0.0 {
            authoring
        } else {
            editorial_floor.max(640.0)
        };
        let runtime_span = if runtime > 0.0 {
            runtime.max(400.0)
        } else {
            crate::runtime_section::pending_section_height(viewport.0, height)
        };
        let scroll = scroll.max(0.0);
        Self {
            hero_span,
            authoring_span,
            runtime_span,
            // Keep travelling past the title until the watercolor clears the rail.
            gallery_offset: scroll - (hero_span + authoring_span + runtime_span),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(crate) struct ScrollTarget {
    pub progress: f64,
    pub visible: bool,
}

impl pax_kit::Interpolatable for ScrollTarget {}

// Follow the clock only while catching up, so a settled page stays idle.
pub(crate) fn follow_scroll(
    clock: LocalProperty<u64>,
    target: LocalProperty<ScrollTarget>,
    animate: LocalProperty<bool>,
    name: &str,
) -> LocalProperty<f64> {
    let smoother = RefCell::new(ScrollPlayhead::new(target.get().progress));
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        &[target.untyped(), animate.untyped()],
        [clock.untyped()],
        move |[follow_clock]| {
            let target = target.get();
            let animate = animate.get();
            let next = if animate { target.progress } else { 1. };
            let mut smoother = smoother.borrow_mut();
            // Once a sheet has passed entirely out of sight, settle it in
            // one step. A reversal then starts from its correct endpoint.
            if !animate || !target.visible {
                follow_clock(false);
                *smoother = ScrollPlayhead::new(next);
                return next;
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
        name,
    )
}

const SCROLL_EASE_MS: u64 = 90;
pub(crate) const FULL_TRAVEL_MS: u64 = 600;
const MAX_STEP_MS: u64 = 50;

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
        // so an idle clock or a stall cannot spend the whole animation in one tick.
        let elapsed = now.saturating_sub(self.sampled_at.unwrap_or(now));
        let step = elapsed.min(MAX_STEP_MS) as f64 / FULL_TRAVEL_MS as f64;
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

// Use a real mount and drain effects explicitly so these tests can distinguish
// registration, the first measured frame and subsequent scroll samples.
#[cfg(test)]
pub(crate) fn with_scroll_context(test: impl FnOnce(&pax_kit::NodeContext, &dyn Fn())) {
    use pax_kit::{
        pax_runtime::{
            CommonPropertiesInit, ComponentInstance, InstanceNode, InstantiationArgs, PaxEngine,
            PropertiesInit, PropertiesScopeInit,
        },
        pax_value::PaxAny,
        Functions, PaxValue, Platform, OS,
    };
    use std::rc::Rc;

    Functions::register_all_functions();
    let mut engine = PaxEngine::new_empty(
        (1280., 840.),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let _graph = engine.runtime_context.property_graph.enter();
    let root = engine.mount_root_component(ComponentInstance::instantiate(InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Default,
        prototypical_properties: PropertiesInit::Factory(Box::new(|_, node| {
            node.is_none()
                .then(|| Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::default()))))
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
        properties_scope: PropertiesScopeInit::None,
    }));
    let ctx = root.get_node_context(&engine.runtime_context);
    test(&ctx, &|| engine.runtime_context.drain_node_effects());
    engine.unmount();
}

#[cfg(test)]
pub(crate) fn proximity_at(
    top: f64,
    height: f64,
) -> pax_kit::Event<pax_kit::ViewportProximityChange> {
    use pax_kit::{Event, ViewportProximityChange, ViewportProximitySnapshot};
    let bounds = kurbo::Rect::new(0., top, 1280., top + height);
    let intersection = bounds.intersect(kurbo::Rect::new(0., 0., 1280., 840.));
    Event::new(ViewportProximityChange {
        previous: None,
        current: ViewportProximitySnapshot {
            in_proximity: true,
            bounds,
            viewport_intersection: (intersection.height() > 0.).then_some(intersection),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_playback_wakes_on_a_jump_and_reduced_motion_finishes_immediately() {
        let clock = LocalProperty::new(0_u64);
        let target = LocalProperty::new(ScrollTarget {
            progress: 0.,
            visible: true,
        });
        let animate = LocalProperty::new(true);
        let position = follow_scroll(clock.clone(), target.clone(), animate.clone(), "test");
        assert_eq!(position.get(), 0.);
        for (start, end, time) in [(0., 1., 10_000), (1., 0., 20_000)] {
            clock.set(time);
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(position.get(), start);
            for elapsed in (30..FULL_TRAVEL_MS).step_by(30) {
                clock.set(time + elapsed);
                let travel = (position.get() - start).abs();
                assert!(travel <= elapsed as f64 / FULL_TRAVEL_MS as f64 + 1e-12);
                if elapsed == FULL_TRAVEL_MS / 2 {
                    assert!(travel > 0.25);
                }
            }
            clock.set(time + FULL_TRAVEL_MS);
            assert_ne!(position.get(), end);
            clock.set(time + FULL_TRAVEL_MS + SCROLL_EASE_MS);
            assert_eq!(position.get(), end);
        }
        animate.set(false);
        assert_eq!(position.get(), 1.);
    }

    #[test]
    fn offscreen_sheet_settles_and_reenters_from_the_correct_end() {
        let clock = LocalProperty::new(0_u64);
        let target = LocalProperty::new(ScrollTarget::default());
        let position = follow_scroll(
            clock.clone(),
            target.clone(),
            LocalProperty::new(true),
            "test",
        );
        assert_eq!(position.get(), 0.);
        for end in [1., 0.] {
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(position.get(), 1. - end);
            for _ in 0..4 {
                clock.set(clock.get() + 30);
                assert_ne!(position.get(), end);
            }
            target.set(ScrollTarget {
                progress: end,
                visible: false,
            });
            assert_eq!(position.get(), end);
            clock.set(clock.get() + FULL_TRAVEL_MS);
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(position.get(), end);
        }
    }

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
    fn fast_scroll_gives_full_travel_at_least_six_hundred_ms_in_either_direction() {
        for (start, end) in [(0., 1.), (1., 0.)] {
            let mut playhead = ScrollPlayhead::new(start);
            for now in (0..600).step_by(10) {
                let position = playhead.sample(now, end);
                assert!((position - start).abs() <= now as f64 / 600. + 1e-12);
                assert_ne!(position, end);
            }
            assert_ne!(playhead.sample(600, end), end);
            assert_eq!(playhead.sample(690, end), end);
            assert!(playhead.is_settled_at(end));
        }
    }

    #[test]
    fn a_stall_and_reversal_follow_the_latest_input_without_replaying_the_fling() {
        let mut playhead = ScrollPlayhead::new(0.);
        assert_eq!(playhead.sample(1000, 1.), 0.);
        playhead.sample(2000, 1.);
        let frame = MAX_STEP_MS as f64 / FULL_TRAVEL_MS as f64;
        assert_eq!(playhead.target, frame);
        playhead.sample(2010, 0.);
        assert!(playhead.target < frame);
        for t in (2020..=2200).step_by(10) {
            assert!(playhead.sample(t, 0.) <= frame);
        }
        assert!(playhead.is_settled_at(0.));
        assert_eq!(playhead.sample(3000, 1.), 0.);
        assert_eq!(playhead.target, 0.);
    }

    #[test]
    fn scroll_never_changes_extents_and_reverse_sampling_is_deterministic() {
        let base = OpeningStory::sample(0.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        for scroll in [-100.0, 400.0, 800.0, 1400.0, 10_000.0, 800.0, 0.0] {
            let scene = OpeningStory::sample(scroll, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
            assert_eq!(scene.hero_span, base.hero_span);
            assert_eq!(scene.authoring_span, base.authoring_span);
            assert_eq!(scene.runtime_span, base.runtime_span);
        }
    }

    #[test]
    fn gallery_title_follows_the_measured_rows_in_both_directions() {
        let sample = |scroll, authoring| {
            OpeningStory::sample(scroll, (1280., 800.), 800., authoring, 1200.).gallery_offset
        };
        assert_eq!(sample(3000., 1000.), 0.);
        assert_eq!(sample(3700., 1000.), 700.);
        assert_eq!(sample(4000., 1300.), 700.);
        assert_eq!(sample(2456., 1000.), -544.);
    }

    #[test]
    fn reserve_known_showcase_height_until_the_live_preview_is_measured() {
        let span = |width, measured| {
            OpeningStory::sample(0., (width, 600.), 600., 640., measured).runtime_span
        };
        // Desktop reserves the taller of the columns. Phones now reserve
        // a gap on each side of the stage between the heading and body.
        assert_eq!(span(1100., 0.), 580.);
        assert_eq!(span(390., 0.), 816.);
        assert_eq!(span(1100., 613.), 613.);
        assert_eq!(
            span(1100., 1336.),
            1336.,
            "wrapped content can exceed the floor"
        );
    }

    #[test]
    fn measured_language_section_fits_its_content_on_a_tall_viewport() {
        let scene = OpeningStory::sample(0.0, (1280.0, 1600.0), 800.0, 1000.0, 1400.0);
        assert_eq!(scene.hero_span, 1600.0);
        assert_eq!(scene.authoring_span, 1000.0);
        assert_eq!(scene.runtime_span, 1400.0);
    }

    #[test]
    fn runtime_span_is_independent_of_language_section_reflow() {
        let before = OpeningStory::sample(2300.0, (1280.0, 720.0), 800.0, 1500.0, 1400.0);
        let after = OpeningStory::sample(2700.0, (1280.0, 720.0), 800.0, 1900.0, 1400.0);
        assert_eq!(before.runtime_span, after.runtime_span);
        let minimum = OpeningStory::sample(0.0, (390.0, 844.0), 800.0, 0.0, 1400.0);
        assert_eq!(minimum.authoring_span, 1266.0);
    }
}
