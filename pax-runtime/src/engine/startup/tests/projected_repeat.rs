use super::*;
use pax_runtime_api::pax_value::ToFromPaxAny;
use pax_runtime_api::{LocalProperty, Size};

fn slot(index: Option<LocalProperty<pax_runtime_api::Numeric>>) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    let remainder = index.is_none();
    args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, existing| {
        existing.is_none().then(|| {
            Rc::new(RefCell::new(
                crate::slot::Slot {
                    index: index.clone().unwrap_or_default(),
                    is_remainder: LocalProperty::new(remainder),
                    ..Default::default()
                }
                .to_pax_any(),
            ))
        })
    }));
    crate::slot::SlotInstance::from_template(args, remainder)
}

fn project(
    template: Vec<Rc<dyn InstanceNode>>,
    payload: Rc<dyn InstanceNode>,
) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    args.component_template = Some(RefCell::new(template));
    args.children = Some(RefCell::new(vec![payload]));
    ComponentInstance::instantiate(args)
}

fn shelf(sites: Vec<Rc<dyn InstanceNode>>, payload: Rc<dyn InstanceNode>) -> Rc<dyn InstanceNode> {
    let mut template: Vec<Rc<dyn InstanceNode>> = vec![
        Output::<true>::instantiate(output_args()),
        Output::<false>::instantiate(output_args()),
    ];
    template.extend(sites);
    project(template, payload)
}

fn repeated(
    source: &LocalProperty<PaxValue>,
    children: Vec<Rc<dyn InstanceNode>>,
) -> Rc<dyn InstanceNode> {
    let source = source.clone();
    let mut args = output_args();
    args.children = Some(RefCell::new(children));
    args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, existing| {
        existing.is_none().then(|| {
            Rc::new(RefCell::new(
                crate::repeat::RepeatProperties {
                    source_expression: source.clone(),
                    iterator_i_symbol: LocalProperty::new(Some("i".into())),
                    iterator_elem_symbol: LocalProperty::new(Some("item".into())),
                    repeat_key_expression: Some(pax_manifest::ExpressionInfo::new(
                        pax_language::parse_pax_expression("item").unwrap(),
                    )),
                }
                .to_pax_any(),
            ))
        })
    }));
    crate::repeat::RepeatInstance::instantiate(args)
}

fn card() -> Rc<dyn InstanceNode> {
    component_with_common(
        vec![
            Output::<true>::instantiate(output_args()),
            Output::<false>::instantiate(output_args()),
        ],
        crate::CommonPropertiesInit::Factory(Box::new(|env, existing| {
            existing.is_none().then(|| {
                let index = env.resolve_symbol_as_erased_property("i").unwrap();
                let i = LocalProperty::<usize>::new_from_untyped(index.clone());
                Rc::new(RefCell::new(crate::api::CommonProperties {
                    x: LocalProperty::computed(
                        move || Some(Size::Pixels((i.get() * 80).into())),
                        &[index],
                    ),
                    width: LocalProperty::new(Some(Size::Pixels(80.into()))),
                    height: LocalProperty::new(Some(Size::Pixels(40.into()))),
                    ..Default::default()
                }))
            })
        })),
    )
}

fn conditional(item: Rc<dyn InstanceNode>, enabled: LocalProperty<bool>) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    args.children = Some(RefCell::new(vec![item]));
    args.prototypical_properties = crate::PropertiesInit::Factory(Box::new(move |_, existing| {
        existing.is_none().then(|| {
            Rc::new(RefCell::new(
                crate::ConditionalProperties {
                    boolean_expression: enabled.clone(),
                    conditional_branches: vec![],
                }
                .to_pax_any(),
            ))
        })
    }));
    crate::ConditionalInstance::instantiate(args)
}

fn collect(
    root: &Rc<ExpandedNode>,
    instance: &Rc<dyn InstanceNode>,
    nodes: &mut Vec<Rc<ExpandedNode>>,
) {
    if Rc::ptr_eq(&root.instance_node.borrow(), instance) {
        nodes.push(root.clone());
    } else {
        for child in root.children.get() {
            collect(&child, instance, nodes);
        }
    }
}

fn begin_shelf(engine: &mut PaxEngine, shelf: Rc<dyn InstanceNode>) -> Rc<ExpandedNode> {
    let root = engine.mount_root_component(component(vec![
        box_at(0., vec![]),
        box_at(1200., vec![shelf]),
    ]));
    assert!(reach_checkpoint(engine).pending);
    assert!(engine.begin_background_mounting());
    engine.enable_indexed_mounts(0.);
    engine.share_viewport_demand();
    engine.prioritize_background_owners();
    engine.observe_mount_hosts(0., [0., 0., 320., 240.], &Default::default(), &[], 250.);
    engine.publish_presentation();
    root.children.get()[1]
        .get_common_properties()
        .borrow()
        .x
        .set(Some(Size::Pixels(0.into())));
    root
}

fn grant(engine: &mut PaxEngine) -> bool {
    let mut time = 0.;
    let pending = engine.service_background_mounts(2., || {
        time += 0.5;
        time
    });
    engine.tick();
    pending
}

fn drain(engine: &mut PaxEngine) {
    for _ in 0..500 {
        if !grant(engine) {
            return;
        }
    }
    panic!("mounts did not drain");
}

fn repeat_source(keys: impl IntoIterator<Item = usize>) -> PaxValue {
    PaxValue::Vec(
        keys.into_iter()
            .map(|i| PaxValue::String(i.to_string()))
            .collect(),
    )
}

#[test]
fn repeated_cards_through_slots_rank_by_their_placed_bounds() {
    for mode in [
        "grouped",
        "direct",
        "conditional",
        "forwarded",
        "nested",
        "multiple",
    ] {
        let mut engine = new_engine();
        let ctx = engine.runtime_context.clone();
        let _graph = ctx.property_graph.enter();
        let park = mode == "forwarded";
        ctx.configure_visible_groups(park);
        let source = LocalProperty::new(repeat_source(0..10));
        let card = card();
        let item = if mode == "conditional" {
            conditional(card.clone(), LocalProperty::new(true))
        } else {
            card.clone()
        };
        let repeat = match mode {
            "nested" => repeated(
                &LocalProperty::new(repeat_source([0])),
                vec![repeated(&source, vec![item])],
            ),
            "multiple" => repeated(
                &source,
                vec![Output::<false>::instantiate(output_args()), item],
            ),
            _ => repeated(&source, vec![item]),
        };
        let payload = if mode == "grouped" {
            component(vec![repeat]) as Rc<dyn InstanceNode>
        } else {
            repeat
        };
        let site = if mode == "forwarded" {
            project(vec![slot(None)], slot(None))
        } else {
            slot(None)
        };
        let shelf = shelf(vec![site], payload);
        let root = begin_shelf(&mut engine, shelf);
        let demand = engine
            .observe_mount_hosts(0., [0., 0., 320., 240.], &Default::default(), &[], 250.)
            .unwrap();
        drain(&mut engine);
        let mut cards = Vec::new();
        collect(&root, &card, &mut cards);
        assert_eq!(cards.len(), 10, "{mode}");
        let ready = if park {
            ctx.ready_visible_groups()
        } else {
            Vec::new()
        };
        for (i, c) in cards.iter().enumerate() {
            assert_eq!(c.attached.get(), 1, "{mode}");
            assert_eq!(c.admission_parked.get(), park);
            if park {
                let (_, generation, resources) =
                    ready.iter().find(|r| r.0 == c.id.to_u32()).unwrap();
                assert_eq!(resources, &[c.children.get()[0].id.to_u32()]);
                assert!(!ctx.open_visible_group(c.id.to_u32(), generation.wrapping_add(1)));
            }
            for output in c.children.get() {
                let (group, anchor, _) =
                    ctx.visible_groups.borrow().scheduling_anchor(c, &output, 1);
                assert_eq!(
                    anchor.id, c.id,
                    "{mode} card {i} inherited another item's bounds"
                );
                assert_eq!(group, Some(c.id.to_u32()), "{mode} card {i}");
                let (host, bounds) = selection_capture::indexed_bounds(&ctx, &anchor);
                assert_eq!(host, None);
                let b = bounds.unwrap();
                assert_eq!(b.x0, (80 * i) as f64, "{mode} card {i}");
                let (tier, _) = demand.priority(host, [b.x0, b.y0, b.x1, b.y1]);
                assert_eq!(tier == 0, i < 4, "{mode} card {i}");
            }
        }
    }
}

#[test]
fn keyed_items_reprojected_between_grants_use_the_current_slot_and_lifetime() {
    let mut engine = new_engine();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    ctx.configure_visible_groups(false);
    let source = LocalProperty::new(repeat_source(0..10));
    let index = LocalProperty::new(0.into());
    let card = card();
    let indexed = slot(Some(index.clone()));
    let remainder = slot(None);
    let shelf = shelf(
        vec![indexed.clone(), remainder.clone()],
        repeated(&source, vec![card.clone()]),
    );
    let root = begin_shelf(&mut engine, shelf);
    let mut cards = Vec::new();
    for _ in 0..100 {
        assert!(grant(&mut engine));
        cards.clear();
        collect(&root, &card, &mut cards);
        if cards.len() == 10 && cards.iter().any(|c| c.attached.get() == 0) {
            break;
        }
    }
    assert_eq!(cards.len(), 10);
    let pending = cards.iter().find(|c| c.attached.get() == 0).unwrap();
    let (_, anchor) = ctx
        .visible_groups
        .borrow()
        .capture_anchor(pending.id.to_u32())
        .unwrap();
    assert_eq!(anchor.id, pending.id);
    let common = pending.get_common_properties();
    let width = common.borrow().width.clone();
    let size = width.get();
    width.set(None);
    let parent = pending.presentation_parent_node().unwrap();
    assert_eq!(
        selection_capture::footprint(&ctx, pending).bounds,
        selection_capture::footprint(&ctx, &parent).bounds
    );
    width.set(size);
    assert_eq!(
        selection_capture::indexed_bounds(&ctx, pending)
            .1
            .unwrap()
            .width(),
        80.
    );

    // Keep references so a stale ticket cannot pass this test by losing its Weak pointer.
    let dropped_key = cards.iter().position(|c| c.attached.get() == 0).unwrap();
    let dropped = &cards[dropped_key];
    let keys: Vec<_> = (0..10)
        .rev()
        .filter(|&key| key != dropped_key)
        .chain([10])
        .collect();
    source.set(repeat_source(keys.iter().copied()));
    index.set(2.into());
    engine.tick();
    drain(&mut engine);
    let mut now = Vec::new();
    collect(&root, &card, &mut now);
    assert_eq!(now.len(), 10);
    assert_eq!(dropped.attached.get(), 0);
    assert!(ctx
        .visible_groups
        .borrow()
        .capture_anchor(dropped.id.to_u32())
        .is_none());
    CALLS.with_borrow(|calls| assert!(!calls.contains(&("mount", dropped.id.to_u32()))));
    for c in now {
        assert_eq!(c.attached.get(), 1);
        let x = selection_capture::indexed_bounds(&ctx, &c).1.unwrap().x0;
        let pos = (x / 80.) as usize;
        assert_eq!(x, (pos * 80) as f64);
        let site = c.render_parent_node().unwrap();
        assert!(Rc::ptr_eq(
            &site.instance_node.borrow(),
            if pos == 2 { &indexed } else { &remainder }
        ));
        if keys[pos] < 10 {
            assert_eq!(c.id, cards[keys[pos]].id);
        }
        for output in c.children.get() {
            assert_eq!(output.attached.get(), 1);
            let (_, anchor, _) = ctx
                .visible_groups
                .borrow()
                .scheduling_anchor(&c, &output, 1);
            assert_eq!(anchor.id, c.id);
        }
    }
}

#[test]
fn conditional_projection_without_a_repeat_retains_the_enclosing_owner() {
    let mut engine = new_engine();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    ctx.configure_visible_groups(false);
    let mixed = box_at(
        80.,
        vec![
            Output::<true>::instantiate(output_args()),
            Output::<false>::instantiate(output_args()),
        ],
    ) as Rc<dyn InstanceNode>;
    let on = LocalProperty::new(true);
    let shelf = shelf(vec![slot(None)], conditional(mixed.clone(), on.clone()));
    let root = begin_shelf(&mut engine, shelf.clone());
    drain(&mut engine);
    let mut cards = Vec::new();
    collect(&root, &mixed, &mut cards);
    assert_eq!(cards.len(), 1);
    let old = &cards[0];
    let (_, anchor) = ctx
        .visible_groups
        .borrow()
        .capture_anchor(old.id.to_u32())
        .unwrap();
    assert!(Rc::ptr_eq(&anchor.instance_node.borrow(), &shelf));
    on.set(false);
    engine.tick();
    assert_eq!(old.attached.get(), 0);
    assert!(ctx
        .visible_groups
        .borrow()
        .capture_anchor(old.id.to_u32())
        .is_none());
    let hooks = CALLS.with_borrow(|calls| {
        calls
            .iter()
            .filter_map(|&(name, id)| {
                (id == old.id.to_u32() && matches!(name, "mount" | "pre_unmount" | "unmount"))
                    .then_some(name)
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(hooks, ["mount", "pre_unmount", "unmount"]);
}
