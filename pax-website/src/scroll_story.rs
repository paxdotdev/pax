use pax_kit::{Duration, LocalProperty};
use std::cell::Cell;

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

const SCROLL_EASE_MS: u64 = 90;
pub(crate) const FULL_TRAVEL_MS: u64 = 600;
const MAX_STEP_MS: u64 = 50;

// Apply the speed limit to the pen before blending the watercolor strokes,
// but to the visible hero after blending. Otherwise a quick reversal would
// start its return from the end of a wheel step that never reached the screen.
fn pace(
    clock: LocalProperty<u64>,
    inputs: &[pax_kit::api::properties::UntypedProperty],
    name: &str,
    sample: impl Fn(Option<f64>) -> (f64, Option<f64>) + 'static,
) -> LocalProperty<f64> {
    let last = Cell::new(None::<(f64, Option<u64>)>);
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        inputs,
        [clock.untyped()],
        move |[tick]| {
            let (goal, limit) = sample(last.get().map(|(pose, _)| pose));
            let (previous, at) = last.get().unwrap_or((goal, None));
            let Some(units_per_ms) = limit.filter(|_| previous != goal) else {
                tick(false);
                last.set(Some((goal, None)));
                return goal;
            };
            // Never spend an idle interval or a long stall in one step.
            tick(true);
            let now = clock.get();
            let step = now.saturating_sub(at.unwrap_or(now)).min(MAX_STEP_MS) as f64 * units_per_ms;
            let next = goal.clamp(previous - step, previous + step);
            let moving = (goal - next).abs() > 1e-12;
            let value = if moving { next } else { goal };
            if !moving {
                tick(false);
            }
            last.set(Some((value, moving.then_some(now))));
            value
        },
        f64::eq,
        name,
    )
}

fn limit_wash(
    clock: LocalProperty<u64>,
    progress: LocalProperty<f64>,
    enabled: LocalProperty<bool>,
    name: &str,
) -> LocalProperty<f64> {
    pace(
        clock,
        &[progress.untyped(), enabled.untyped()],
        name,
        move |_| {
            (
                progress.get(),
                enabled.get().then_some(1. / FULL_TRAVEL_MS as f64),
            )
        },
    )
}

pub(crate) fn follow_scroll(
    clock: LocalProperty<u64>,
    target: LocalProperty<ScrollTarget>,
    animate: LocalProperty<bool>,
    name: &str,
) -> LocalProperty<f64> {
    let deps = [target.untyped(), animate.untyped()];
    let visible = target.clone();
    let active = animate.clone();
    let enabled = LocalProperty::computed_with_cutoff(
        move || active.get() && visible.get().visible,
        &deps,
        bool::eq,
    );
    let progress = LocalProperty::computed_with_cutoff(
        move || {
            if animate.get() {
                target.get().progress
            } else {
                1.
            }
        },
        &deps,
        f64::eq,
    );
    let limited = limit_wash(clock, progress, enabled.clone(), name);
    limited.smooth_while(Duration::ms(SCROLL_EASE_MS), &enabled)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Exit {
    Hero,
    Copy,
}

// The hero departs from 0. Section copy departs from the reading pose at
// 500 in either direction. Only the hero animates its return to that pose.
pub(crate) fn follow_exit(
    clock: LocalProperty<u64>,
    target: LocalProperty<f64>,
    reduced: LocalProperty<bool>,
    section: Exit,
) -> LocalProperty<f64> {
    const DIRECT: f64 = 20.;
    let reading = match section {
        Exit::Hero => 0.,
        Exit::Copy => 500.,
    };
    let deps = [target.untyped(), reduced.untyped()];
    let motion = reduced.clone();
    let requested = LocalProperty::computed_with_cutoff(
        move || if motion.get() { reading } else { target.get() },
        &deps,
        f64::eq,
    );
    let source = requested.clone();
    let last = Cell::new(None);
    let deps = [requested.untyped(), reduced.untyped()];
    let enabled = LocalProperty::computed_with_cutoff(
        move || {
            let to = source.get() - reading;
            if section == Exit::Hero {
                // A small outward correction during a large return is still
                // a return from the visible pose. Decide that after blending.
                return !reduced.get() && to < 500.;
            }
            let from = last.replace(Some(to)).unwrap_or(to);
            !reduced.get() && to.abs() < 500. && from * to >= 0. && to.abs() - from.abs() > DIRECT
        },
        &deps,
        bool::eq,
    );
    let eased = requested.smooth_while(Duration::ms(SCROLL_EASE_MS), &enabled);
    let inputs = [requested.untyped(), enabled.untyped(), eased.untyped()];
    let departure = Cell::new(None);
    pace(clock, &inputs, "section exit", move |previous| {
        let goal = requested.get();
        let Some(previous) = previous.filter(|_| enabled.get()) else {
            departure.set(None);
            return (goal, None);
        };
        let blended = eased.get();
        if section == Exit::Hero && goal < previous {
            departure.set(None);
            // On a reversal the blend can still point outwards. Turn back
            // from the visible pose and never travel beyond the new goal.
            let next = if blended >= previous {
                goal
            } else {
                blended.max(goal)
            };
            return (next, Some(500. / 400.));
        }
        // Give the first 20 units of a departure to the wheel immediately.
        // Keep that fraction fixed for this step. Adding 20 to every sample
        // instead would cut the ease short, especially on a small detent.
        let to = goal - reading;
        let from = previous - reading;
        if to.abs() > from.abs() && from * to >= 0. {
            let direct = match departure.get() {
                Some((end, share)) if end == goal => share,
                _ => (DIRECT / (goal - previous).abs()).min(1.),
            };
            departure.set(Some((goal, direct)));
            let candidate = blended + (goal - blended) * direct;
            return (
                candidate.clamp(previous.min(goal), previous.max(goal)),
                None,
            );
        }
        departure.set(None);
        (goal, None)
    })
}

#[cfg(test)]
pub(crate) fn rendered(playhead: &LocalProperty<f64>) -> f64 {
    // Settle the whole dependency chain as the engine does before painting.
    pax_kit::api::properties::drain_effects(128);
    playhead.get()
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
    use std::{cell::RefCell, rc::Rc};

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
        pax_kit::api::properties::register_millis(&clock);
        let target = LocalProperty::new(ScrollTarget {
            progress: 0.,
            visible: true,
        });
        let animate = LocalProperty::new(true);
        let position = follow_scroll(clock.clone(), target.clone(), animate.clone(), "test");
        assert_eq!(rendered(&position), 0.);
        for (start, end, time) in [(0., 1., 10_000), (1., 0., 20_000)] {
            clock.set(time);
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(rendered(&position), start);
            for elapsed in (30..FULL_TRAVEL_MS).step_by(30) {
                clock.set(time + elapsed);
                let travel = (rendered(&position) - start).abs();
                assert!(travel <= elapsed as f64 / FULL_TRAVEL_MS as f64 + 1e-12);
                if elapsed == FULL_TRAVEL_MS / 2 {
                    assert!(travel > 0.25);
                }
            }
            clock.set(time + FULL_TRAVEL_MS);
            assert_ne!(rendered(&position), end);
            clock.set(time + FULL_TRAVEL_MS + SCROLL_EASE_MS);
            assert_eq!(rendered(&position), end);
        }
        animate.set(false);
        assert_eq!(rendered(&position), 1.);
    }

    #[test]
    fn offscreen_sheet_settles_and_reenters_from_the_correct_end() {
        let clock = LocalProperty::new(0_u64);
        pax_kit::api::properties::register_millis(&clock);
        let target = LocalProperty::new(ScrollTarget::default());
        let position = follow_scroll(
            clock.clone(),
            target.clone(),
            LocalProperty::new(true),
            "test",
        );
        assert_eq!(rendered(&position), 0.);
        for end in [1., 0.] {
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(rendered(&position), 1. - end);
            for _ in 0..4 {
                clock.set(clock.get() + 30);
                assert_ne!(rendered(&position), end);
            }
            target.set(ScrollTarget {
                progress: end,
                visible: false,
            });
            assert_eq!(rendered(&position), end);
            clock.set(clock.get() + FULL_TRAVEL_MS);
            target.set(ScrollTarget {
                progress: end,
                visible: true,
            });
            assert_eq!(rendered(&position), end);
        }
    }

    #[test]
    fn a_stall_and_reversal_follow_the_latest_input_without_replaying_the_fling() {
        let clock = LocalProperty::new(1000);
        pax_kit::api::properties::register_millis(&clock);
        let target = LocalProperty::new(0.);
        let enabled = LocalProperty::new(true);
        let limited = limit_wash(clock.clone(), target.clone(), enabled.clone(), "wash");
        let pose = limited.smooth_while(Duration::ms(SCROLL_EASE_MS), &enabled);
        assert_eq!(rendered(&pose), 0.);
        target.set(1.);
        assert_eq!(rendered(&pose), 0.);
        clock.set(2000);
        let frame = MAX_STEP_MS as f64 / FULL_TRAVEL_MS as f64;
        assert!(rendered(&pose) <= frame);
        assert!((rendered(&limited) - frame).abs() < 1e-12);
        target.set(0.);
        clock.set(2010);
        assert!(rendered(&limited) < frame);
        for t in (2020..=2200).step_by(10) {
            clock.set(t);
            assert!(rendered(&pose) <= frame);
        }
        assert_eq!(rendered(&pose), 0.);
        clock.set(3000);
        target.set(1.);
        assert_eq!(rendered(&pose), 0.);
        assert_eq!(rendered(&limited), 0.);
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
