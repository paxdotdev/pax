use std::cell::Ref;
use std::collections::HashMap;
use std::iter;
use std::rc::Rc;

use pax_runtime_api::{
    borrow, borrow_mut, use_RefCell, Interpolatable, LocalProperty, PaxValue, ToPaxValue, Variable,
};

use_RefCell!();
use crate::api::{Layer, Timeline};
use crate::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstanceNodePtrList,
    InstantiationArgs, RuntimeContext,
};

/// A render node with its own runtime context. Will push a frame
/// to the runtime stack including the specified `projected_children` and
/// a `PaxType` properties object.  `Component` is used at the root of
/// applications, at the root of reusable components like `Stacker`, and
/// in special applications like `Repeat` where it houses the `RepeatItem`
/// properties attached to each of Repeat's virtual nodes.
pub struct ComponentInstance {
    pub template: InstanceNodePtrList,
    pub timelines: Vec<Rc<RefCell<Timeline>>>,
    base: BaseInstance,
}

// #[derive(Default)]
// pub struct ComponentProperties {
//     pub projected_children: BTreeSet<Rc<ExpandedNode>>,
// }

impl InstanceNode for ComponentInstance {
    fn may_supply_clip(&self) -> bool {
        false
    }

    fn supports_retained_motion(&self) -> bool {
        true
    }
    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn instantiate(mut args: InstantiationArgs) -> Rc<Self> {
        let component_template = args.component_template.take();
        let import_reach = component_template.as_ref().map_or(
            crate::rendering::ImportReach::Possible,
            crate::rendering::ImportReach::children,
        );
        let template = component_template.unwrap_or_default();
        let mut base = BaseInstance::new(
            args,
            InstanceFlags {
                invisible_to_slot: false,
                invisible_to_raycasting: true,
                layer: Layer::DontCare,
                is_component: true,
                is_slot: false,
            },
        );
        base.scope_import_reach = import_reach.with_projection(base.projected_import_reach);
        Rc::new(ComponentInstance {
            base,
            template,
            timelines: vec![],
        })
    }

    fn handle_setup_projected_children(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        if let Some(containing_component) = expanded_node.containing_component.upgrade() {
            let env = if let Some(stack_frame) =
                ScrollPosition::create_builtin_if_exists(borrow!(expanded_node.properties_scope))
            {
                expanded_node.stack.push(stack_frame)
            } else {
                Rc::clone(&expanded_node.stack)
            };
            let children = borrow!(self.base().get_instance_children());
            let children_with_env = children.iter().cloned().zip(iter::repeat(env));
            let new_projected_children = containing_component.create_children_detached(
                children_with_env,
                context,
                &Rc::downgrade(expanded_node),
            );
            *borrow_mut!(expanded_node.expanded_projected_children) = Some(new_projected_children);
        }
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let new_env = {
            let mut properties_scope = borrow_mut!(expanded_node.properties_scope);
            properties_scope.insert(
                "@suspended".to_string(),
                Variable::new_from_typed_property(expanded_node.suspended.clone()),
            );
            expanded_node.stack.push(properties_scope.clone())
        };
        let children = borrow!(self.template);
        // Projection setup has materialized its source templates at mount.
        // A conditional or forwarding slot counts even while it shows nothing.
        let empty_root_slots = expanded_node
            .expanded_projected_children
            .borrow()
            .as_ref()
            .is_none_or(Vec::is_empty)
            && children.iter().any(|root| root.base().is_remainder_slot);
        let children_with_envs = children
            .iter()
            .filter(|root| !(empty_root_slots && root.base().is_remainder_slot))
            .cloned()
            .zip(iter::repeat(new_env));
        expanded_node
            .children
            .replace_with(LocalProperty::new_with_name(
                expanded_node.generate_children(
                    children_with_envs,
                    context,
                    &expanded_node.parent_frame,
                    true,
                ),
                &format!("component (node id: {})", expanded_node.id.0),
            ));
        drop(children);
        if empty_root_slots {
            // An empty site still completes projection. In particular, a
            // retained observer must see a reload that removes the last child.
            expanded_node.projected_children_changed.set(());
        }
        // Bind the initial theme and its structural dependencies before the
        // component can be presented or the frame clock advances (including
        // mounts from @pre_render). Later discovery runs as a reactive effect.
        expanded_node.sync_imported_settings(context);
    }

    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if let Some(projected_children) =
            borrow_mut!(expanded_node.expanded_projected_children).take()
        {
            for projected_child in projected_children {
                projected_child.recurse_unmount(context);
            }
        }
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Component").finish()
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        // Components do not draw; state-driven occlusion changes surface through concrete children.
        false
    }

    fn get_template(&self) -> Option<&InstanceNodePtrList> {
        Some(&self.template)
    }
}

#[derive(Debug, Clone, Default)]
/// Built-in `@scroll_position` value synthesized for components inside scrollers.
pub struct ScrollPosition {
    pub x: f64,
    pub y: f64,
}

impl Interpolatable for ScrollPosition {
    fn interpolate(&self, other: &Self, t: f64) -> Self {
        ScrollPosition {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
        }
    }
}

impl ToPaxValue for ScrollPosition {
    fn to_pax_value(self) -> PaxValue {
        PaxValue::Object(
            vec![
                ("x".to_string(), self.x.to_pax_value()),
                ("y".to_string(), self.y.to_pax_value()),
            ]
            .into_iter()
            .collect(),
        )
    }
}

impl ScrollPosition {
    /// Create a stack frame containing `@scroll_position` when scroll properties are present.
    pub fn create_builtin_if_exists(
        property_scope: Ref<HashMap<String, Variable>>,
    ) -> Option<HashMap<String, Variable>> {
        let scroll_pos_x: LocalProperty<f64> = LocalProperty::new_from_untyped(
            property_scope
                .get("scroll_pos_x")?
                .get_untyped_property()
                .clone(),
        );
        let scroll_pos_y: LocalProperty<f64> = LocalProperty::new_from_untyped(
            property_scope
                .get("scroll_pos_y")?
                .get_untyped_property()
                .clone(),
        );
        let deps = [scroll_pos_x.untyped(), scroll_pos_y.untyped()];
        let scroll_position = LocalProperty::computed(
            move || ScrollPosition {
                x: scroll_pos_x.get(),
                y: scroll_pos_y.get(),
            },
            &deps,
        );

        let scroll_position_var = Variable::new_from_typed_property(scroll_position);
        let stack_frame = vec![("@scroll_position".to_string(), scroll_position_var)]
            .into_iter()
            .collect();
        Some(stack_frame)
    }
}
