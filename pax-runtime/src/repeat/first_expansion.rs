//! Detached first rows. Ordinary repeat reconciliation takes over when every
//! row has a scope and the owner can publish a single coherent child list.
use super::*;
use pax_runtime_api::properties::UntypedProperty;

#[derive(Default)]
pub(super) struct Rows {
    next: usize,
    symbols: (Option<String>, Option<String>),
    recheck_keys: bool,
    used: HashSet<RepeatKey>,
    pub(super) groups: Vec<RepeatChildGroup>,
    pub(super) children: Vec<Rc<ExpandedNode>>,
}

pub(super) struct FirstRows {
    pub(super) ready: LocalProperty<bool>,
    pub(super) rows: RefCell<Rows>,
}

impl RepeatInstance {
    pub(super) fn schedule_rows(
        self: &Rc<Self>,
        owner: &Rc<ExpandedNode>,
        context: &RuntimeContext,
        source: LocalProperty<PaxValue>,
        i_symbol: LocalProperty<Option<String>>,
        elem_symbol: LocalProperty<Option<String>>,
        key: Option<ExpressionInfo>,
        deps: &[UntypedProperty],
    ) -> Rc<FirstRows> {
        let first = Rc::new(FirstRows {
            ready: LocalProperty::new(false),
            rows: Default::default(),
        });
        let inputs = Rc::downgrade(&first);
        // Payloads can be animated every frame. Keep making progress and
        // reconcile a changed key set once, just before the first attachment.
        let refresh = key.as_ref().map(|_| {
            LocalProperty::computed(
                move || {
                    if let Some(first) = inputs.upgrade() {
                        let mut rows = first.rows.borrow_mut();
                        rows.recheck_keys = rows.next != 0;
                    }
                },
                deps,
            )
        });
        let repeat = self.clone();
        let cursor = Rc::downgrade(&first);
        context.queue_expansion(owner, move |owner, ctx| {
            let Some(first) = cursor.upgrade() else {
                return true;
            };
            if let Some(refresh) = &refresh {
                refresh.get();
            }
            let mut rows = first.rows.borrow_mut();
            let names = (i_symbol.get(), elem_symbol.get());
            if rows.symbols != names {
                *rows = Rows {
                    symbols: names.clone(),
                    ..Default::default()
                };
            }
            let (i_name, elem_name) = names;
            let i = rows.next;
            let templates = repeat.base().get_instance_children();
            let len = source.read(Self::source_len);
            if i >= len {
                rows.children.truncate(len * templates.borrow().len());
                rows.groups.truncate(len);
                if let Some(expr) = key.as_ref().filter(|_| rows.recheck_keys) {
                    let mut used = HashSet::new();
                    for (index, group) in rows.groups.iter_mut().enumerate() {
                        let elem = source.read(|v| Self::source_elem(v, index));
                        let id = Self::row_key(
                            owner,
                            expr,
                            &mut used,
                            i_name.clone(),
                            elem_name.clone(),
                            index,
                            &elem,
                        );
                        update_repeat_bindings(&group.i, &group.elem, index, elem);
                        // All templates in an unattached row share one scope.
                        // No identity, exit or lifecycle has been published yet.
                        if group.key != id {
                            if let Some(child) = group.children.first() {
                                let prop = child
                                    .stack
                                    .resolve_symbol_as_erased_property(INTERNAL_REPEAT_KEY_SYMBOL)
                                    .expect("keyed repeat scope");
                                LocalProperty::<String>::new_from_untyped(prop)
                                    .set(Self::encoded_repeat_key(&id));
                            }
                            group.key = id;
                        }
                    }
                }
                drop(rows);
                first.ready.set(true);
                owner.children.read(|_| ());
                return true;
            }
            let start = rows.children.len();
            if let Some(expr) = &key {
                let elem = source.read(|v| Self::source_elem(v, i));
                let id = Self::row_key(
                    owner,
                    expr,
                    &mut rows.used,
                    i_name.clone(),
                    elem_name.clone(),
                    i,
                    &elem,
                );
                let group = Self::create_keyed_group(
                    owner, ctx, templates, i_name, elem_name, id, i, elem, true,
                );
                rows.children.extend(group.children.iter().cloned());
                rows.groups.push(group);
            } else {
                let env = Self::positional_env(owner, &source, i, i_name, elem_name);
                let templates = templates.borrow();
                rows.children.extend(owner.create_children_detached(
                    templates.iter().cloned().zip(iter::repeat(env)),
                    ctx,
                    &Rc::downgrade(owner),
                ));
            }
            for child in &rows.children[start..] {
                if !child.instance_node.borrow().is_overlay() {
                    child.ensure_parent_bindings(
                        owner,
                        ctx,
                        &owner.parent_frame,
                        &owner.liquid_glass_scope,
                    );
                }
            }
            rows.next += 1;
            false
        });
        first
    }
}
