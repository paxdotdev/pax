//! Shared layout and change tracking for detached, reactive source subtrees.
use pax_runtime::api::{borrow, borrow_mut, use_RefCell, LocalProperty};
use pax_runtime::{ExpandedNode, RuntimeContext};
use std::rc::Rc;
use_RefCell!();

pub(crate) fn sync_layout(expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
    let children = expanded_node.children.get();
    let mounted_children = borrow!(expanded_node.mounted_children);
    let children_changed = children.len() != mounted_children.len()
        || children
            .iter()
            .zip(mounted_children.iter())
            .any(|(child, mounted)| !Rc::ptr_eq(child, mounted));
    drop(mounted_children);

    let needs_parent_binding = children.iter().any(|child| {
        borrow!(child.render_parent)
            .upgrade()
            .is_none_or(|parent| !Rc::ptr_eq(&parent, expanded_node))
    });

    if children_changed || needs_parent_binding {
        expanded_node.attach_children(children.clone(), context, &expanded_node.parent_frame);
    }

    for child in children {
        sync_layout(&child, context);
    }
}

pub(crate) fn watch(
    owner: &Rc<ExpandedNode>,
    source: &Rc<ExpandedNode>,
    context: &Rc<RuntimeContext>,
    invalidate: fn(&ExpandedNode, &RuntimeContext),
) -> LocalProperty<()> {
    let mut deps = vec![
        source.children.untyped(),
        source.computed_opacity.untyped(),
        source.computed_opacity_scopes.untyped(),
    ];
    #[cfg(feature = "3d")]
    if source.is_geometry_source() {
        // Each section contributes its own transform to the assembled mesh.
        // Motion above the assembly only changes the pose of that mesh.
        deps.push(source.local_spatial_geometry().untyped());
    } else {
        deps.push(source.presentation_transform_and_bounds.untyped());
        deps.push(source.presentation_geometry().untyped());
    }
    #[cfg(not(feature = "3d"))]
    deps.push(source.presentation_transform_and_bounds.untyped());
    deps.extend(
        borrow!(source.properties_scope)
            .values()
            .cloned()
            .map(|v| v.get_untyped_property().clone()),
    );
    let weak_owner = Rc::downgrade(owner);
    let weak_source = Rc::downgrade(source);
    let weak_context = Rc::downgrade(context);
    let child_watches: RefCell<Vec<(pax_runtime::ExpandedNodeIdentifier, LocalProperty<()>)>> =
        RefCell::new(Vec::new());
    let watcher = LocalProperty::computed_with_name(
        move || {
            let (Some(owner), Some(source), Some(context)) = (
                weak_owner.upgrade(),
                weak_source.upgrade(),
                weak_context.upgrade(),
            ) else {
                return;
            };
            let children = source.children.get();
            let mut watches = borrow_mut!(child_watches);
            let unchanged = children.len() == watches.len()
                && children
                    .iter()
                    .zip(watches.iter())
                    .all(|(child, (id, _))| child.id == *id);
            if !unchanged {
                // Keep subscriptions for retained children, bind new leaves,
                // and release retired ones. Detached sources are off-tree, so
                // their paint changes must invalidate the visible content.
                let mut previous = std::mem::take(&mut *watches);
                *watches = children
                    .iter()
                    .map(|child| {
                        let watch = previous
                            .iter()
                            .position(|(id, _)| *id == child.id)
                            .map(|i| previous.swap_remove(i).1)
                            .unwrap_or_else(|| watch(&owner, child, &context, invalidate));
                        (child.id, watch)
                    })
                    .collect();
            }
            invalidate(&owner, &context);
            owner.changed_listener.invalidate();
        },
        &deps,
        "render source invalidation",
    );
    context.register_expanded_node_effect_property_named(owner, &watcher, "render source");
    watcher
}
