use pax_kit::{Duration, LocalProperty};
use std::cell::Cell;

/// Reserve the opening sections from their layout alone. Animation and
/// scroll position never feed back into these extents.
pub struct OpeningStory {
    pub hero_span: f64,
    pub authoring_span: f64,
    pub runtime_span: f64,
}

impl OpeningStory {
    pub fn sample(viewport: (f64, f64), hero: f64, authoring: f64, runtime: f64) -> Self {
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
        Self {
            hero_span,
            authoring_span,
            runtime_span,
        }
    }
}

const SCROLL_EASE_MS: u64 = 90;
const MAX_STEP_MS: u64 = 50;

// Limit the visible hero after blending so a reversal starts at the pose on screen.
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

pub(crate) fn follow_exit(
    clock: LocalProperty<u64>,
    target: LocalProperty<f64>,
    reduced: LocalProperty<bool>,
) -> LocalProperty<f64> {
    const DIRECT: f64 = 20.;
    let deps = [target.untyped(), reduced.untyped()];
    let motion = reduced.clone();
    let requested = LocalProperty::computed_with_cutoff(
        move || if motion.get() { 0. } else { target.get() },
        &deps,
        f64::eq,
    );
    let source = requested.clone();
    // A small outward correction during a large return is still a return
    // from the visible pose. Decide that after blending.
    let deps = [requested.untyped(), reduced.untyped()];
    let enabled = LocalProperty::computed_with_cutoff(
        move || !reduced.get() && source.get() < 500.,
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
        if goal < previous {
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
        if goal > previous {
            let direct = match departure.get() {
                Some((end, share)) if end == goal => share,
                _ => (DIRECT / (goal - previous)).min(1.),
            };
            departure.set(Some((goal, direct)));
            let candidate = blended + (goal - blended) * direct;
            return (candidate.clamp(previous, goal), None);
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
    fn reserve_known_showcase_height_until_the_live_preview_is_measured() {
        let span = |width, measured| {
            OpeningStory::sample((width, 600.), 600., 640., measured).runtime_span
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
        let scene = OpeningStory::sample((1280.0, 1600.0), 800.0, 1000.0, 1400.0);
        assert_eq!(scene.hero_span, 1600.0);
        assert_eq!(scene.authoring_span, 1000.0);
        assert_eq!(scene.runtime_span, 1400.0);
    }

    #[test]
    fn runtime_span_is_independent_of_language_section_reflow() {
        let before = OpeningStory::sample((1280.0, 720.0), 800.0, 1500.0, 1400.0);
        let after = OpeningStory::sample((1280.0, 720.0), 800.0, 1900.0, 1400.0);
        assert_eq!(before.runtime_span, after.runtime_span);
        let minimum = OpeningStory::sample((390.0, 844.0), 800.0, 0.0, 1400.0);
        assert_eq!(minimum.authoring_span, 1266.0);
    }
}
