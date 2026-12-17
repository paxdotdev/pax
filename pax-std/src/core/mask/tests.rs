use super::*;
use kurbo::{BezPath, Rect, Shape};
use pax_runtime::api::pax_value::ToFromPaxAny;
use pax_runtime::api::{
    AlphaMaskPaint, CommonProperties, Paint, ResolvedMaterial, ResolvedStroke, Stroke,
};
use pax_runtime::{CommonPropertiesInit, ComponentInstance, PropertiesInit, PropertiesScopeInit};
use std::cell::Cell;

fn context() -> Rc<RuntimeContext> {
    Rc::new(crate::test_support::runtime_context())
}

fn args() -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(CommonProperties::default())))
        })),
        prototypical_properties: PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(Mask::default().to_pax_any())))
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

struct CountingSource {
    base: BaseInstance,
    coverage_calls: Cell<usize>,
    mount_calls: Cell<usize>,
    unmount_calls: Cell<usize>,
    paints: Vec<AlphaMaskPaint>,
}

impl InstanceNode for CountingSource {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
            coverage_calls: Cell::new(0),
            mount_calls: Cell::new(0),
            unmount_calls: Cell::new(0),
            paints: Vec::new(),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn handle_mount(self: Rc<Self>, _: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        self.mount_calls.set(self.mount_calls.get() + 1);
    }
    fn handle_unmount(&self, _: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        self.unmount_calls.set(self.unmount_calls.get() + 1);
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("CountingSource").finish()
    }
    fn resolve_coverage_path(&self, _: &ExpandedNode) -> Option<BezPath> {
        self.coverage_calls.set(self.coverage_calls.get() + 1);
        Some(Rect::new(0.0, 0.0, 20.0, 20.0).to_path(0.1))
    }
    fn resolve_alpha_mask_paints(&self, _: &ExpandedNode) -> Vec<AlphaMaskPaint> {
        self.paints.clone()
    }
}

#[derive(Default)]
struct RecordingRenderer {
    layer_count: usize,
    saves: usize,
    restores: usize,
    clips: usize,
    last_clip: Option<BezPath>,
    alpha_clips: Vec<Vec<AlphaMaskPaint>>,
    capture_enabled: bool,
    capture_stack: Vec<usize>,
    captures: Vec<(usize, Affine, usize)>,
    fills: Vec<BezPath>,
    #[cfg(feature = "3d")]
    solid_materials: Vec<ResolvedMaterial>,
}

#[test]
fn component_mask_source_initializes_handwriter_and_expands_its_template() {
    use crate::drawing::handwriter::Handwriter;
    use pax_runtime::api::pax_value::PaxAny;
    use pax_runtime::api::NodeContext;
    use pax_runtime::{Handler, HandlerRegistry};

    fn mount_handwriter(
        properties: Rc<RefCell<PaxAny>>,
        context: &NodeContext,
        _event: Option<PaxAny>,
    ) {
        Handwriter::mut_from_pax_any(&mut borrow_mut!(properties))
            .unwrap()
            .on_mount(context);
    }

    // The visible control proves that the same component/handler construction
    // is valid before exercising its use as the detached mask source.
    for as_mask_source in [false, true] {
        let context = context();
        let mut source_args = args();
        source_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(Handwriter::default().to_pax_any())))
        }));
        source_args.component_template =
            Some(RefCell::new(vec![CountingSource::instantiate(args())]));
        let mut handlers = HandlerRegistry::default();
        handlers.handlers.insert(
            "mount".into(),
            vec![Handler::new_component_handler(mount_handwriter)],
        );
        source_args.handler_registry = Some(Rc::new(RefCell::new(handlers)));
        let source = ComponentInstance::instantiate(source_args);
        let mut root_args = args();
        if as_mask_source {
            let mut mask_args = args();
            mask_args.children = Some(RefCell::new(vec![
                CountingSource::instantiate(args()),
                source,
            ]));
            root_args.component_template =
                Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
        } else {
            root_args.component_template = Some(RefCell::new(vec![source]));
        }
        let root =
            ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
        root.recurse_update(&context);
        let first = root.children.get()[0].clone();
        let source_node = if as_mask_source {
            borrow!(first.sidecar_children)[0].clone()
        } else {
            first
        };
        assert!(
            source_node
                .with_properties_unwrapped(|p: &mut Handwriter| !p._elements.get().is_empty()),
            "Handwriter's mount-generated geometry is absent (mask source: {as_mask_source})"
        );
        assert_eq!(source_node.children.get().len(), 1);
        assert_eq!(source_node.is_render_source(), as_mask_source);
        let original =
            source_node.with_properties_unwrapped(|p: &mut Handwriter| p._elements.get());
        source_node.with_properties_unwrapped(|p: &mut Handwriter| p.text.set("Pax".into()));
        context.drain_node_effects();
        assert_ne!(
            source_node.with_properties_unwrapped(|p: &mut Handwriter| p._elements.get()),
            original
        );
        let source_id = source_node.id;
        let child_id = source_node.children.get()[0].id;
        root.recurse_unmount(&context);
        assert!(context.get_expanded_node_by_eid(source_id).is_none());
        assert!(context.get_expanded_node_by_eid(child_id).is_none());
        assert!(borrow!(source_node.mounted_children).is_empty());
    }
}

#[test]
fn component_sources_do_not_present_native_leaves_or_containers() {
    use crate::core::frame::{Frame, FrameInstance};
    use crate::core::group::{Group, GroupInstance};
    use crate::core::text::{Text, TextInstance};

    let context = context();
    let mut text_args = args();
    text_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Text::default().to_pax_any())))
    }));
    let mut group_args = args();
    group_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Group::default().to_pax_any())))
    }));
    group_args.children = Some(RefCell::new(vec![
        TextInstance::instantiate(text_args),
        CountingSource::instantiate(args()),
    ]));
    let mut frame_args = args();
    frame_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Frame::default().to_pax_any())))
    }));
    frame_args.children = Some(RefCell::new(vec![GroupInstance::instantiate(group_args)]));
    let mut source_args = args();
    source_args.component_template =
        Some(RefCell::new(vec![FrameInstance::instantiate(frame_args)]));
    let source_instance = ComponentInstance::instantiate(source_args);
    let mut mask_args = args();
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        source_instance.clone(),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let mask = root.children.get()[0].clone();
    let source = borrow!(mask.sidecar_children)[0].clone();
    let frame = source.children.get()[0].clone();
    let group = frame.children.get()[0].clone();
    let text = group.children.get()[0].clone();
    let canvas = group.children.get()[1].clone();
    for node in [&source, &frame, &group, &text, &canvas] {
        assert!(node.is_render_source());
        assert!(context.get_expanded_node_by_eid(node.id).is_some());
        assert!(context
            .get_elements_beneath_ray(
                Some(node.clone()),
                pax_runtime::api::math::Point2::new(10., 10.),
                false,
                vec![],
                false
            )
            .is_empty());
    }
    let messages = context.take_native_messages();
    assert!(
        messages.iter().all(|message| match message {
            pax_message::NativeMessage::FrameCreate(patch) => patch.id == mask.id.to_u32(),
            pax_message::NativeMessage::FrameUpdate(patch) => patch.id == mask.id.to_u32(),
            _ => false,
        }),
        "source nodes must not create native resources ({} messages)",
        messages.len()
    );

    // Whole-component replacement uses the same source role and balances old
    // native-free descendants, rather than remounting them as visible nodes.
    let old_ids = [frame.id, group.id, text.id, canvas.id];
    source.fully_recreate_with_new_data(source_instance, &context);
    context.drain_node_effects();
    assert!(source.is_render_source());
    assert!(context
        .take_native_messages()
        .iter()
        .all(|message| matches!(
            message,
            pax_message::NativeMessage::FrameUpdate(patch) if patch.id == mask.id.to_u32()
        )));
    for id in old_ids {
        assert!(context.get_expanded_node_by_eid(id).is_none());
    }
    root.recurse_unmount(&context);
    assert!(context.get_expanded_node_by_eid(source.id).is_none());
    let messages = context.take_native_messages();
    assert!(
        messages.iter().all(|message| matches!(
            message,
            pax_message::NativeMessage::FrameDelete(id) if *id == mask.id.to_u32()
        )),
        "source teardown must not delete resources it never created ({} messages)",
        messages.len()
    );
}

#[test]
fn projected_conditional_source_keeps_its_role_and_balances_lifetimes() {
    use pax_runtime::{ConditionalInstance, ConditionalProperties, Slot, SlotInstance};

    let context = context();
    let shown = LocalProperty::new(false);
    let leaf = CountingSource::instantiate(args());
    let mut conditional_args = args();
    let condition = shown.clone();
    conditional_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, _| {
        Some(Rc::new(RefCell::new(
            ConditionalProperties {
                boolean_expression: condition.clone(),
                conditional_branches: Vec::new(),
            }
            .to_pax_any(),
        )))
    }));
    conditional_args.children = Some(RefCell::new(vec![leaf.clone()]));
    let mut slot_args = args();
    slot_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Slot {
                is_remainder: LocalProperty::new(true),
                ..Default::default()
            }
            .to_pax_any(),
        )))
    }));
    let mut source_args = args();
    source_args.children = Some(RefCell::new(vec![ConditionalInstance::instantiate(
        conditional_args,
    )]));
    source_args.component_template = Some(RefCell::new(vec![SlotInstance::instantiate(slot_args)]));
    let mut mask_args = args();
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        ComponentInstance::instantiate(source_args),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let mask = root.children.get()[0].clone();
    let source = borrow!(mask.sidecar_children)[0].clone();
    let slot = source.children.get()[0].clone();
    assert!(slot.children.get().is_empty());
    assert_eq!(leaf.mount_calls.get(), 0);

    shown.set(true);
    root.recurse_update(&context);
    let projected = slot.children.get()[0].clone();
    assert!(projected.is_render_source());
    assert_eq!(leaf.mount_calls.get(), 1);
    shown.set(false);
    root.recurse_update(&context);
    assert!(slot.children.get().is_empty());
    assert_eq!(leaf.unmount_calls.get(), 1);
    assert!(context.get_expanded_node_by_eid(projected.id).is_none());

    shown.set(true);
    root.recurse_update(&context);
    assert!(slot.children.get()[0].is_render_source());
    assert_eq!(leaf.mount_calls.get(), 2);
    root.recurse_unmount(&context);
    assert_eq!(leaf.unmount_calls.get(), 2);
}

impl RenderContext for RecordingRenderer {
    fn is_gpu(&self) -> bool {
        self.capture_enabled
    }
    #[cfg(feature = "3d")]
    fn draw_convex_mesh(&mut self, layer: usize, mesh: pax_runtime_api::mesh3::OpaqueMeshDraw) {
        assert_eq!(self.alpha_source_layer(), Some(layer));
        self.solid_materials.push(mesh.material);
    }
    fn supports_alpha_source_capture(&self) -> bool {
        self.capture_enabled
    }
    fn alpha_source_layer(&self) -> Option<usize> {
        self.capture_stack.last().copied()
    }
    fn begin_alpha_source(
        &mut self,
        layer: usize,
        mapping: Affine,
        inherited_scopes: usize,
        _: f64,
    ) {
        self.captures.push((layer, mapping, inherited_scopes));
        self.capture_stack.push(layer);
    }
    fn end_alpha_source(&mut self, layer: usize) {
        assert_eq!(self.capture_stack.pop(), Some(layer));
    }

    fn save(&mut self, _: usize) {
        self.saves += 1;
    }
    fn restore(&mut self, _: usize) {
        self.restores += 1;
    }
    fn clip(&mut self, _: usize, path: BezPath) {
        self.clips += 1;
        self.last_clip = Some(path);
    }
    fn clip_alpha(&mut self, _: usize, paints: &[AlphaMaskPaint], _: f64) {
        self.alpha_clips.push(paints.to_vec());
    }
    fn layers(&self) -> usize {
        self.layer_count.max(1)
    }
    fn fill_with_opacity(&mut self, layer: usize, path: BezPath, _: &Paint, _: f64) {
        assert_eq!(self.alpha_source_layer(), Some(layer));
        self.fills.push(path);
    }
    fn stroke_with_opacity(&mut self, _: usize, _: BezPath, _: &ResolvedStroke, _: f64) {
        unreachable!()
    }
    fn stroke_with_draw_range_and_material_and_opacity(
        &mut self,
        _: usize,
        _: BezPath,
        _: &ResolvedStroke,
        _: &ResolvedMaterial,
        _: f64,
        _: f64,
        _: f64,
    ) {
        unreachable!()
    }
    fn transform(&mut self, layer: usize, _: Affine) {
        assert_eq!(self.alpha_source_layer(), Some(layer));
    }
    fn load_image(&mut self, _: &str, _: &[u8], _: usize, _: usize) {
        unreachable!()
    }
    fn draw_image_with_opacity(&mut self, _: usize, _: &str, _: Rect, _: f64) {
        unreachable!()
    }
    fn get_image_size(&mut self, _: &str) -> Option<(usize, usize)> {
        unreachable!()
    }
    fn image_loaded(&self, _: &str) -> bool {
        unreachable!()
    }
    fn resize_layers_to(&mut self, _: usize, _: Rc<RefCell<Vec<bool>>>) {}
    fn clear(&mut self, _: usize) {}
    fn flush(&mut self, _: usize, _: Rc<RefCell<Vec<bool>>>) {}
    fn resize(&mut self, _: usize, _: usize) {
        unreachable!()
    }
    fn refresh_layers(&mut self, _: &[usize]) {
        unreachable!()
    }
}

#[test]
fn alpha_render_skips_coverage_and_balances_even_an_empty_mask() {
    for alpha in [true, false] {
        for painted in [true, false] {
            let context = context();
            let mut source = CountingSource::instantiate(args());
            if painted {
                Rc::get_mut(&mut source)
                    .unwrap()
                    .paints
                    .push(AlphaMaskPaint {
                        paint_bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
                        composition: None,
                        path: Rect::new(0.0, 0.0, 20.0, 20.0).to_path(0.1),
                        transform: Affine::IDENTITY,
                        fill: Paint::default(),
                        opacity: 0.5,
                    });
            }
            let mut mask_args = args();
            mask_args.children = Some(RefCell::new(vec![
                CountingSource::instantiate(args()),
                source.clone(),
            ]));
            mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, _| {
                Some(Rc::new(RefCell::new(
                    Mask {
                        alpha: Property::new(alpha),
                        feather: Property::new(6.0),
                    }
                    .to_pax_any(),
                )))
            }));
            let mask = MaskInstance::instantiate(mask_args);
            let mut root_args = args();
            root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
            let root =
                ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
            root.recurse_update(&context);
            let node = root.children.get()[0].clone();
            source.coverage_calls.set(0);
            let mut renderer = RecordingRenderer::default();
            mask.handle_pre_render(&node, &context, &mut renderer);
            mask.handle_post_render(&node, &context, &mut renderer);
            assert_eq!((renderer.saves, renderer.restores), (1, 1));
            if alpha {
                assert_eq!(source.coverage_calls.get(), 0);
                assert_eq!(renderer.clips, 0);
                assert_eq!(renderer.alpha_clips.len(), 1);
                assert_eq!(renderer.alpha_clips[0].len(), usize::from(painted));
                if painted {
                    assert_eq!(renderer.alpha_clips[0][0].opacity, 0.5);
                }
            } else {
                assert_eq!(source.coverage_calls.get(), 2);
                assert_eq!(renderer.clips, 1);
                assert!(renderer.alpha_clips.is_empty());
            }
        }
    }
}

#[test]
fn initially_empty_repeated_mask_invalidates_without_unrelated_input() {
    use pax_language::interpreter::{PaxExpression, PaxIdentifier, PaxPrimary};
    use pax_manifest::ExpressionInfo;
    use pax_runtime::api::{PaxValue, ToPaxValue, Variable};
    use pax_runtime::{RepeatInstance, RepeatProperties};

    let context = context();
    borrow_mut!(context.dirty_canvases).resize(1, false);
    let source = LocalProperty::new(Vec::<usize>::new().to_pax_value());
    let paint_opacity = Property::new(1.0_f64);
    let mut leaf_args = args();
    let paint = paint_opacity.clone();
    leaf_args.properties_scope = PropertiesScopeInit::Factory(Box::new(move |_| {
        [(
            "paint_opacity".to_string(),
            Variable::new_from_typed_property(paint.clone()),
        )]
        .into()
    }));
    let leaf = CountingSource::instantiate(leaf_args);
    let mut repeat_args = args();
    repeat_args.children = Some(RefCell::new(vec![leaf]));
    let repeat_source = source.clone();
    repeat_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, _| {
        Some(Rc::new(RefCell::new(
            RepeatProperties {
                source_expression: repeat_source.clone(),
                iterator_i_symbol: LocalProperty::new(Some("i".to_string())),
                iterator_elem_symbol: LocalProperty::new(Some("item".to_string())),
                repeat_key_expression: Some(ExpressionInfo::new(PaxExpression::Primary(Box::new(
                    PaxPrimary::Identifier(PaxIdentifier::new("item"), Vec::new()),
                )))),
            }
            .to_pax_any(),
        )))
    }));
    let mut mask_args = args();
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        RepeatInstance::instantiate(repeat_args),
    ]));
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                feather: Property::new(6.0),
            }
            .to_pax_any(),
        )))
    }));
    let mask = MaskInstance::instantiate(mask_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    context.drain_node_effects();
    context.clear_all_dirty_canvases();

    source.set(vec![1usize].to_pax_value());
    context.drain_node_effects();
    assert!(
        context.has_canvas_render_work(),
        "first ring must invalidate an initially empty mask"
    );
    context.clear_all_dirty_canvases();

    context.drain_node_effects();
    assert!(
        !context.has_canvas_render_work(),
        "unchanged mask sources must not force continuous redraw"
    );

    // A new descendant's paint can change independently of repeat membership.
    paint_opacity.set(0.25);
    context.drain_node_effects();
    assert!(
        context.has_canvas_render_work(),
        "new mask leaves need paint subscriptions"
    );
    context.clear_all_dirty_canvases();

    let node = root.children.get()[0].clone();
    let repeat = borrow!(node.sidecar_children)[0].clone();
    let leaf = repeat.children.get()[0].clone();
    borrow!(leaf.get_common_properties())
        .opacity
        .set(Some(pax_runtime::api::Opacity::Alpha(0.5.into())));
    context.drain_node_effects();
    assert!(
        context.has_canvas_render_work(),
        "source common opacity must invalidate painted alpha"
    );
    context.clear_all_dirty_canvases();

    source.set(PaxValue::Vec(Vec::new()));
    context.drain_node_effects();
    assert!(
        context.has_canvas_render_work(),
        "last ring removal must clear the retained mask"
    );
    let mut renderer = RecordingRenderer::default();
    mask.handle_pre_render(&node, &context, &mut renderer);
    mask.handle_post_render(&node, &context, &mut renderer);
    assert_eq!(renderer.alpha_clips.len(), 1);
    assert!(renderer.alpha_clips[0].is_empty());
    context.clear_all_dirty_canvases();

    paint_opacity.set(0.75);
    context.drain_node_effects();
    assert!(
        !context.has_canvas_render_work(),
        "retired sources must release their subscriptions"
    );
}

#[test]
fn mask_source_opacity_is_relative_even_when_ancestor_is_zero() {
    let context = context();
    let parent_opacity = LocalProperty::new(Some(0.0.into()));
    let source_opacity = LocalProperty::new(Some(0.5.into()));
    let mut source_args = args();
    let opacity = source_opacity.clone();
    source_args.prototypical_common_properties =
        CommonPropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                opacity: opacity.clone(),
                ..Default::default()
            })))
        }));
    let mut source = CountingSource::instantiate(source_args);
    Rc::get_mut(&mut source)
        .unwrap()
        .paints
        .push(AlphaMaskPaint {
            paint_bounds: Rect::new(0.0, 0.0, 20.0, 20.0),
            composition: None,
            path: Rect::new(0.0, 0.0, 20.0, 20.0).to_path(0.1),
            transform: Affine::IDENTITY,
            fill: Paint::default(),
            opacity: 0.5,
        });
    let mut mask_args = args();
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        source,
    ]));
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                feather: Property::new(0.0),
            }
            .to_pax_any(),
        )))
    }));
    let mask = MaskInstance::instantiate(mask_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
    let opacity = parent_opacity.clone();
    root_args.prototypical_common_properties =
        CommonPropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                opacity: opacity.clone(),
                ..Default::default()
            })))
        }));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    for (parent, source, expected) in [
        (0.0, 0.5, 0.25),
        (0.0, 0.25, 0.125),
        (0.5, 0.25, 0.125),
        (1.0, 0.5, 0.25),
    ] {
        parent_opacity.set(Some(parent.into()));
        source_opacity.set(Some(source.into()));
        root.recurse_update(&context);
        let node = root.children.get()[0].clone();
        let mut renderer = RecordingRenderer::default();
        mask.handle_pre_render(&node, &context, &mut renderer);
        mask.handle_post_render(&node, &context, &mut renderer);
        assert_eq!(renderer.alpha_clips[0][0].opacity, expected);
    }
}

#[test]
fn captured_source_uses_vector_render_hooks_and_source_frame_clips() {
    use crate::core::frame::{Frame, FrameInstance};
    use crate::drawing::rectangle::{Rectangle, RectangleInstance};
    let context = context();
    let mut rect_args = args();
    rect_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Rectangle::default().to_pax_any())))
    }));
    let mut frame_args = args();
    frame_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Frame::default().to_pax_any())))
    }));
    frame_args.children = Some(RefCell::new(vec![RectangleInstance::instantiate(
        rect_args,
    )]));
    let mut mask_args = args();
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                feather: Property::new(0.0),
            }
            .to_pax_any(),
        )))
    }));
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        FrameInstance::instantiate(frame_args),
    ]));
    let mask = MaskInstance::instantiate(mask_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let node = root.children.get()[0].clone();
    let source = borrow!(node.sidecar_children)[0].clone();
    let leaf = source.children.get()[0].clone();
    context.drain_node_effects();
    let geometry = context.canvas_geometry_for_node(&leaf);
    let source_id = leaf.id.to_u32();
    let selected = context
        .canvas_nodes_intersecting(geometry.layer, &[geometry.coverage_bounds.unwrap()])
        .unwrap_or_default();
    assert!(
        !selected.contains(&source_id),
        "detached source geometry must not enter visible replay selection"
    );
    assert_eq!(
        geometry.surface_transform,
        Affine::from(leaf.transform_and_bounds.get().transform)
    );
    leaf.get_common_properties()
        .borrow()
        .width
        .set(Some(pax_runtime::api::Size::Pixels(180.0.into())));
    context.drain_node_effects();
    let resized = context.canvas_geometry_for_node(&leaf);
    assert_eq!(resized.bounds.0, 180.0);
    assert!(!Rc::ptr_eq(&geometry, &resized));
    assert!(Rc::ptr_eq(
        &resized,
        &context.canvas_geometry_for_node(&leaf)
    ));
    let stroke_width = Property::new(pax_runtime::api::Size::Pixels(160.0.into()));
    leaf.with_properties_unwrapped(|properties: &mut Rectangle| {
        properties.stroke.set(vec![Stroke {
            width: stroke_width.clone(),
            ..Default::default()
        }]);
    });
    context.drain_node_effects();
    let stroked = context.canvas_geometry_for_node(&leaf);
    assert!(stroked.local.local_bounds.unwrap().contains((-79.0, 20.0)));
    stroke_width.set(pax_runtime::api::Size::Pixels(800.0.into()));
    assert_eq!(
        leaf.with_properties_unwrapped(|p: &mut Rectangle| p.stroke.get()[0].width_pixels()),
        800.0
    );
    context.drain_node_effects();
    let widened = context.canvas_geometry_for_node(&leaf);
    assert!(!Rc::ptr_eq(&stroked, &widened));
    assert!(!stroked.local.local_bounds.unwrap().contains((-399.0, 20.0)));
    assert!(widened.local.local_bounds.unwrap().contains((-399.0, 20.0)));
    leaf.with_properties_unwrapped(|p: &mut Rectangle| p.stroke.set(Vec::new()));
    context.drain_node_effects();
    context.clear_canvas_node_dirty(&leaf.id);
    let mut renderer = RecordingRenderer {
        capture_enabled: true,
        ..Default::default()
    };
    mask.handle_pre_render(&node, &context, &mut renderer);
    mask.handle_post_render(&node, &context, &mut renderer);
    assert_eq!(
        renderer.fills.len(),
        1,
        "source renders even without a visible-scene dirty flag"
    );
    assert_eq!(
        renderer.clips, 1,
        "source Frame runs its ordinary clip hooks"
    );
    assert_eq!(renderer.captures.len(), 1);
    assert!(
        renderer.alpha_clips.is_empty(),
        "capture must bypass outline extraction"
    );
    assert!(renderer.capture_stack.is_empty());
    assert_eq!(renderer.saves, renderer.restores);
    root.recurse_unmount(&context);
}

fn triangle(width: f64) -> Vec<pax_runtime_api::PathElement> {
    use pax_runtime_api::{PathElement, Size};
    let px = |n: f64| Size::Pixels(n.into());
    vec![
        PathElement::Point(px(0.), px(0.)),
        PathElement::Line,
        PathElement::Point(px(width), px(0.)),
        PathElement::Line,
        PathElement::Point(px(0.), px(12.)),
        PathElement::Close,
    ]
}

fn path_mask(alpha: bool, width: f64) -> (Rc<ComponentInstance>, Rc<MaskInstance>) {
    use crate::drawing::path::{Path, PathInstance};
    use pax_runtime_api::Color;

    let mut path_args = args();
    path_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, _| {
        let path = Path::default();
        path.elements.set(triangle(width));
        path.fill.set(vec![Color::WHITE.into()]);
        Some(Rc::new(RefCell::new(path.to_pax_any())))
    }));
    let mut mask_args = args();
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, _| {
        let mask = Mask::default();
        mask.alpha.set(alpha);
        Some(Rc::new(RefCell::new(mask.to_pax_any())))
    }));
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        PathInstance::instantiate(path_args),
    ]));
    let mask = MaskInstance::instantiate(mask_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
    (ComponentInstance::instantiate(root_args), mask)
}

#[test]
fn hard_mask_repaints_when_only_the_unrounded_clip_changes() {
    use crate::drawing::path::Path;

    let (component, _) = path_mask(false, 20.4998);
    let mut engine = pax_runtime::PaxEngine {
        runtime_context: context(),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    let root = engine.mount_root_component(component);
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.render(&mut renderer);
    let before = renderer.last_clip.take().unwrap();
    let mask = root.children.get()[0].clone();
    let source = mask.sidecar_children.borrow()[0].clone();
    // CountingSource has no draw hook to retire its own initial dirty flag.
    let consumer = mask.children.get()[0].clone();
    engine.runtime_context.clear_canvas_node_dirty(&consumer.id);
    source.with_properties_unwrapped(|p: &mut Path| {
        p.fill.set(vec![pax_runtime_api::Color::BLUE.into()]);
    });
    engine.tick();
    engine.render(&mut renderer);
    assert!(
        renderer.last_clip.is_none(),
        "color leaves coverage unchanged"
    );

    source.with_properties_unwrapped(|p: &mut Path| p.elements.set(triangle(20.5002)));
    let messages = engine.tick();
    assert!(!messages.iter().any(|message| matches!(
        message,
        pax_message::NativeMessage::FrameUpdate(patch) if patch.id == mask.id.to_u32()
    )));
    let after = MaskInstance::resolve_mask_path(&mask).unwrap();
    assert_ne!(before, after);
    assert_eq!(
        bez_path_to_svg_path_data(&before),
        bez_path_to_svg_path_data(&after)
    );
    engine.render(&mut renderer);
    assert_eq!(renderer.last_clip, Some(after));
    engine.unmount();
}

#[test]
fn detached_path_edit_repaints_only_the_mask_consumer_layer() {
    use crate::drawing::path::Path;

    let context = context();
    let (component, mask) = path_mask(true, 20.);
    let root = ExpandedNode::initialize_root(component, &context);
    root.recurse_update(&context);
    let node = root.children.get()[0].clone();
    let consumer = node.children.get()[0].clone();
    let source = node.sidecar_children.borrow()[0].clone();
    assert!(source.is_render_source());
    assert_eq!(source.occlusion.get().render_layer_id, 0);
    // Detached sources keep the default layer even when a scroller owns the content.
    node.occlusion.update(|o| o.render_layer_id = 1);
    consumer.occlusion.update(|o| o.render_layer_id = 1);
    context.dirty_canvases.borrow_mut().resize(2, true);
    context.drain_node_effects();
    let capture = || {
        let mut renderer = RecordingRenderer {
            layer_count: 2,
            capture_enabled: true,
            ..Default::default()
        };
        mask.handle_pre_render(&node, &context, &mut renderer);
        mask.handle_post_render(&node, &context, &mut renderer);
        assert_eq!(renderer.captures.len(), 1);
        assert_eq!(renderer.captures[0].0, 1);
        assert_eq!(renderer.fills.len(), 1);
        renderer.fills[0].bounding_box().width()
    };
    context.clear_all_dirty_canvases();
    context.set_canvas_dirty(1);
    assert_eq!(capture(), 20.);
    context.clear_canvas_node_dirty(&consumer.id);
    context.clear_all_dirty_canvases();

    source.with_properties_unwrapped(|p: &mut Path| p.elements.set(triangle(40.)));
    context.drain_node_effects();
    assert!(context.is_canvas_node_dirty(&consumer.id));
    assert!(context.is_canvas_dirty(&1));
    assert!(!context.is_canvas_dirty(&0));
    assert_eq!(capture(), 40.);
    root.recurse_unmount(&context);
}

#[test]
fn nested_source_changes_invalidate_the_visible_mask_consumer() {
    let context = context();
    let opacity = LocalProperty::new(Some(0.5.into()));
    let mut source_args = args();
    let source_opacity = opacity.clone();
    source_args.prototypical_common_properties =
        CommonPropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                opacity: source_opacity.clone(),
                ..Default::default()
            })))
        }));
    fn alpha_mask_args() -> InstantiationArgs {
        let mut value = args();
        value.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(
                Mask {
                    alpha: Property::new(true),
                    feather: Property::new(0.0),
                }
                .to_pax_any(),
            )))
        }));
        value
    }
    let mut inner = alpha_mask_args();
    inner.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        CountingSource::instantiate(source_args),
    ]));
    let mut outer = alpha_mask_args();
    outer.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        MaskInstance::instantiate(inner),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(outer)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let outer = root.children.get()[0].clone();
    let consumer = outer.children.get()[0].clone();
    let inner = outer.sidecar_children.borrow()[0].clone();
    let inner_content = inner.children.get()[0].clone();
    assert!(inner_content.is_render_source());
    assert_eq!(inner_content.occlusion.get().render_layer_id, 0);
    outer.occlusion.update(|o| o.render_layer_id = 1);
    consumer.occlusion.update(|o| o.render_layer_id = 1);
    context.dirty_canvases.borrow_mut().resize(2, true);
    context.drain_node_effects();
    context.clear_canvas_node_dirty(&consumer.id);
    context.clear_all_dirty_canvases();

    opacity.set(Some(0.25.into()));
    context.drain_node_effects();
    assert!(context.is_canvas_node_dirty(&consumer.id));
    assert!(context.is_canvas_dirty(&1));
    assert!(!context.is_canvas_dirty(&0));
    root.recurse_unmount(&context);
}

#[test]
fn startup_mask_requires_source_but_keeps_offscreen_content_deferred() {
    use pax_runtime::api::{LocalProperty, Size};
    let boxed = |mut args: InstantiationArgs, x: f64| {
        args.prototypical_common_properties =
            CommonPropertiesInit::Factory(Box::new(move |_, _| {
                Some(Rc::new(RefCell::new(CommonProperties {
                    x: LocalProperty::new(Some(Size::Pixels(x.into()))),
                    width: LocalProperty::new(Some(Size::Pixels(100.into()))),
                    height: LocalProperty::new(Some(Size::Pixels(100.into()))),
                    ..Default::default()
                })))
            }));
        args
    };
    let visible = CountingSource::instantiate(boxed(args(), 0.0));
    let cold = CountingSource::instantiate(boxed(args(), 1000.0));
    let source_leaf = CountingSource::instantiate(boxed(args(), 1000.0));
    let mut content = args();
    content.component_template = Some(RefCell::new(vec![visible.clone(), cold.clone()]));
    let mut source = args();
    source.component_template = Some(RefCell::new(vec![source_leaf.clone()]));
    let mut mask_args = boxed(args(), 0.0);
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                ..Default::default()
            }
            .to_pax_any(),
        )))
    }));
    mask_args.children = Some(RefCell::new(vec![
        ComponentInstance::instantiate(content),
        ComponentInstance::instantiate(source),
    ]));
    let mask = MaskInstance::instantiate(mask_args);
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![mask.clone()]));
    let mut engine = pax_runtime::PaxEngine {
        runtime_context: context(),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    engine.enable_resumable_startup();
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    let mut ready = false;
    for _ in 0..2000 {
        engine.service_startup(0.0, || 0.0);
        if engine.accept_startup_measurements() {
            ready = true;
            break;
        }
    }
    assert!(ready);
    assert_eq!(visible.mount_calls.get(), 1);
    assert_eq!(
        cold.mount_calls.get(),
        0,
        "Mask content still uses viewport selection"
    );
    assert_eq!(
        source_leaf.mount_calls.get(),
        1,
        "source descendants are rendering dependencies regardless of their own bounds"
    );
    let node = root.children.get()[0].clone();
    let mut renderer = RecordingRenderer::default();
    mask.handle_pre_render(&node, &engine.runtime_context, &mut renderer);
    mask.handle_post_render(&node, &engine.runtime_context, &mut renderer);
    assert_eq!(
        renderer.alpha_clips.len(),
        1,
        "even an empty source installs an alpha clip on the first presentation"
    );
    assert!(renderer.alpha_clips[0].is_empty());
    assert_eq!((renderer.saves, renderer.restores), (1, 1));
    engine.resume_startup_after_presentation();
    for _ in 0..2000 {
        engine.service_startup(0.0, || 0.0);
        if engine.accept_startup_measurements() {
            engine.resume_startup_after_presentation();
        }
        if !engine.startup_pending() {
            break;
        }
    }
    assert!(!engine.startup_pending());
    assert_eq!(cold.mount_calls.get(), 1);
    engine.unmount();
}

#[test]
fn pending_drawable_retry_restores_ancestor_mask_after_layer_bit_was_cleared() {
    let mut mask_args = args();
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                ..Default::default()
            }
            .to_pax_any(),
        )))
    }));
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        CountingSource::instantiate(args()),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let mut engine = pax_runtime::PaxEngine {
        runtime_context: context(),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.tick();
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.alpha_clips.clear();
    let content = root.children.get()[0].children.get()[0].clone();
    engine.runtime_context.mark_canvas_node_dirty(content.id);
    engine.runtime_context.clear_all_dirty_canvases();
    engine.runtime_context.mark_scene_lighting_dirty();
    engine.render(&mut renderer);
    assert_eq!(renderer.alpha_clips.len(), 1, "a retry must record the ancestor Mask even after the previous presentation cleared its layer bit");
    assert!(renderer.alpha_clips[0].is_empty());
    engine.unmount();
}

#[test]
fn detached_source_changes_invalidate_retained_clip_geometry() {
    let context = context();
    let mut mask_args = args();
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        CountingSource::instantiate(args()),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    context.drain_node_effects();
    let mask = root.children.get()[0].clone();
    let source = mask.sidecar_children.borrow()[0].clone();
    let reconcile = || pax_runtime::engine::occlusion::update_node_occlusion(&root, &context);
    reconcile();
    let initial = context.occlusion_stats().clip_geometry_preparations;
    assert!(initial > 0);
    reconcile();
    assert_eq!(
        context.occlusion_stats().clip_geometry_preparations,
        initial
    );
    source
        .get_common_properties()
        .borrow()
        .width
        .set(Some(pax_runtime_api::Size::Pixels(80.into())));
    context.drain_node_effects();
    reconcile();
    let changed = context.occlusion_stats().clip_geometry_preparations;
    assert!(
        changed > initial,
        "a detached source must invalidate its owner's retained path"
    );
    context.mark_node_clip_dirty(mask.id.to_u32());
    reconcile();
    assert!(context.occlusion_stats().clip_geometry_preparations > changed);
    root.recurse_unmount(&context);
}

#[cfg(feature = "3d")]
#[test]
fn opaque_solid_sources_are_independent_of_consumer_alpha_masks() {
    use crate::drawing::ellipsoid::{Ellipsoid, EllipsoidInstance};
    use pax_runtime::api::Size;
    let context = context();
    let mut solid_args = args();
    solid_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Ellipsoid::default().to_pax_any())))
    }));
    solid_args.prototypical_common_properties = CommonPropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(CommonProperties {
            width: LocalProperty::new(Some(Size::Pixels(80.into()))),
            height: LocalProperty::new(Some(Size::Pixels(60.into()))),
            ..Default::default()
        })))
    }));
    let solid = EllipsoidInstance::instantiate(solid_args);
    let mut mask_args = args();
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                feather: Property::new(0.),
            }
            .to_pax_any(),
        )))
    }));
    mask_args.children = Some(RefCell::new(vec![solid.clone(), solid.clone()]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let mask = root.children.get()[0].clone();
    let content = mask.children.get()[0].clone();
    let source = borrow!(mask.sidecar_children)[0].clone();
    assert!(source.is_render_source());
    assert!(solid.resolve_convex_mesh(&source).is_some());
    assert!(context.canvas_geometry_for_node(&source).solid.is_some());
    assert!(
        solid.resolve_convex_mesh(&content).is_none(),
        "soft-masked solid content remains unsupported"
    );
    // Eligibility is an inherited DAG value: a mask mode change reaches content,
    // while the detached source stays eligible in its independent capture.
    mask.with_properties_unwrapped(|p: &mut Mask| p.alpha.local().set(false));
    context.drain_node_effects();
    assert!(content.permits_opaque_mesh_content());
    assert!(source.permits_opaque_mesh_content());
    mask.with_properties_unwrapped(|p: &mut Mask| p.alpha.local().set(true));
    context.drain_node_effects();
    assert!(!content.permits_opaque_mesh_content());
    assert!(source.permits_opaque_mesh_content());
    context.clear_canvas_node_dirty(&source.id);
    let mut renderer = RecordingRenderer {
        capture_enabled: true,
        ..Default::default()
    };
    borrow!(mask.instance_node).handle_pre_render(&mask, &context, &mut renderer);
    borrow!(mask.instance_node).handle_post_render(&mask, &context, &mut renderer);
    assert_eq!(
        renderer.solid_materials.len(),
        1,
        "source replay is independent of visible-node dirtiness"
    );
    root.recurse_unmount(&context);
}

#[cfg(feature = "3d")]
#[test]
fn detached_solid_paints_follow_nested_edits_and_stack_replacement() {
    use crate::drawing::cuboid_mesh::{CuboidMesh, CuboidMeshInstance};
    use crate::drawing::ellipsoid::{Ellipsoid, EllipsoidInstance};
    use pax_runtime::api::{Fill, Material, Size};

    let context = context();
    let _graph = context.property_graph.enter();
    let solid_args = || {
        let mut props = args();
        props.prototypical_common_properties = CommonPropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                width: LocalProperty::new(Some(Size::Pixels(50.into()))),
                height: LocalProperty::new(Some(Size::Pixels(30.into()))),
                ..Default::default()
            })))
        }));
        props
    };
    let mut cube_args = solid_args();
    cube_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(CuboidMesh::default().to_pax_any())))
    }));
    let cube = CuboidMeshInstance::instantiate(cube_args);
    let mut sphere_args = solid_args();
    sphere_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Ellipsoid::default().to_pax_any())))
    }));
    let sphere = EllipsoidInstance::instantiate(sphere_args);
    let mut source = solid_args();
    source.component_template = Some(RefCell::new(vec![cube.clone(), sphere, cube]));
    let mut mask_args = args();
    mask_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(
            Mask {
                alpha: Property::new(true),
                ..Default::default()
            }
            .to_pax_any(),
        )))
    }));
    mask_args.children = Some(RefCell::new(vec![
        CountingSource::instantiate(args()),
        ComponentInstance::instantiate(source),
    ]));
    let mut root_args = args();
    root_args.component_template = Some(RefCell::new(vec![MaskInstance::instantiate(mask_args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let mask = root.children.get()[0].clone();
    let source = mask.sidecar_children.borrow()[0].clone();
    let nodes = source.children.get();
    let fills = nodes[0].with_properties_unwrapped(|p: &mut CuboidMesh| p.fill.local());
    let sphere_material =
        nodes[1].with_properties_unwrapped(|p: &mut Ellipsoid| p.material.clone());
    let sibling_paint =
        nodes[2].with_properties_unwrapped(|p: &mut CuboidMesh| p.fill.get()[0].material.clone());
    let cube_material = fills.get()[0].material.clone();
    let render = || {
        root.recurse_update(&context);
        let mut recorder = RecordingRenderer {
            capture_enabled: true,
            ..Default::default()
        };
        mask.instance_node
            .borrow()
            .handle_pre_render(&mask, &context, &mut recorder);
        mask.instance_node
            .borrow()
            .handle_post_render(&mask, &context, &mut recorder);
        let mut frost: Vec<_> = recorder
            .solid_materials
            .into_iter()
            .map(|material| match material {
                ResolvedMaterial::Lit(params) => params.frosted,
                ResolvedMaterial::Unlit => -1.,
            })
            .collect();
        frost.sort_by(f64::total_cmp);
        frost
    };
    for (material, value) in [
        (&cube_material, 0.1),
        (&sphere_material, 0.2),
        (&sibling_paint, 0.3),
    ] {
        material.set(Material::frosted(value));
    }
    assert_eq!(render(), [0.1, 0.2, 0.3]);
    assert_eq!(render(), [0.1, 0.2, 0.3]);
    for (material, value) in [(&cube_material, 0.4), (&sphere_material, 0.5)] {
        let Material::Lit(params) = material.get() else {
            panic!("expected lit paint")
        };
        params.frosted.set(value);
    }
    assert_eq!(render(), [0.3, 0.4, 0.5]);
    let replace = Fill {
        material: Property::new(Material::frosted(0.8)),
        ..Default::default()
    };
    fills.set(vec![replace]);
    sphere_material.set(Material::Unlit);
    assert_eq!(render(), [-1., 0.3, 0.8]);
    let Material::Lit(previous) = cube_material.get() else {
        panic!("expected lit paint")
    };
    previous.frosted.set(0.9);
    assert_eq!(render(), [-1., 0.3, 0.8]);
    root.recurse_unmount(&context);
}
