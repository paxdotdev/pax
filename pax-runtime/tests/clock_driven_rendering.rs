#![cfg(not(feature = "designtime"))]

// Exercises retained rendering without a GPU so a one-frame branch gap is deterministic.
use pax_manifest::cartridge_generation::ComponentTransitionConfig;
use pax_runtime::api::*;
use pax_runtime::*;
use pax_runtime_api::pax_value::{PaxAny, ToFromPaxAny};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

fn args() -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Default,
        prototypical_properties: PropertiesInit::Factory(Box::new(|_, node| {
            node.is_none()
                .then(|| Rc::new(RefCell::new(PaxAny::Builtin(Default::default()))))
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
    }
}

struct Leaf {
    base: BaseInstance,
}
impl InstanceNode for Leaf {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    layer: Layer::Canvas,
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Leaf").finish()
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        rc.begin_node(0, node.id.to_u32(), node.occlusion.get().z_index, 0);
        rc.set_node_opacity_scopes(0, node.id.to_u32(), &node.computed_opacity_scopes.get());
        rc.end_node(0, node.id.to_u32());
        ctx.clear_canvas_node_dirty(&node.id);
    }
}

#[derive(Default)]
struct Recorder {
    nodes: HashSet<u32>,
    scopes: HashMap<u32, Vec<OpacityScope>>,
    layers: usize,
}
impl RenderContext for Recorder {
    fn supports_subtree_opacity(&self) -> bool {
        true
    }
    fn set_node_opacity_scopes(&mut self, _: usize, id: u32, scopes: &[OpacityScope]) {
        self.scopes.insert(id, scopes.to_vec());
    }
    fn begin_node(&mut self, _: usize, id: u32, _: i32, _: u32) -> bool {
        self.nodes.insert(id);
        true
    }
    fn remove_node(&mut self, _: usize, id: u32) -> bool {
        self.nodes.remove(&id);
        self.scopes.remove(&id);
        true
    }
    fn save(&mut self, _: usize) {}
    fn restore(&mut self, _: usize) {}
    fn clip(&mut self, _: usize, _: kurbo::BezPath) {}
    fn layers(&self) -> usize {
        self.layers
    }
    fn fill_with_opacity(&mut self, _: usize, _: kurbo::BezPath, _: &Paint, _: f64) {}
    fn stroke_with_opacity(&mut self, _: usize, _: kurbo::BezPath, _: &ResolvedStroke, _: f64) {}
    fn stroke_with_draw_range_and_material_and_opacity(
        &mut self,
        _: usize,
        _: kurbo::BezPath,
        _: &ResolvedStroke,
        _: &ResolvedMaterial,
        _: f64,
        _: f64,
        _: f64,
    ) {
    }
    fn transform(&mut self, _: usize, _: kurbo::Affine) {}
    fn load_image(&mut self, _: &str, _: &[u8], _: usize, _: usize) {}
    fn draw_image_with_opacity(&mut self, _: usize, _: &str, _: kurbo::Rect, _: f64) {}
    fn get_image_size(&mut self, _: &str) -> Option<(usize, usize)> {
        None
    }
    fn image_loaded(&self, _: &str) -> bool {
        false
    }
    fn resize_layers_to(&mut self, n: usize, _: Rc<RefCell<Vec<bool>>>) {
        self.layers = n;
    }
    fn clear(&mut self, _: usize) {
        self.nodes.clear();
        self.scopes.clear();
    }
    fn flush(&mut self, _: usize, _: Rc<RefCell<Vec<bool>>>) {}
    fn resize(&mut self, _: usize, _: usize) {}
    fn refresh_layers(&mut self, _: &[usize]) {}
}

fn handoff_frames(remove_sibling: bool, force_replay: bool) -> Vec<(u128, usize)> {
    let clock = Rc::new(Cell::new(0u128));
    let clock_source = clock.clone();
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(move || clock_source.get()),
        Default::default(),
    );
    let progress = LocalProperty::new(0.0f64);
    progress.ease_to(
        1.0,
        Duration::Milliseconds(1440.into()),
        EasingCurve::Linear,
    );
    let condition = LocalProperty::computed(
        {
            let p = progress.clone();
            move || p.get() < 0.999
        },
        &[progress.untyped()],
    );
    let mut conditional_args = args();
    conditional_args.children = Some(RefCell::new(vec![
        Leaf::instantiate(args()),
        Leaf::instantiate(args()),
    ]));
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                ConditionalProperties {
                    boolean_expression: LocalProperty::new(true),
                    conditional_branches: vec![condition.clone(), LocalProperty::new(true)],
                }
                .to_pax_any(),
            ))
        })
    }));
    let conditional = ConditionalInstance::instantiate_with_branch_child_ranges(
        conditional_args,
        vec![0..1, 1..2],
    );
    let sibling_present = LocalProperty::new(true);
    let sibling_condition = sibling_present.clone();
    let mut sibling_args = args();
    sibling_args.children = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    sibling_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                ConditionalProperties {
                    boolean_expression: sibling_condition.clone(),
                    conditional_branches: Vec::new(),
                }
                .to_pax_any(),
            ))
        })
    }));
    let sibling = ConditionalInstance::instantiate(sibling_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![conditional, sibling]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    // Each test has its own renderer; the engine's layer-count optimization is
    // process-wide, so initialize this context's dirty-layer storage explicitly.
    engine.runtime_context.resize_canvas_layers_to(1);
    let mut renderer = Recorder::default();
    let mut frames = Vec::new();
    for time in [0, 16, 1400, 1420, 1440, 1460, 1480, 1500] {
        clock.set(time);
        if time == 1440 && remove_sibling {
            sibling_present.set(false);
        }
        engine.tick();
        // A moving sibling forces a render, as an active ring does in the example.
        if force_replay {
            engine.runtime_context.set_canvas_dirty(0);
            engine.runtime_context.mark_canvas_nodes_on_layer_dirty(0);
        }
        engine.render(&mut renderer);
        let active_branch = root.children.get()[0].children.get()[0].id.to_u32();
        assert!(
            renderer.nodes.contains(&active_branch),
            "the current branch must be drawn in the same frame at {time}ms"
        );
        frames.push((time, renderer.nodes.len()));
    }
    frames
}

#[test]
fn clock_driven_handoff_survives_sibling_removal_and_retained_replay() {
    let frames = handoff_frames(true, true);
    assert_eq!(
        frames,
        vec![
            (0, 2),
            (16, 2),
            (1400, 2),
            (1420, 2),
            (1440, 1),
            (1460, 1),
            (1480, 1),
            (1500, 1)
        ]
    );
}

#[test]
fn clock_driven_handoff_preserves_visibility_without_sibling_removal() {
    assert!(handoff_frames(false, true)
        .iter()
        .all(|(_, count)| *count == 2));
}

#[test]
fn clock_alone_replaces_an_idle_retained_branch() {
    assert!(handoff_frames(false, false)
        .iter()
        .all(|(_, count)| *count == 2));
}

#[test]
fn clock_driven_handoff_does_not_need_unrelated_redraws() {
    let frames = handoff_frames(true, false);
    assert_eq!(
        frames,
        vec![
            (0, 2),
            (16, 2),
            (1400, 2),
            (1420, 2),
            (1440, 1),
            (1460, 1),
            (1480, 1),
            (1500, 1)
        ]
    );
}

#[test]
fn opacity_scope_identity_survives_exit_rescue_and_retires_with_its_content() {
    let clock = Rc::new(Cell::new(0u128));
    let clock_source = clock.clone();
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(move || clock_source.get()),
        Default::default(),
    );
    let visible = LocalProperty::new(true);
    let alpha = LocalProperty::new(Some(0.5.into()));
    let mut card_args = args();
    card_args.component_template = Some(RefCell::new(vec![
        Leaf::instantiate(args()),
        Leaf::instantiate(args()),
    ]));
    card_args.transition_config = ComponentTransitionConfig {
        has_enter: true,
        enter_millis_count: Some(600),
        has_exit: true,
        exit_millis_count: Some(800),
        timeout_ms: 5_000,
        ..Default::default()
    };
    card_args.prototypical_common_properties = CommonPropertiesInit::Factory(Box::new({
        let alpha = alpha.clone();
        move |_, node| {
            node.is_none().then(|| {
                let mut common = CommonProperties::default();
                common.opacity = alpha.clone();
                Rc::new(RefCell::new(common))
            })
        }
    }));
    let mut conditional_args = args();
    conditional_args.children = Some(RefCell::new(vec![ComponentInstance::instantiate(
        card_args,
    )]));
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new({
        let visible = visible.clone();
        move |_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(
                    ConditionalProperties {
                        boolean_expression: visible.clone(),
                        conditional_branches: Vec::new(),
                    }
                    .to_pax_any(),
                ))
            })
        }
    }));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(
        conditional_args,
    )]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.runtime_context.resize_canvas_layers_to(1);
    let mut renderer = Recorder::default();
    let mut original_nodes = HashSet::new();
    let mut original_scope = None;
    // Sample opacity independently of the lifecycle clock: the renderer must retain
    // the same boundary and children throughout rescue, even at zero alpha.
    for (time, shown, opacity) in [
        (0, true, 0.5),
        (100, false, 0.4),
        (250, false, 0.25),
        (300, true, 0.25),
        (400, true, 0.0),
        (450, true, 0.5),
        (500, false, 0.5),
        (1299, false, 0.0),
    ] {
        clock.set(time);
        engine
            .runtime_context
            .globals()
            .elapsed_millis
            .set(time as u64);
        visible.set(shown);
        alpha.set(Some(opacity.into()));
        engine.tick();
        engine.runtime_context.set_canvas_dirty(0);
        engine.runtime_context.mark_canvas_nodes_on_layer_dirty(0);
        engine.render(&mut renderer);
        assert_eq!(renderer.nodes.len(), 2, "content retained at {time}ms");
        let card = root.children.get()[0].children.get()[0].clone();
        if original_scope.is_none() {
            original_nodes = renderer.nodes.clone();
            original_scope = Some(card.id.to_u32());
        }
        assert_eq!(
            renderer.nodes, original_nodes,
            "rescue must preserve draw IDs"
        );
        for scopes in renderer.scopes.values() {
            assert_eq!(
                scopes,
                &vec![OpacityScope {
                    node_id: original_scope.unwrap(),
                    opacity: opacity as f32,
                }],
                "scope ancestry at {time}ms"
            );
        }
    }
    clock.set(1301);
    engine.tick();
    engine.render(&mut renderer);
    assert!(
        renderer.nodes.is_empty(),
        "completed exit removes retained draws"
    );
    assert!(
        renderer.scopes.is_empty(),
        "completed exit removes scope metadata"
    );
    assert!(root.children.get()[0].children.get().is_empty());
}

fn assert_compiled_exit_lifetime(
    duration: pax_manifest::ValueDefinition,
    marker: pax_manifest::TimelineMarker,
    samples: impl IntoIterator<Item = (u128, bool)>,
) {
    use pax_manifest::{
        ComponentDefinition, PaxManifest, SettingsBlockElement, TimelineBlockElement,
        TimelineDefinition, TimelineKeyframe, TimelineSelectorBlockDefinition,
        TimelineSelectorElement, TimelineTrackDefinition, TimelineTrackElement, Token, TypeId,
        ValueDefinition,
    };
    let token = |value: &str| Token::new_without_location(value.into());
    let id = TypeId::build_singleton("Card", Some("Card"));
    let manifest = PaxManifest {
        main_component_type_id: id.clone(),
        components: std::collections::BTreeMap::from([(
            id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                camera: None,
                type_id: id.clone(),
                is_main_component: true,
                is_primitive: false,
                is_struct_only_component: false,
                module_path: "crate".into(),
                primitive_instance_import_path: None,
                template: None,
                settings: Some(vec![SettingsBlockElement::Transition(
                    token("out"),
                    token("exit"),
                )]),
                timelines: vec![TimelineDefinition {
                    name: Some(token("exit")),
                    duration: Some(duration),
                    elements: vec![TimelineBlockElement::SelectorBlock(
                        token("self"),
                        TimelineSelectorBlockDefinition {
                            elements: vec![TimelineSelectorElement::Track(
                                token("opacity"),
                                TimelineTrackDefinition {
                                    elements: vec![TimelineTrackElement::Keyframe(
                                        TimelineKeyframe {
                                            marker,
                                            value: ValueDefinition::LiteralValue(
                                                PaxValue::Numeric(0.into()),
                                            ),
                                            easing: None,
                                        },
                                    )],
                                    ..Default::default()
                                },
                            )],
                        },
                    )],
                    ..Default::default()
                }],
                route_branch: None,
            },
        )]),
        type_table: Default::default(),
        assets_dirs: vec![],
        engine_import_path: "pax_engine".into(),
    };
    let manifest =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&manifest).unwrap())
            .unwrap();
    let clock = Rc::new(Cell::new(0u128));
    let clock_source = clock.clone();
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(move || clock_source.get()),
        Default::default(),
    );
    let visible = LocalProperty::new(true);
    let mut card_args = args();
    card_args.component_template = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    card_args.transition_config = manifest.get_component_transition_config(&id);
    let mut conditional_args = args();
    conditional_args.children = Some(RefCell::new(vec![ComponentInstance::instantiate(
        card_args,
    )]));
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new({
        let visible = visible.clone();
        move |_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(
                    ConditionalProperties {
                        boolean_expression: visible.clone(),
                        conditional_branches: vec![],
                    }
                    .to_pax_any(),
                ))
            })
        }
    }));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(
        conditional_args,
    )]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.tick();
    let conditional = root.children.get()[0].clone();
    assert_eq!(conditional.children.get().len(), 1);
    visible.set(false);
    engine.tick();
    assert_eq!(
        conditional.children.get().len(),
        1,
        "retain the exiting instance"
    );
    for (time, completed) in samples {
        clock.set(time);
        engine.tick();
        assert_eq!(
            conditional.children.get().is_empty(),
            completed,
            "at {time}ms"
        );
    }
}

#[test]
fn compiled_wall_time_exit_retires_on_sparse_ticks_after_binary_roundtrip() {
    assert_compiled_exit_lifetime(
        pax_manifest::ValueDefinition::LiteralValue(PaxValue::Duration(Duration::Milliseconds(
            1000.into(),
        ))),
        pax_manifest::TimelineMarker::Percent(100.0),
        [(999, false), (1000, true)],
    );
}

#[test]
fn unresolved_dynamic_exit_preserves_marker_lifetime_after_binary_roundtrip() {
    // An unresolved duration must not turn an existing 20-tick exit into the
    // generic 100-tick fallback. The removal tick already advances the playhead
    // once; these 19 additional ticks stay below the wall-time timeout.
    assert_compiled_exit_lifetime(
        pax_manifest::ValueDefinition::Identifier(pax_manifest::PaxIdentifier::new("missing")),
        pax_manifest::TimelineMarker::Frame(20),
        (1..=19).map(|tick| (tick, tick == 19)),
    );
}

#[test]
fn shared_worker_publication_changes_the_local_tree_and_survives_remount() {
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let graph = engine.runtime_context.property_graph.clone();
    let _entered = graph.enter();
    let shared = pax_runtime_api::Property::new(1_u32);
    let local = shared.local();
    let read = local.clone();
    let owner = std::thread::current().id();
    let condition = LocalProperty::computed(
        move || {
            assert_eq!(std::thread::current().id(), owner);
            read.get() % 2 == 1
        },
        &[local.untyped()],
    );
    let mut conditional_args = args();
    conditional_args.children = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                ConditionalProperties {
                    boolean_expression: condition.clone(),
                    conditional_branches: Vec::new(),
                }
                .to_pax_any(),
            ))
        })
    }));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(
        conditional_args,
    )]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.runtime_context.resize_canvas_layers_to(1);
    let mut renderer = Recorder::default();
    for (value, expected_children) in [(1, 1), (2, 0), (3, 1), (4, 0)] {
        let writer = shared.clone();
        std::thread::spawn(move || writer.set(value))
            .join()
            .unwrap();
        engine.tick();
        engine.render(&mut renderer);
        assert_eq!(
            root.children.get()[0].children.get().len(),
            expected_children
        );
        assert_eq!(
            renderer.nodes.len(),
            expected_children,
            "render after publication {value}"
        );
    }
    engine.shutdown(StopReason::HostClosed);
    shared.set(5);
    assert!(!graph.has_pending());
}

#[test]
fn worker_wake_settles_unmount_before_delivering_queued_local_callbacks() {
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let graph = engine.runtime_context.property_graph.clone();
    let _entered = graph.enter();
    let shown = pax_runtime_api::Property::new(true);
    let local = shown.local();
    let mut conditional_args = args();
    conditional_args.children = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                ConditionalProperties {
                    boolean_expression: local.clone(),
                    conditional_branches: Vec::new(),
                }
                .to_pax_any(),
            ))
        })
    }));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(
        conditional_args,
    )]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.activate_application();
    engine.tick();
    let child = root.children.get()[0].children.get()[0].clone();
    let scope = child
        .get_node_context(&engine.runtime_context)
        .async_scope()
        .unwrap();
    let callback = scope
        .completion(|_: ()| panic!("detached node callback ran"))
        .unwrap();
    let (wake, woke) = std::sync::mpsc::channel();
    engine.runtime_context.application.set_waker(move || {
        let _ = wake.send(());
    });
    let source = shown.clone();
    std::thread::spawn(move || {
        callback.complete(()).unwrap();
        source.set(false);
    })
    .join()
    .unwrap();
    woke.recv_timeout(std::time::Duration::from_secs(1))
        .expect("no periodic tick should be required to request work");
    engine.tick();
    assert!(scope.is_closed());
    assert!(root.children.get()[0].children.get().is_empty());
    // A queued mouse-out from the removed hover target is harmless as well.
    child.dispatch_button_click(
        Event::new(ButtonClick {}),
        &engine.runtime_context.globals(),
        &engine.runtime_context,
    );
}

#[test]
fn fatal_ui_callback_closes_the_app_and_later_host_frames_are_harmless() {
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    engine.mount_root_component(ComponentInstance::instantiate(args()));
    engine.activate_application();
    let app = engine.runtime_context.application.context();
    app.async_scope()
        .unwrap()
        .completion(|_: ()| panic!("expected UI callback failure"))
        .unwrap()
        .complete(())
        .unwrap();
    engine.tick();
    assert_eq!(app.phase(), AppPhase::Closed);
    assert!(engine.tick().is_empty());
    engine.render(&mut Recorder::default());
}
