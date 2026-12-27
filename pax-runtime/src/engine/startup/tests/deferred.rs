use super::*;

struct Boundary<const CLIP: bool = false, const SCROLL: bool = false>(crate::BaseInstance);

impl<const CLIP: bool, const SCROLL: bool> InstanceNode for Boundary<CLIP, SCROLL> {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self(crate::BaseInstance::with_authored_children(
            args,
            crate::InstanceFlags {
                invisible_to_slot: false,
                invisible_to_raycasting: true,
                layer: crate::api::Layer::DontCare,
                is_component: false,
                is_slot: false,
            },
        )))
    }

    fn base(&self) -> &crate::BaseInstance {
        &self.0
    }

    fn handle_unmount(&self, owner: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        for child in owner.sidecar_children.take() {
            child.recurse_unmount(ctx);
        }
    }

    fn defers_mount(&self) -> bool {
        true
    }

    fn clips_content(&self, _: &ExpandedNode) -> bool {
        CLIP
    }

    fn scrolls_content(&self, _: &ExpandedNode) -> bool {
        SCROLL
    }

    fn resolve_local_clip_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        use kurbo::Shape;
        CLIP.then(|| {
            let (w, h) = node.presentation_bounds().get();
            kurbo::Rect::new(0., 0., w, h).to_path(0.1)
        })
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.write_str("Deferred")
    }
}

fn boundary(children: Vec<Rc<dyn InstanceNode>>) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    args.children = Some(RefCell::new(children));
    Boundary::<false>::instantiate(args)
}

fn live() -> PaxEngine {
    CALLS.with_borrow_mut(Vec::clear);
    crate::test_support::empty_engine(
        (320., 240.),
        Platform::Web,
        OS::Mac,
        Box::new(|| 10),
        Default::default(),
    )
}

fn step(ctx: &Rc<RuntimeContext>) {
    grant(ctx, 1.);
}

fn grant(ctx: &Rc<RuntimeContext>, units: f64) {
    let _graph = ctx.property_graph.enter();
    let mut time = 0.;
    ctx.service_preparations(units, || {
        time += 1.;
        time
    });
    ctx.drain_node_effects();
}

fn calls(id: u32) -> Vec<&'static str> {
    CALLS.with_borrow(|v| {
        v.iter()
            .filter_map(|(name, n)| (*n == id).then_some(*name))
            .collect()
    })
}

#[test]
fn a_startup_receipt_cannot_open_the_same_node_during_live_preparation() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    ctx.enable_native_staging();
    ctx.configure_visible_groups(true);
    ctx.visible_groups.borrow_mut().first_viewport_published();
    let mixed = || {
        component(vec![
            Output::<true>::instantiate(output_args()),
            Output::<false>::instantiate(output_args()),
        ])
    };
    let root = engine.mount_root_component(component(vec![mixed(), mixed()]));
    engine.tick();
    let page = root.children.get()[1].clone();
    let id = page.id.to_u32();
    let (_, old, _) = ctx
        .ready_visible_groups()
        .into_iter()
        .find(|p| p.0 == id)
        .unwrap();

    // A projected root can return to the same parent with a fresh lifetime.
    root.children
        .set(root.attach_children(vec![], &ctx, &root.parent_frame));
    ctx.prepare_route(&root, &page);
    root.children
        .set(root.attach_children(vec![page.clone()], &ctx, &root.parent_frame));
    engine.set_deferred_mount_budget(1000.);
    engine.tick();
    let (current, publication, _) = ctx.ready_visible_groups().pop().unwrap();
    assert_eq!(current, id);
    assert!(!ctx.open_visible_group(id, old));
    assert!(ctx.open_visible_group(id, publication));
    engine.unmount();
}

#[test]
fn a_conditional_within_a_preparation_has_one_publication() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    ctx.enable_native_staging();
    ctx.configure_visible_groups(true);
    ctx.visible_groups.borrow_mut().first_viewport_published();
    let branch = when_true(
        pax_runtime_api::LocalProperty::new(true),
        boundary(vec![
            Output::<true>::instantiate(output_args()),
            Output::<false>::instantiate(output_args()),
        ]),
    );
    let root = engine.mount_root_component(component(vec![boundary(vec![branch])]));
    engine.set_deferred_mount_budget(1000.);
    engine.tick();
    let group = root.children.get()[0].clone();
    let mut ready = ctx.ready_visible_groups();
    assert_eq!(
        ready.len(),
        1,
        "the live group owns all its mixed content: {ready:?}"
    );
    let (id, publication, resources) = ready.pop().unwrap();
    assert_eq!(group.id.to_u32(), id);
    assert_eq!(resources.len(), 1);
    assert!(ctx.open_visible_group(id, publication));
    engine.set_deferred_mount_budget(1000.);
    engine.tick();
    assert!(!group.is_preparing());
    assert!(ctx.ready_visible_groups().is_empty());
    engine.unmount();
}

#[test]
fn single_child_subtree_yields_without_replaying_handlers_or_hiding_siblings() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![
        component(vec![]),
        boundary(vec![component(vec![component(vec![])])]),
    ]));
    let group = root.mounted_children.borrow()[1].clone();
    let sibling = root.mounted_children.borrow()[0].clone();
    assert!(group.is_preparing());
    assert_eq!(root.presentation_children(&ctx).len(), 1);
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    assert_eq!(group.attached.get(), 0);
    step(&ctx);
    assert_eq!(group.attached.get(), 1);
    let child = group.mounted_children.borrow()[0].clone();
    assert_eq!(child.attached.get(), 0);
    let mut steps = 0;
    while group.is_preparing() {
        assert!(steps < 30);
        assert_eq!(root.presentation_children(&ctx).len(), 1);
        engine.set_deferred_mount_budget(0.);
        engine.tick();
        step(&ctx);
        steps += 1;
    }
    assert!(steps >= 5);
    assert_eq!(
        calls(sibling.id.0).iter().filter(|&&k| k == "tick").count(),
        1 + steps
    );
    assert_eq!(root.presentation_children(&ctx).len(), 2);
    assert_eq!(calls(child.id.0), ["mount", "tick", "pre_render"]);
    engine.tick();
    assert_eq!(
        calls(child.id.0),
        ["mount", "tick", "pre_render", "tick", "pre_render"]
    );
    engine.unmount();
    assert!(calls(child.id.0).ends_with(&["pre_unmount", "unmount"]));
}

#[test]
fn replacing_a_pending_owner_drops_unattached_work_and_balances_its_mounted_prefix() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let template = component(vec![boundary(vec![component(vec![component(vec![])])])]);
    let root = engine.mount_root_component(template.clone());
    let group = root.mounted_children.borrow()[0].clone();
    ctx.drain_node_effects();
    step(&ctx);
    step(&ctx);
    let child = group.mounted_children.borrow()[0].clone();
    let grandchild = child.mounted_children.borrow()[0].clone();
    assert_eq!(calls(child.id.0), ["mount"]);
    engine.unmount();
    assert_eq!(calls(child.id.0), ["mount", "pre_unmount", "unmount"]);
    assert!(calls(grandchild.id.0).is_empty());
    let next = engine.mount_root_component(template);
    engine.set_deferred_mount_budget(100.);
    engine.tick();
    assert_eq!(next.presentation_children(&ctx).len(), 1);
    assert_eq!(calls(child.id.0).len(), 3);
    assert!(calls(grandchild.id.0).is_empty());
}

#[test]
fn independent_work_rotates_and_nested_content_cannot_open_ahead_of_its_owner() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![
        boundary(vec![component(vec![component(vec![])])]),
        boundary(vec![boundary(vec![])]),
    ]));
    let a = root.mounted_children.borrow()[0].clone();
    let b = root.mounted_children.borrow()[1].clone();
    ctx.drain_node_effects();
    step(&ctx);
    step(&ctx);
    assert_eq!((a.attached.get(), b.attached.get()), (1, 1));
    let nested = b.mounted_children.borrow()[0].clone();
    for _ in 0..32 {
        assert!(!b.is_preparing() || nested.is_preparing());
        step(&ctx);
    }
    assert!(!a.is_preparing() && !b.is_preparing() && !nested.is_preparing());
}

#[test]
fn wide_static_lists_attach_once_after_bounded_construction() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let children = (0..12)
        .map(|_| component(vec![]) as Rc<dyn InstanceNode>)
        .collect();
    let root = engine.mount_root_component(component(vec![boundary(children)]));
    let group = root.mounted_children.borrow()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..13 {
        step(&ctx);
        assert!(group.children.get().is_empty());
        assert!(root.presentation_children(&ctx).is_empty());
    }
    step(&ctx);
    assert_eq!(group.children.get().len(), 12);
    assert!(group.children.get().iter().all(|n| n.attached.get() == 0));
    engine.set_deferred_mount_budget(1_000.);
    engine.tick();
    assert!(!group.is_preparing());
    for n in group.children.get() {
        assert_eq!(calls(n.id.0), ["mount", "tick", "pre_render"]);
    }
}

#[test]
fn a_superseded_conditional_prefix_does_not_attach() {
    use pax_runtime_api::{pax_value::ToFromPaxAny, LocalProperty};
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let selected = LocalProperty::new(true);
    let test = selected.clone();
    let mut args = output_args();
    args.children = Some(RefCell::new(
        (0..9)
            .map(|_| component(vec![]) as Rc<dyn InstanceNode>)
            .collect(),
    ));
    args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                crate::ConditionalProperties {
                    boolean_expression: test.clone(),
                    conditional_branches: vec![test.clone(), LocalProperty::new(true)],
                }
                .to_pax_any(),
            ))
        })
    }));
    let branch =
        crate::ConditionalInstance::instantiate_with_branch_child_ranges(args, vec![0..7, 7..9]);
    let root = engine.mount_root_component(component(vec![boundary(vec![branch])]));
    let group = root.mounted_children.borrow()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..6 {
        step(&ctx);
    }
    let branch = group.children.get()[0].clone();
    assert!(branch.children.get().is_empty());
    selected.set(false);
    engine.set_deferred_mount_budget(1_000.);
    engine.tick();
    assert_eq!(branch.children.get().len(), 2);
    assert!(!group.is_preparing());
    CALLS.with_borrow(|calls| assert_eq!(calls.iter().filter(|(k, _)| *k == "mount").count(), 3));
}

#[test]
fn repeat_rechecks_latest_keys_and_identifiers_before_publishing() {
    use pax_runtime_api::{pax_value::ToFromPaxAny, LocalProperty};
    for keyed in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let values = |items: &[&str]| {
            PaxValue::Vec(
                items
                    .iter()
                    .map(|s| PaxValue::String(s.to_string()))
                    .collect(),
            )
        };
        let source = LocalProperty::new(values(&["a", "b", "c", "d", "e", "f", "g"]));
        let rows = source.clone();
        let key =
            pax_manifest::ExpressionInfo::new(pax_language::parse_pax_expression("item").unwrap());
        let mut args = output_args();
        args.children = Some(RefCell::new(vec![component(vec![])]));
        args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(
                    crate::RepeatProperties {
                        source_expression: rows.clone(),
                        iterator_i_symbol: LocalProperty::new(Some("i".into())),
                        iterator_elem_symbol: LocalProperty::new(Some("item".into())),
                        repeat_key_expression: keyed.then(|| key.clone()),
                    }
                    .to_pax_any(),
                ))
            })
        }));
        let repeat = crate::RepeatInstance::instantiate(args);
        let root = engine.mount_root_component(component(vec![boundary(vec![repeat])]));
        let group = root.mounted_children.borrow()[0].clone();
        use crate::engine::deferred::PreparationState::*;
        let watched = ctx.observe_preparation(&group, 10).unwrap();
        let mut previous = 0.;
        ctx.drain_node_effects();
        for _ in 0..6 {
            step(&ctx);
        }
        let repeat = group.children.get()[0].clone();
        assert!(repeat.children.get().is_empty());
        // Data can keep arriving more frequently than the scheduler grants a
        // unit of work. A reset on every update would starve this boundary.
        for frame in 0..20 {
            source.set(values(&["d", "b", &format!("frame-{frame}")]));
            ctx.drain_node_effects();
            step(&ctx);
            let Preparing(estimate) = watched.sample() else {
                panic!("early repeat publication")
            };
            let current = estimate.unwrap_or_default();
            assert!(current >= previous && current < 100.);
            previous = current;
            if !repeat.children.get().is_empty() {
                break;
            }
        }
        assert_eq!(repeat.children.get().len(), 3);
        source.set(values(&["d", "b", "z"]));
        engine.set_deferred_mount_budget(1_000.);
        engine.tick();
        assert!(!group.is_preparing());
        assert_eq!(watched.sample(), Ready);
        let shown = repeat.children.get();
        assert_eq!(shown.len(), 3);
        for child in &shown {
            assert_eq!(calls(child.id.0), ["mount", "tick", "pre_render"]);
        }
        if keyed {
            let key = shown[0]
                .stack
                .resolve_symbol_as_erased_property("@repeat_key")
                .unwrap();
            assert_eq!(
                LocalProperty::<String>::new_from_untyped(key).get(),
                "string:d"
            );
        }
        source.set(values(&["z", "d", "b"]));
        engine.tick();
        let first = repeat.children.get()[0].clone();
        assert_eq!(first.id, shown[if keyed { 2 } else { 0 }].id);
        let item = first
            .stack
            .resolve_symbol_as_erased_property("item")
            .unwrap();
        assert_eq!(
            LocalProperty::<PaxValue>::new_from_untyped(item).get(),
            PaxValue::String("z".into())
        );
    }
}

#[test]
fn independent_offscreen_work_follows_the_visible_handoff_unless_a_resize_promotes_it() {
    for resize in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let root = engine.mount_root_component(component(vec![boundary(vec![
            box_at(680., vec![component(vec![])]),
            box_at(12., vec![]),
        ])]));
        let group = root.children.get()[0].clone();
        ctx.drain_node_effects();
        for _ in 0..40 {
            step(&ctx);
            if group
                .children
                .read(|v| v.len() == 2 && v[1].attached.get() != 0)
            {
                break;
            }
        }
        let cells = group.children.get();
        assert_eq!(cells[0].attached.get(), 0);
        assert_eq!(cells[1].attached.get(), 1);
        if resize {
            engine.set_viewport_size((800., 240.));
        }
        for _ in 0..50 {
            if !group.is_preparing() {
                break;
            }
            step(&ctx);
        }
        assert!(!group.is_preparing());
        assert_eq!(
            group.presentation_children(&ctx).len(),
            if resize { 2 } else { 1 }
        );
        assert_eq!(cells[0].is_preparing(), !resize);
        assert!(!cells[1].is_preparing());
        for _ in 0..50 {
            if !ctx.has_deferred_mounts() {
                break;
            }
            step(&ctx);
        }
        assert_eq!(group.presentation_children(&ctx).len(), 2);
        assert_eq!(calls(cells[0].id.0), ["mount", "tick", "pre_render"]);
        assert!(!ctx.has_deferred_mounts());
    }
}

#[test]
fn lighting_in_a_pending_group_invalidates_existing_layers_at_handoff() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![
        Output::<false>::instantiate(output_args()),
        boundary(vec![Output::<false, true>::instantiate(output_args())]),
    ]));
    let group = root.children.get()[1].clone();
    ctx.drain_node_effects();
    for _ in 0..40 {
        // A host can draw the existing scene between any two grants.
        assert!(ctx.collect_scene_lighting_for_layer(0).lights.is_empty());
        ctx.take_scene_lighting_dirty();
        step(&ctx);
        if !group.is_preparing() {
            break;
        }
    }
    assert!(!group.is_preparing());
    assert!(ctx.take_scene_lighting_dirty());
    assert_eq!(ctx.collect_scene_lighting_for_layer(0).lights.len(), 1);
    engine.unmount();
}

#[test]
fn settling_effects_cannot_skip_the_next_unmounted_row() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    // Same priority throughout, so a discovery turn cannot change FIFO order.
    let rows = (0..80)
        .map(|i| box_at(1000. + i as f64 * 120., vec![]) as Rc<dyn InstanceNode>)
        .collect();
    let root = engine.mount_root_component(component(vec![boundary(rows)]));
    let frame = root.children.get()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..200 {
        step(&ctx);
        if !frame.is_preparing() {
            break;
        }
    }
    assert!(!frame.is_preparing());
    let rows = frame.children.get();
    assert_eq!(rows[0].attached.get(), 0);
    // A batch of effects from the preceding cell is not a turn for this
    // not-yet-attached row. Skipping it sends it behind the entire catalog.
    let signal = pax_runtime_api::LocalProperty::new(0);
    let _effect = ctx.register_node_effect(root.id, &[signal.untyped()], || {});
    ctx.drain_node_effects();
    signal.set(1);
    assert!(pax_runtime_api::properties::pending_effect_count() > 0);
    step(&ctx);
    assert_eq!(rows[0].attached.get(), 0);
    step(&ctx);
    assert_eq!(rows[0].attached.get(), 1);
    assert_eq!(rows[1].attached.get(), 0);
    engine.unmount();
}

#[test]
fn a_visible_panel_gets_the_rest_of_each_grant_without_starving_a_distant_list() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let distant = (0..32)
        .map(|_| box_at(4000., vec![]) as Rc<dyn InstanceNode>)
        .collect();
    let visible = (0..256)
        .map(|_| component(vec![]) as Rc<dyn InstanceNode>)
        .collect();
    let page = engine.mount_root_component(component(vec![boundary(distant), boundary(visible)]));
    let list = page.mounted_children.borrow()[0].clone();
    let panel = page.mounted_children.borrow()[1].clone();
    ctx.drain_node_effects();
    for _ in 0..300 {
        if !list.is_preparing() {
            break;
        }
        step(&ctx);
    }
    assert!(!list.is_preparing());
    let rows = list.children.get();
    let started = || rows.iter().filter(|row| row.attached.get() != 0).count();
    let before = started();
    for _ in 0..12 {
        let previous = started();
        grant(&ctx, 24.);
        assert!(panel.is_preparing());
        assert!(
            started() <= previous + 1,
            "distant starts in one grant: {}",
            started() - previous
        );
    }
    assert!(started() > before);
    engine.unmount();
}

#[test]
fn scrolling_past_an_unmounted_catalog_promotes_the_new_viewport() {
    scroll_catalog(true);
    scroll_catalog(false);
}

fn scroll_catalog(delegated: bool) {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let x = |i: usize| 1000. + i as f64 * 1000.;
    let rows = (0..80)
        .map(|i| box_at(x(i), vec![component(vec![])]) as Rc<dyn InstanceNode>)
        .collect();
    let mut args = output_args();
    args.children = Some(RefCell::new(rows));
    let catalog = Boundary::<true, true>::instantiate(args);
    let page = engine.mount_root_component(component(vec![catalog]));
    let frame = page.children.get()[0].clone();
    let id = frame.id.to_u32();
    if delegated {
        ctx.set_root_scroller_id(Some(id));
    }
    let scroll = |offset| {
        if delegated {
            ctx.set_visual_viewport_state(crate::VisualViewportState {
                width: 320.,
                height: 240.,
                page_scroll_x: offset,
                ..Default::default()
            });
        } else {
            ctx.set_scroller_surface_state(
                id,
                crate::ScrollerSurfaceState {
                    scroll_x: offset,
                    presentation_scroll_x: offset,
                    viewport_width: 320.,
                    viewport_height: 240.,
                    content_width: x(80),
                    content_height: 240.,
                    clip_content: true,
                    ..Default::default()
                },
            );
        }
    };
    scroll(0.);
    ctx.drain_node_effects();
    for _ in 0..250 {
        if !frame.is_preparing() {
            break;
        }
        step(&ctx);
    }
    assert!(!frame.is_preparing());
    let cells = frame.children.get();
    // The spatial queue must discover the visible cell before paying to
    // initialize every sibling. Repeat with the direction reversed.
    for index in [79, 46] {
        scroll(x(index));
        for _ in 0..36 {
            if !cells[index].is_preparing() {
                break;
            }
            step(&ctx);
        }
        assert!(
            !cells[index].is_preparing(),
            "row {index} still waiting, delegated={delegated}"
        );
        assert_eq!(calls(cells[index].id.0), ["mount", "tick", "pre_render"]);
        assert!(cells[45].is_preparing());
    }
    for _ in 0..2500 {
        if !ctx.has_deferred_work() {
            break;
        }
        step(&ctx);
    }
    assert!(!ctx.has_deferred_work());
    for row in cells {
        assert_eq!(calls(row.id.0), ["mount", "tick", "pre_render"]);
    }
    engine.unmount();
}

#[test]
fn a_nearby_row_at_the_end_of_the_list_starts_before_the_distant_catalog() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let mut rows: Vec<Rc<dyn InstanceNode>> = (0..80)
        .map(|i| box_at(1000. + i as f64 * 120., vec![]) as Rc<dyn InstanceNode>)
        .collect();
    // The next shelf is outside a static host frame. It still needs a
    // preparation margin before a nested scroll brings it into the frame.
    rows.push(box_at(350., vec![component(vec![])]));
    let mut clipped = output_args();
    clipped.children = Some(RefCell::new(rows));
    let page = engine.mount_root_component(component(vec![Boundary::<true>::instantiate(clipped)]));
    let frame = page.children.get()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..200 {
        step(&ctx);
        if !frame.is_preparing() {
            break;
        }
    }
    assert!(!frame.is_preparing());
    let rows = frame.children.get();
    for _ in 0..16 {
        step(&ctx);
    }
    assert!(!rows[80].is_preparing());
    assert!(rows[79].is_preparing());
    engine.unmount();
}

#[test]
fn nearby_work_beyond_a_narrow_visible_clip_keeps_its_viewport_margin() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let mut frame = output_args();
    frame.children = Some(RefCell::new(vec![
        box_at(4000., vec![component(vec![])]),
        box_at(60., vec![component(vec![])]),
        box_at(0., vec![]),
    ]));
    let root = engine.mount_root_component(component(vec![Boundary::<true>::instantiate(frame)]));
    let frame = root.children.get()[0].clone();
    // Only 20px of this 320px-wide clip intersect the viewport. The second
    // cell is just 40px past the right edge and inside its parent's clip.
    frame
        .get_common_properties()
        .borrow()
        .x
        .set(Some(pax_runtime_api::Size::Pixels(300.into())));
    ctx.drain_node_effects();
    for _ in 0..100 {
        step(&ctx);
        if !frame.is_preparing() && !frame.children.get()[1].is_preparing() {
            break;
        }
    }
    let cells = frame.children.get();
    assert!(!cells[1].is_preparing());
    assert!(cells[0].is_preparing());
    engine.unmount();
}

#[test]
fn one_nearby_shelf_can_finish_without_first_building_all_its_neighbors() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let rows = [330., 440., 550., 4000.]
        .into_iter()
        .map(|x| {
            let children = (0..24)
                .map(|_| component(vec![]) as Rc<dyn InstanceNode>)
                .collect();
            box_at(x, children) as Rc<dyn InstanceNode>
        })
        .collect();
    let page = engine.mount_root_component(component(vec![boundary(rows)]));
    let frame = page.mounted_children.borrow()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..50 {
        if !frame.is_preparing() {
            break;
        }
        step(&ctx);
    }
    let shelves = frame.children.get();
    for _ in 0..500 {
        if !shelves[0].is_preparing() {
            break;
        }
        step(&ctx);
    }
    assert!(!shelves[0].is_preparing());
    for shelf in &shelves[1..] {
        assert_eq!(shelf.attached.get(), 1, "other rows must get turns too");
        assert!(shelf.is_preparing());
        let cards = shelf.mounted_children.borrow();
        assert!(
            cards.iter().filter(|n| n.attached.get() != 0).count() < 24,
            "preparing the first shelf should not require mounting every other card"
        );
    }
    for _ in 0..1_000 {
        if !ctx.has_deferred_work() {
            break;
        }
        step(&ctx);
    }
    assert!(!ctx.has_deferred_work());
    for shelf in &shelves {
        assert_eq!(shelf.mounted_children.borrow().len(), 24);
        assert_eq!(calls(shelf.id.0), ["mount", "tick", "pre_render"]);
    }
}

#[test]
fn nearby_rows_overtake_distant_work_after_the_first_display() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let page = engine.mount_root_component(component(vec![boundary(vec![
        box_at(4000., vec![component(vec![])]),
        box_at(360., vec![component(vec![])]),
        box_at(10., vec![]),
    ])]));
    let group = page.children.get()[0].clone();
    ctx.drain_node_effects();
    for _ in 0..40 {
        if !group.is_preparing() {
            break;
        }
        step(&ctx);
    }
    let cells = group.children.get();
    assert_eq!(group.presentation_children(&ctx).len(), 1);
    for _ in 0..60 {
        if !cells[1].is_preparing() {
            break;
        }
        step(&ctx);
    }
    assert!(!cells[1].is_preparing());
    assert!(cells[0].is_preparing());
    for _ in 0..40 {
        if !ctx.has_deferred_work() {
            break;
        }
        step(&ctx);
    }
    assert_eq!(group.presentation_children(&ctx).len(), 3);
    assert_eq!(calls(cells[0].id.0), ["mount", "tick", "pre_render"]);
    engine.unmount();
}

#[test]
fn a_rescued_shell_restarts_unseen_work_and_keeps_its_attachment() {
    for units in [0, 2] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let root = engine.mount_root_component(component(vec![boundary(vec![component(vec![])])]));
        let pane = root.children.get()[0].clone();
        let initial = pane.preparing.get().unwrap();
        ctx.drain_node_effects();
        for _ in 0..units {
            step(&ctx);
        }
        let previous = pane.children.get().first().cloned();
        root.start_exit_transition_tree(&ctx);
        assert!(!ctx.has_deferred_mounts());
        assert_eq!(pane.attached.get(), 0);
        assert!(root.presentation_children(&ctx).is_empty());
        if let Some(first) = &previous {
            assert_eq!(calls(first.id.0), ["mount", "pre_unmount", "unmount"]);
        }
        root.start_enter_transition_tree(&ctx);
        assert_ne!(pane.preparing.get().unwrap(), initial);
        assert!(root.presentation_children(&ctx).is_empty());
        engine.set_deferred_mount_budget(1000.);
        engine.tick();
        assert_eq!(root.presentation_children(&ctx)[0].id, pane.id);
        assert_eq!(pane.presentation_bounds().get(), (320., 240.));
        let new = pane.children.get()[0].clone();
        assert_eq!(calls(new.id.0), ["mount", "tick", "pre_render"]);
        engine.unmount();
        assert_eq!(
            calls(new.id.0),
            ["mount", "tick", "pre_render", "pre_unmount", "unmount"]
        );
    }
}

#[test]
fn route_exit_cancels_hidden_work_immediately_but_releases_its_bindings_in_turns() {
    for deferred in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let page = engine.mount_root_component(component(vec![component(vec![boundary(vec![
            component(vec![]),
        ])])]));
        page.deferred_route.set(deferred);
        engine.set_deferred_mount_budget(0.);
        engine.tick();
        step(&ctx);
        step(&ctx);
        let section = page.mounted_children.borrow()[0].clone();
        let pane = section.mounted_children.borrow()[0].clone();
        let leaf = pane.mounted_children.borrow()[0].clone();
        assert!(leaf.is_preparing());
        let old = Rc::downgrade(&leaf.properties.borrow());
        let scope = leaf.get_node_context(&ctx).async_scope().unwrap();
        page.start_exit_transition_tree(&ctx);
        assert!(!ctx.has_deferred_mounts());
        assert!(scope.is_closed());
        assert_eq!(calls(leaf.id.0), ["mount", "pre_unmount", "unmount"]);
        assert_eq!(old.upgrade().is_some(), deferred);
        assert_eq!(ctx.has_deferred_work(), deferred);

        // Rescue before the retirement queue runs. New children cannot inherit
        // a pending listener, measurement or destructor from the old lifetime.
        page.start_enter_transition_tree(&ctx);
        engine.set_deferred_mount_budget(1000.);
        engine.tick();
        assert!(!ctx.has_deferred_work());
        assert!(old.upgrade().is_none());
        let replacement = pane.mounted_children.borrow()[0].clone();
        assert_eq!(calls(replacement.id.0), ["mount", "tick", "pre_render"]);
        engine.unmount();
    }
}

#[test]
fn replacement_while_mounted_rejects_the_old_cursor_and_restarts_lifecycle() {
    for replace_boundary in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let root = engine.mount_root_component(component(vec![boundary(vec![component(vec![
            component(vec![]),
            component(vec![]),
        ])])]));
        let pane = root.children.get()[0].clone();
        ctx.drain_node_effects();
        step(&ctx);
        step(&ctx);
        let child = pane.children.get()[0].clone();
        assert_eq!(calls(child.id.0), ["mount"]);
        if replace_boundary {
            pane.fully_recreate_with_new_data(boundary(vec![component(vec![])]), &ctx);
        } else {
            child.fully_recreate_with_new_data(component(vec![component(vec![])]), &ctx);
        }
        assert_eq!(calls(child.id.0), ["mount", "pre_unmount", "unmount"]);
        assert!(root.presentation_children(&ctx).is_empty());
        assert!(ctx.has_deferred_mounts());
        engine.set_deferred_mount_budget(1000.);
        engine.tick();
        assert!(!ctx.has_deferred_mounts());
        let replacement = root.presentation_children(&ctx)[0].children.get()[0].clone();
        if replace_boundary {
            assert_ne!(replacement.id, child.id);
            assert_eq!(calls(replacement.id.0), ["mount", "tick", "pre_render"]);
        } else {
            assert_eq!(child.children.get().len(), 1);
            assert_eq!(
                calls(child.id.0),
                [
                    "mount",
                    "pre_unmount",
                    "unmount",
                    "mount",
                    "tick",
                    "pre_render"
                ]
            );
        }
    }
}

#[test]
fn opening_a_live_drawer_does_not_join_other_background_admissions() {
    use pax_runtime_api::{pax_value::ToFromPaxAny, LocalProperty};

    for indexed in [false, true] {
        let mut engine = new_engine();
        let ctx = Rc::clone(&engine.runtime_context);
        let _graph = ctx.property_graph.enter();
        let open = LocalProperty::new(false);
        let selected = open.clone();
        let mut args = output_args();
        args.children = Some(RefCell::new(vec![
            component(vec![]),
            boundary(vec![component(vec![])]),
        ]));
        args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(
                    crate::ConditionalProperties {
                        boolean_expression: selected.clone(),
                        conditional_branches: vec![],
                    }
                    .to_pax_any(),
                ))
            })
        }));
        let root = engine.mount_root_component(component(vec![
            box_at(0., vec![]),
            box_at(1200., vec![crate::ConditionalInstance::instantiate(args)]),
            box_at(2400., vec![component(vec![])]),
        ]));
        assert!(reach_checkpoint(&mut engine).pending);
        assert!(engine.begin_background_mounting());
        if indexed {
            engine.enable_indexed_mounts(0.);
            engine.observe_mount_hosts(0., [0., 0., 320., 240.], &Default::default(), &[], 250.);
        }
        engine.publish_presentation();
        let owner = root.children.get()[1].clone();
        let mut found = None;
        for _ in 0..60 {
            assert!(engine.service_background_mounts(0., || 0.));
            engine.tick();
            if owner.attached.get() > 0 {
                if let Some(n) = owner
                    .children
                    .get()
                    .first()
                    .filter(|n| n.attached.get() > 0)
                {
                    found = Some(n.clone());
                    break;
                }
            }
        }
        let conditional = found.unwrap();
        assert!(conditional.children.get().is_empty());
        assert!(engine.startup_pending());
        let queued = engine.background_counts();
        open.set(true);
        engine.set_deferred_mount_budget(0.);
        engine.tick();
        let children = conditional.children.get();
        assert_eq!(children.len(), 2);
        assert_eq!(
            children[0].attached.get(),
            1,
            "live controls mount synchronously"
        );
        assert!(children[1].is_preparing());
        engine.set_deferred_mount_budget(1_000.);
        engine.tick();
        assert_eq!(children[1].attached.get(), 1);
        assert!(!children[1].is_preparing());
        assert_eq!(engine.background_counts(), queued);
    }
}

#[test]
fn a_staged_scroller_does_not_rebuild_displayed_coverage() {
    use crate::properties::ScrollerSurfaceState;

    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![
        box_at(0., vec![]),
        boundary(vec![component(vec![])]),
    ]));
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    step(&ctx);
    step(&ctx);
    let boundary = root.mounted_children.borrow()[1].clone();
    let child = boundary.mounted_children.borrow()[0].clone();
    assert!(child.is_preparing() && child.attached.get() == 1);
    let id = child.id.to_u32();
    let displayed = root.mounted_children.borrow()[0].id.to_u32();
    ctx.set_root_scroller_id(Some(displayed));
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    let before = ctx.occlusion_stats();
    ctx.set_root_scroller_id(Some(id));
    ctx.set_scroller_surface_state(
        id,
        ScrollerSurfaceState {
            viewport_width: 160.,
            viewport_height: 120.,
            content_width: 160.,
            content_height: 400.,
            clip_content: true,
            ..Default::default()
        },
    );
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    ctx.update_scroller_surface_scroll(id, 0., 50., 0., 50.);
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    assert_eq!(ctx.get_scroller_surface_state(id).unwrap().scroll_y, 50.);
    assert_eq!(before.rebuilds, ctx.occlusion_stats().rebuilds);
    assert_eq!(
        before.structural_reconciliations,
        ctx.occlusion_stats().structural_reconciliations
    );
    assert_eq!(ctx.get_root_scroller_id(), Some(displayed));
    for _ in 0..20 {
        if !child.is_preparing() {
            break;
        }
        step(&ctx);
    }
    assert_eq!(ctx.get_root_scroller_id(), Some(id));
    engine.unmount();
}

#[test]
fn route_retirement_preserves_hooks_and_stops_effects_before_storage_drains() {
    use pax_runtime_api::LocalProperty;
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let root = engine.mount_root_component(component(vec![component(vec![
        component(vec![]),
        component(vec![]),
    ])]));
    engine.tick();
    let branch = root.mounted_children.borrow()[0].clone();
    branch.deferred_route.set(true);
    let leaves = branch.mounted_children.borrow().clone();
    let target = &leaves[0];
    let others = &leaves[1];
    let scope = target.get_node_context(&ctx).async_scope().unwrap();
    let signal = LocalProperty::new(1);
    let seen = Rc::new(std::cell::Cell::new(0));
    let n = seen.clone();
    target
        .get_node_context(&ctx)
        .watch(&signal, move |_, v| n.set(v));
    // An engine listener can have an independent strong handle and queued work.
    let internal = Rc::new(std::cell::Cell::new(0));
    let n = internal.clone();
    let listener = target.with_binding_scope(|| {
        ctx.register_node_effect(target.id, &[signal.untyped()], move || n.set(n.get() + 1))
    });
    ctx.drain_node_effects();
    assert_eq!((seen.get(), internal.get()), (1, 1));
    let old = Rc::downgrade(&target.properties.borrow());
    let last = Rc::downgrade(&branch.properties.borrow());
    signal.set(2);
    CALLS.with_borrow_mut(Vec::clear);
    root.children
        .set(root.attach_children(vec![], &ctx, &root.parent_frame));
    assert_eq!(branch.attached.get(), 0);
    assert!(ctx.get_expanded_node_by_eid(target.id).is_none());
    assert!(scope.is_closed());
    assert!(old.upgrade().is_some() && last.upgrade().is_some());
    assert!(!ctx.has_deferred_mounts() && ctx.has_deferred_work());
    assert_eq!(
        CALLS.with_borrow(Clone::clone),
        [
            ("pre_unmount", branch.id.0),
            ("pre_unmount", target.id.0),
            ("unmount", target.id.0),
            ("pre_unmount", others.id.0),
            ("unmount", others.id.0),
            ("unmount", branch.id.0)
        ]
    );
    ctx.drain_node_effects();
    assert_eq!((seen.get(), internal.get()), (1, 1));
    drop(listener);
    step(&ctx);
    assert!(old.upgrade().is_none());
    assert!(last.upgrade().is_some());
    engine.unmount();
    assert!(!ctx.has_deferred_work());
    assert!(last.upgrade().is_none());
}

#[test]
fn a_retiring_route_releases_its_auxiliary_children_on_the_same_queue() {
    for deferred in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let root = engine.mount_root_component(component(vec![boundary(vec![])]));
        engine.set_deferred_mount_budget(1000.);
        engine.tick();
        let page = root.children.get()[0].clone();
        page.deferred_route.set(deferred);
        // ImportSettings owns detached providers. Mask sources have a normal
        // mounted lifetime. Both are removed by their owner's unmount handler.
        let children = page.create_children_detached(
            (0..2).map(|_| {
                (
                    component(vec![]) as Rc<dyn InstanceNode>,
                    page.stack.clone(),
                )
            }),
            &ctx,
            &Rc::downgrade(&page),
        );
        let children = page.attach_sidecar_children(children, &ctx, &page.parent_frame);
        children[1].recurse_mount(&ctx);
        let provider = Rc::downgrade(&children[0]);
        let source = Rc::downgrade(&children[1]);
        let id = children[1].id;
        drop(children);
        root.children
            .set(root.attach_children(vec![], &ctx, &root.parent_frame));
        assert!(page.sidecar_children.borrow().is_empty());
        assert_eq!(calls(id.0), ["mount", "pre_unmount", "unmount"]);
        assert!(ctx.get_expanded_node_by_eid(id).is_none());
        assert_eq!(provider.upgrade().is_some(), deferred);
        assert_eq!(source.upgrade().is_some(), deferred);
        engine.set_deferred_mount_budget(1000.);
        engine.tick();
        assert!(provider.upgrade().is_none());
        assert!(source.upgrade().is_none());
        engine.unmount();
    }
}

#[test]
fn resuming_a_retired_node_drops_only_the_prior_attachment() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let root = engine.mount_root_component(component(vec![component(vec![])]));
    engine.tick();
    let child = root.mounted_children.borrow()[0].clone();
    child.deferred_route.set(true);
    let saved = child.get_node_context(&ctx);
    let old = Rc::downgrade(&child.properties.borrow());
    root.children
        .set(root.attach_children(vec![], &ctx, &root.parent_frame));
    assert!(old.upgrade().is_some());
    let value = pax_runtime_api::LocalProperty::new(1);
    saved.watch(&value, |_, _| panic!("retired watch ran"));
    ctx.drain_node_effects();
    root.children
        .set(root.attach_children(vec![child.clone()], &ctx, &root.parent_frame));
    assert!(old.upgrade().is_none());
    let current = Rc::downgrade(&child.properties.borrow());
    let seen = Rc::new(std::cell::Cell::new(0));
    let n = seen.clone();
    child
        .get_node_context(&ctx)
        .watch(&value, move |_, v| n.set(v));
    saved.clear_subscriptions();
    saved.watch(&value, |_, _| panic!("watch crossed attachments"));
    engine.set_deferred_mount_budget(100.);
    engine.tick();
    assert_eq!(seen.get(), 1);
    assert!(current.upgrade().is_some());
    assert_eq!(child.attached.get(), 1);
    assert_eq!(
        calls(child.id.0).iter().filter(|&&n| n == "mount").count(),
        2
    );
    engine.unmount();
    assert!(current.upgrade().is_none());
}

fn when_true(
    when: pax_runtime_api::LocalProperty<bool>,
    child: Rc<dyn InstanceNode>,
) -> Rc<dyn InstanceNode> {
    use pax_runtime_api::pax_value::ToFromPaxAny;
    let mut args = output_args();
    args.children = Some(RefCell::new(vec![child]));
    args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                crate::ConditionalProperties {
                    boolean_expression: when.clone(),
                    conditional_branches: vec![],
                }
                .to_pax_any(),
            ))
        })
    }));
    crate::ConditionalInstance::instantiate(args)
}

#[test]
fn outer_reselection_during_child_setup_cannot_leave_an_attached_orphan() {
    use pax_runtime_api::LocalProperty;
    fn setup(value: Rc<RefCell<PaxAny>>, ctx: &NodeContext, args: Option<PaxAny>) {
        mount(value, ctx, args);
        let node = ctx.expanded_node.upgrade().unwrap();
        let outer = node
            .render_parent_node()
            .unwrap()
            .render_parent_node()
            .unwrap();
        assert!(outer.children.get().is_empty());
    }
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let outer_shown = LocalProperty::new(true);
    let inner_shown = LocalProperty::new(false);
    let leaf = component(vec![]);
    leaf.base()
        .get_handler_registry()
        .unwrap()
        .borrow_mut()
        .handlers
        .insert("mount".into(), vec![Handler::new_component_handler(setup)]);
    let root = engine.mount_root_component(component(vec![when_true(
        outer_shown.clone(),
        when_true(inner_shown.clone(), leaf),
    )]));
    engine.tick();
    let outer = root.children.get()[0].clone();
    let inner = outer.children.get()[0].clone();
    CALLS.with_borrow_mut(Vec::clear);
    inner_shown.set(true);
    outer_shown.set(false);
    // Resolve the deeper invalidation first. A read during setup can repair
    // the outer selection before the inner child list has been committed.
    inner.children.read(|_| ());
    ctx.drain_node_effects();
    assert_eq!(inner.attached.get(), 0);
    let id = CALLS.with_borrow(|v| v.iter().find(|c| c.0 == "mount").unwrap().1);
    assert_eq!(calls(id), ["mount", "pre_unmount", "unmount"]);
    assert!(ctx
        .get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))
        .is_none());
}

#[test]
fn cancellation_inside_a_staged_handler_balances_hooks_and_native_lifetimes() {
    use pax_runtime_api::LocalProperty;
    struct Peer(Rc<Output<true>>);
    impl InstanceNode for Peer {
        fn instantiate(args: InstantiationArgs) -> Rc<Self> {
            Rc::new(Self(Output::<true>::instantiate(args)))
        }
        fn base(&self) -> &crate::BaseInstance {
            self.0.base()
        }
        fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
            CALLS.with_borrow_mut(|v| v.push(("create", node.id.0)));
        }
        fn handle_unmount(&self, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
            CALLS.with_borrow_mut(|v| v.push(("delete", node.id.0)));
        }
        fn resolve_debug(
            &self,
            f: &mut std::fmt::Formatter,
            _: Option<&ExpandedNode>,
        ) -> std::fmt::Result {
            f.write_str("Peer")
        }
    }
    fn cancel(value: Rc<RefCell<PaxAny>>, ctx: &NodeContext, _: Option<PaxAny>) {
        // Generated Rust handlers borrow their state for the entire callback.
        let _state = value.borrow_mut();
        let peer = ctx.expanded_node.upgrade().unwrap();
        let parent = peer.render_parent_node().unwrap();
        let group = parent.render_parent_node().unwrap();
        let outer = group.render_parent_node().unwrap();
        outer.with_properties_unwrapped(|p: &mut crate::ConditionalProperties| {
            p.boolean_expression.set(false);
        });
        assert!(outer.children.get().is_empty());
        CALLS.with_borrow_mut(|v| v.push(("return", peer.id.0)));
    }
    fn cleanup(value: Rc<RefCell<PaxAny>>, ctx: &NodeContext, args: Option<PaxAny>) {
        let _state = value.borrow_mut();
        pre_unmount(value.clone(), ctx, args);
    }
    for phase in ["mount", "tick", "pre_render"] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let mut args = output_args();
        let registry = component(vec![]).base().get_handler_registry().unwrap();
        registry.borrow_mut().handlers.insert(
            "pre_unmount".into(),
            vec![Handler::new_component_handler(cleanup)],
        );
        registry.borrow_mut().handlers.insert(
            phase.into(),
            vec![
                Handler::new_component_handler(cancel),
                Handler::new_component_handler(|_, _, _| panic!("callback after removal")),
            ],
        );
        args.handler_registry = Some(registry);
        let root = engine.mount_root_component(component(vec![when_true(
            LocalProperty::new(true),
            boundary(vec![component(vec![Peer::instantiate(args)])]),
        )]));
        let outer = root.children.get()[0].clone();
        ctx.drain_node_effects();
        CALLS.with_borrow_mut(Vec::clear);
        for _ in 0..60 {
            if !ctx.has_deferred_work() {
                break;
            }
            step(&ctx);
        }
        assert!(outer.children.get().is_empty());
        assert!(!ctx.has_deferred_work());
        let events = CALLS.with_borrow(Clone::clone);
        let parent = events[0].1;
        let i = events.iter().position(|c| c.0 == "return").unwrap();
        let id = events[i].1;
        assert_eq!(events.contains(&("create", id)), phase != "mount");
        let mut cleanup = vec![("pre_unmount", parent), ("pre_unmount", id)];
        if phase != "mount" {
            cleanup.push(("delete", id));
        }
        cleanup.extend([("unmount", id), ("unmount", parent)]);
        assert_eq!(&events[i + 1..], cleanup, "{phase}");
        assert!(ctx
            .get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id))
            .is_none());
        engine.unmount();
    }
}

#[test]
fn cancelling_during_initial_settings_skips_property_preparation() {
    use pax_runtime_api::{LocalProperty, Variable};

    struct Motion(LocalProperty<()>);
    impl crate::settings_motion::BoundSettingsMotion for Motion {
        fn startup_handles(&self) -> (LocalProperty<()>, LocalProperty<f64>, LocalProperty<u64>) {
            (
                self.0.clone(),
                LocalProperty::new(0.),
                LocalProperty::new(0),
            )
        }
    }

    for startup in [true, false] {
        let mut engine = if startup { new_engine() } else { live() };
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let shown = LocalProperty::new(true);
        let owner = boundary(vec![component(vec![])]);
        let root = engine.mount_root_component(component(vec![when_true(shown.clone(), owner)]));
        let branch = root.children.get()[0].clone();
        if startup {
            assert!(matches!(
                ctx.mount_one_pending(None),
                Some(MountOutcome::Mounted(_))
            ));
        }
        ctx.drain_node_effects();
        let owner = branch.children.get()[0].clone();
        if startup {
            assert!(matches!(
                ctx.mount_one_pending(None),
                Some(MountOutcome::Mounted(_))
            ));
        } else {
            step(&ctx);
        }
        ctx.drain_node_effects();
        assert_eq!(owner.attached.get(), 1, "startup = {startup}");
        let receiver = owner.mounted_children.borrow()[0].clone();
        assert_eq!(receiver.attached.get(), 0);
        // Reading an imported target can pull the enclosing conditional before
        // the pending receiver gets its first store or lifecycle callback.
        let outer = Rc::downgrade(&branch);
        let listener = LocalProperty::computed(
            move || {
                shown.set(false);
                outer.upgrade().unwrap().children.read(|_| ());
            },
            &[],
        );
        receiver
            .settings_motion
            .borrow_mut()
            .insert("target".into(), Box::new(Motion(listener)));
        let prepared = Rc::new(std::cell::Cell::new(false));
        let probe = prepared.clone();
        receiver.properties_scope.borrow_mut().insert(
            "bound".into(),
            Variable::new_from_typed_property(LocalProperty::computed(
                move || {
                    probe.set(true);
                    true
                },
                &[],
            )),
        );
        if startup {
            assert!(matches!(
                ctx.mount_one_pending(None),
                Some(MountOutcome::Stale)
            ));
        } else {
            step(&ctx);
        }
        assert_eq!(owner.attached.get(), 0);
        assert_eq!(receiver.attached.get(), 0);
        assert_eq!(receiver.mount_epoch.get(), 0);
        assert!(ctx.get_expanded_node_by_eid(receiver.id).is_none());
        assert!(calls(receiver.id.0).is_empty());
        assert!(
            !prepared.get(),
            "prepared an obsolete receiver, startup = {startup}"
        );
        engine.unmount();
    }
}

#[test]
fn cancellation_while_preparing_properties_cannot_start_a_stale_lifetime() {
    use pax_runtime_api::{LocalProperty, Variable};
    for deferred in [false, true] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let shown = LocalProperty::new(true);
        let branch = Rc::new(RefCell::new(std::rc::Weak::<ExpandedNode>::new()));
        let trigger = branch.clone();
        let selected = shown.clone();
        let mut args = output_args();
        args.handler_registry = component(vec![]).base().get_handler_registry();
        args.component_template = Some(RefCell::new(vec![]));
        args.properties_scope = crate::PropertiesScopeInit::Factory(Box::new(move |_| {
            let owner = trigger.clone();
            let selected = selected.clone();
            let binding = LocalProperty::computed(
                move || {
                    let outer = owner.borrow().upgrade().unwrap();
                    selected.set(false);
                    outer.children.read(|_| ());
                    true
                },
                &[],
            );
            std::collections::HashMap::from([(
                "bound".into(),
                Variable::new_from_typed_property(binding),
            )])
        }));
        let leaf = ComponentInstance::instantiate(args);
        let open = LocalProperty::new(false);
        let body = if deferred {
            boundary(vec![leaf])
        } else {
            when_true(open.clone(), leaf)
        };
        let root = engine.mount_root_component(component(vec![when_true(shown, body)]));
        let outer = root.children.get()[0].clone();
        *branch.borrow_mut() = Rc::downgrade(&outer);
        let group = outer.children.get()[0].clone();
        ctx.drain_node_effects();
        CALLS.with_borrow_mut(Vec::clear);
        if deferred {
            step(&ctx);
            assert_eq!(group.attached.get(), 1);
            let child = group.mounted_children.borrow()[0].clone();
            assert_eq!(child.attached.get(), 0);
            step(&ctx);
            assert_eq!(child.attached.get(), 0);
            assert!(ctx.get_expanded_node_by_eid(child.id).is_none());
        } else {
            open.set(true);
            group.children.read(|_| ());
        }
        assert!(outer.children.get().is_empty());
        assert!(
            CALLS.with_borrow(|calls| calls.is_empty()),
            "deferred = {deferred}"
        );
        assert!(!ctx.has_deferred_mounts());
    }
}

mod loader;
mod preflight;
