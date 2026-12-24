use pax_engine::api::{Functions, LocalProperty, Property, PropertyGraph, Size};
use pax_engine::paxel;

struct Playback {
    playing: Property<bool>,
    animated: LocalProperty<bool>,
}

impl Playback {
    fn active(&self, reduced: &LocalProperty<bool>) -> LocalProperty<bool> {
        paxel! {self.playing && self.animated && !reduced}
    }
}

#[test]
fn captures_only_the_named_property_handles() {
    Functions::register_all_functions();
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let playing = Property::new(false);
    let animated = LocalProperty::new(true);
    let reduced = LocalProperty::new(false);
    let active = Playback {
        playing: playing.clone(),
        animated: animated.clone(),
    }
    .active(&reduced);
    assert!(!active.get());
    playing.set(true);
    graph.import();
    assert!(active.get());
    reduced.set(true);
    assert!(!active.get());
    reduced.set(false);
    animated.set(false);
    assert!(!active.get());
    animated.set(true);
    assert!(active.get());
}

#[test]
fn uses_paxel_units_operators_accessors_and_result_coercion() {
    Functions::register_all_functions();
    let width = LocalProperty::new(12_f64);
    let gap: LocalProperty<Size> = paxel! {(width * 2)px};
    assert_eq!(gap.get().expect_pixels().to_float(), 24.);
    let percent: LocalProperty<Size> = paxel! {50%};
    assert_eq!(percent.get(), Size::Percent(50.into()));
    let index = LocalProperty::new(0_usize);
    let values = LocalProperty::new(vec![2_f64, 5.]);
    let selected: LocalProperty<f64> = paxel! {values[index] + width - 1};
    assert_eq!(selected.get(), 13.);
    index.set(1);
    assert_eq!(selected.get(), 16.);
    values.set(vec![0., 1.]);
    assert_eq!(selected.get(), 12.);
    let even: LocalProperty<bool> = paxel! {index %% 2 == 0};
    assert!(!even.get());
    index.set(2);
    assert!(even.get());
    let literal: LocalProperty<String> = paxel! {"self.missing - 50% && ready"};
    assert_eq!(literal.get(), "self.missing - 50% && ready");
}

#[test]
fn nested_fields_and_a_short_circuit_share_the_template_evaluator() {
    Functions::register_all_functions();
    let visible = LocalProperty::new(false);
    let r#type = LocalProperty::new(3_i64);
    let record: LocalProperty<pax_engine::PaxValue> = paxel! {{enabled: visible, value: r#type}};
    let items = LocalProperty::new(vec![3_i64]);
    let matches: LocalProperty<bool> =
        paxel! { !record.enabled || (items[0] == record.value && items.0 == r#type) };
    assert!(matches.get());
    visible.set(true);
    assert!(matches.get());
    r#type.set(4);
    assert!(!matches.get());
    visible.set(false);
    items.set(Vec::new());
    assert!(matches.get());
}

fn crease_angle(progress: &LocalProperty<f64>) -> LocalProperty<f64> {
    use pax_engine::api::{PaxValue, Variable};
    use pax_engine::pax_manifest::{
        PaxIdentifier, TimelineKeyframe, TimelineMarker, TimelineTrackDefinition,
        TimelineTrackElement, Token, ValueDefinition,
    };
    use pax_engine::pax_runtime::{build_timeline_property, RuntimePropertiesStackFrame};

    let playhead: LocalProperty<f64> = paxel! {progress * 500};
    let stack = RuntimePropertiesStackFrame::new(
        [("phase".into(), Variable::new_from_typed_property(playhead))].into(),
    );
    let keyframe = |frame, degrees: f64| {
        TimelineTrackElement::Keyframe(TimelineKeyframe {
            marker: TimelineMarker::Frame(frame),
            value: ValueDefinition::LiteralValue(PaxValue::Numeric(degrees.into())),
            easing: Some(Token::new_without_location("Linear".into())),
        })
    };
    let track = TimelineTrackDefinition {
        elements: vec![keyframe(0, 0.), keyframe(500, 90.)],
        playhead: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            "self.phase",
        )))),
        repeat: Some(false),
        ..Default::default()
    };
    build_timeline_property("crease", &track, stack)
}

#[test]
fn anchor_progress_is_exact_on_jumps_resize_and_reverse() {
    Functions::register_all_functions();
    let scroll = LocalProperty::new(350_f64);
    let start = LocalProperty::new(100_f64);
    let end = LocalProperty::new(600_f64);
    let geometry = [scroll.clone(), start.clone(), end.clone()];
    let measured = LocalProperty::computed(
        move || geometry.iter().all(|p| p.get().is_finite()),
        &[scroll.untyped(), start.untyped(), end.untyped()],
    );
    let progress: LocalProperty<f64> = paxel! {
        !measured || end == start ? 0 : Math::min(1, Math::max(0, (scroll - start) / (end - start)))
    };
    let pose = crease_angle(&progress);
    assert_eq!(pose.get(), 45.);
    for (offset, expected) in [(0., 0.), (800., 1.), (350., 0.5), (225., 0.25)] {
        scroll.set(offset);
        assert_eq!(progress.get(), expected);
        assert_eq!(pose.get(), expected * 90.);
    }
    end.set(350.);
    assert_eq!(pose.get(), 45.);
    end.set(start.get());
    assert_eq!(pose.get(), 0.);
    start.set(350.);
    assert_eq!(pose.get(), 45.);
    end.set(f64::NAN);
    assert_eq!(pose.get(), 0.);
    end.set(100.);
    assert_eq!(pose.get(), 45.);
}

#[test]
fn infers_the_output_type_from_an_existing_binding() {
    Functions::register_all_functions();
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let fraction = Property::new(0.75_f64);
    let target = Property::new(false);
    let existing = target.local();
    target.replace_with(paxel! {fraction >= 0.70});
    assert!(existing.get());
    fraction.set(0.49);
    graph.import();
    assert!(!existing.get());
}
