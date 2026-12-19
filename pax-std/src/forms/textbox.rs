use crate::{Font, TextAlignHorizontal, TextAlignVertical, TextStyle};
use pax_engine::api::LocalProperty;
use pax_message::{AnyCreatePatch, TextboxPatch};
use pax_runtime::api as pax_runtime_api;
use pax_runtime::api::{use_RefCell, Layer, Property};
use pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use_RefCell!();
use pax_engine::pax;
use pax_runtime_api::*;
use std::collections::HashMap;
use std::rc::Rc;

use crate::common::{native_surface_opacity, patch_if_needed, patch_liquid_glass_if_needed};

/// A text input field, with support for styling and font specification.  Will be composited as a platform-specific
/// native element, for example an `<input>` element in the browser or a `UITextField` on iOS.
/// Single-line Return emits bubbling `@submit` with the current bound text.
/// Multiline Return inserts a newline; blur/change does not submit.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::forms::textbox::TextboxInstance")]
#[custom(Default)]
pub struct Textbox {
    /// Current text value.
    pub text: Property<String>,
    /// Textbox background color.
    pub background: Property<Color>,
    /// Placeholder text shown when empty, when supported by the chassis.
    pub placeholder: Property<String>,
    /// Border stroke.
    pub stroke: Property<Stroke>,
    /// Corner radius, in pixels.
    pub corner_radius: Property<f64>,
    /// Text style.
    pub style: Property<TextStyle>,
    /// Focus outline stroke.
    pub outline: Property<Stroke>,
    /// Requests focus when the textbox mounts.
    pub focus_on_mount: Property<bool>,
    /// Renders the textbox as a multiline text area when supported by the chassis.
    pub multiline: Property<bool>,
}

impl Default for Textbox {
    fn default() -> Self {
        Self {
            text: Default::default(),
            background: Property::new(Color::rgb(249.into(), 250.into(), 251.into())),
            stroke: Property::new(Stroke {
                paint: Property::new(Color::rgb(209.into(), 213.into(), 219.into()).into()),
                width: Property::new(Size::Pixels(1.into())),
                cap: Property::new(StrokeCap::default()),
                join: Property::new(StrokeJoin::default()),

                ..Stroke::default()
            }),
            outline: Property::new(Stroke {
                paint: Property::new(Color::rgb(0.into(), 0.into(), 0.into()).into()),
                width: Property::new(Size::Pixels(1.into())),
                cap: Property::new(StrokeCap::default()),
                join: Property::new(StrokeJoin::default()),

                ..Stroke::default()
            }),
            placeholder: Property::new("".into()),
            corner_radius: Property::new(8.0.into()),
            style: Property::new(TextStyle {
                font: Property::new(Font::default()),
                font_size: Property::new(Size::Pixels(Numeric::F64(14.0))),
                fill: Property::new(Paint::Solid(Color::BLACK)),
                underline: Property::new(false),
                align_horizontal: Property::new(TextAlignHorizontal::Left),
                align_multiline: Property::new(TextAlignHorizontal::Left),
                align_vertical: Property::new(TextAlignVertical::Center),
            }),
            focus_on_mount: Property::new(false),
            multiline: Property::new(false),
        }
    }
}
// Runtime instance backing `<Textbox>`.
pub struct TextboxInstance {
    base: BaseInstance,
    // Repeated controls share a template instance, but each editor has its own revision.
    mounted: RefCell<HashMap<u32, Rc<RefCell<TextboxPatch>>>>,
}

impl InstanceNode for TextboxInstance {
    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
        Rc::new(Self {
            mounted: Default::default(),
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: false,
                    layer: Layer::Native,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        // Send creation message
        let id = expanded_node.id.clone();
        context.enqueue_native_message(pax_message::NativeMessage::TextboxCreate(AnyCreatePatch {
            id: id.to_u32(),
            parent_frame: expanded_node.parent_frame.get().map(|v| v.to_u32()),
            render_layer_id: 0,
        }));

        // send update message when relevant properties change
        let weak_self_ref = Rc::downgrade(&expanded_node);
        let context = Rc::clone(context);
        let last_patch = Rc::new(RefCell::new(TextboxPatch {
            id: id.to_u32(),
            ..Default::default()
        }));

        borrow_mut!(self.mounted).insert(id.to_u32(), Rc::clone(&last_patch));

        let deps: Vec<_> = borrow_mut!(expanded_node.properties_scope)
            .values()
            .cloned()
            .map(|v| v.get_untyped_property().clone())
            .chain([
                crate::common::native_geometry_dependency(expanded_node),
                expanded_node.computed_opacity.untyped(),
                expanded_node.occlusion.untyped(),
                expanded_node.liquid_glass_scope.untyped(),
            ])
            .collect();
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::computed(
                move || {
                    let Some(expanded_node) = weak_self_ref.upgrade() else {
                        return;
                    };
                    let id = expanded_node.id.clone();
                    let mut old_state = borrow_mut!(last_patch);

                    let mut patch = TextboxPatch {
                        id: id.to_u32(),
                        ..Default::default()
                    };
                    expanded_node.with_properties_unwrapped(|properties: &mut Textbox| {
                        let computed_tab = expanded_node.presentation_transform_and_bounds.get();
                        let (width, height) = computed_tab.bounds;
                        let updates = [
                            patch_if_needed(
                                &mut old_state.text,
                                &mut patch.text,
                                properties.text.local().get(),
                            ),
                            patch_if_needed(&mut old_state.size_x, &mut patch.size_x, width),
                            patch_if_needed(&mut old_state.size_y, &mut patch.size_y, height),
                            patch_if_needed(
                                &mut old_state.parent_frame,
                                &mut patch.parent_frame,
                                expanded_node.parent_frame.get().map(|v| v.to_u32()),
                            ),
                            patch_if_needed(
                                &mut old_state.z_index,
                                &mut patch.z_index,
                                expanded_node.occlusion.get().z_index,
                            ),
                            patch_if_needed(
                                &mut old_state.transform,
                                &mut patch.transform,
                                context.native_presentation_matrix_for_node(&expanded_node),
                            ),
                            patch_if_needed(
                                &mut old_state.style,
                                &mut patch.style,
                                properties.style.local().get().message(true),
                            ),
                            patch_if_needed(
                                &mut old_state.stroke_color,
                                &mut patch.stroke_color,
                                (&crate::common::native_stroke_color(
                                    &properties.stroke.local().get(),
                                ))
                                    .into(),
                            ),
                            patch_if_needed(
                                &mut old_state.stroke_width,
                                &mut patch.stroke_width,
                                properties
                                    .stroke
                                    .local()
                                    .get()
                                    .width
                                    .local()
                                    .get()
                                    .get_pixels(width),
                            ),
                            patch_if_needed(
                                &mut old_state.background,
                                &mut patch.background,
                                (&properties.background.local().get()).into(),
                            ),
                            patch_if_needed(
                                &mut old_state.corner_radius,
                                &mut patch.corner_radius,
                                properties.corner_radius.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.focus_on_mount,
                                &mut patch.focus_on_mount,
                                properties.focus_on_mount.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.is_text_area,
                                &mut patch.is_text_area,
                                properties.multiline.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.placeholder,
                                &mut patch.placeholder,
                                properties.placeholder.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.outline_color,
                                &mut patch.outline_color,
                                (&crate::common::native_stroke_color(
                                    &properties.outline.local().get(),
                                ))
                                    .into(),
                            ),
                            patch_if_needed(
                                &mut old_state.outline_width,
                                &mut patch.outline_width,
                                properties
                                    .outline
                                    .local()
                                    .get()
                                    .width
                                    .local()
                                    .get()
                                    .get_pixels(width),
                            ),
                            patch_if_needed(
                                &mut old_state.opacity,
                                &mut patch.opacity,
                                native_surface_opacity(&expanded_node, &context),
                            ),
                            patch_liquid_glass_if_needed(
                                &mut old_state.liquid_glass,
                                &mut patch.liquid_glass,
                                &expanded_node,
                            ),
                        ];
                        if patch.text.is_some() {
                            patch.edit_revision = old_state.edit_revision;
                        }
                        if updates.into_iter().any(|v| v == true) {
                            context.enqueue_native_message(
                                pax_message::NativeMessage::TextboxUpdate(patch),
                            );
                        }
                    });
                    ()
                },
                &deps,
            ));
    }

    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        let id = expanded_node.id.clone();
        borrow_mut!(self.mounted).remove(&id.to_u32());
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::default());
        context.enqueue_native_message(pax_message::NativeMessage::TextboxDelete(id.to_u32()));
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn handle_native_interrupt(
        &self,
        expanded_node: &Rc<ExpandedNode>,
        interrupt: &pax_message::NativeInterrupt,
    ) {
        let text = match interrupt {
            pax_message::NativeInterrupt::FormTextboxInput(args) => {
                if let Some(revision) = args.edit_revision {
                    if let Some(state) = borrow!(self.mounted).get(&expanded_node.id.to_u32()) {
                        let mut state = borrow_mut!(state);
                        state.edit_revision = Some(revision);
                        // The browser already holds this value. Comparing against it also
                        // sends a correction when a handler restores the prior model text.
                        state.text = Some(args.text.clone());
                    }
                }
                Some(&args.text)
            }
            pax_message::NativeInterrupt::FormTextboxSubmit(args) => Some(&args.text),
            _ => None,
        };
        if let Some(text) = text {
            expanded_node.with_properties_unwrapped(|textbox: &mut Textbox| {
                textbox.text.set(text.clone());
            })
        } else {
            log::warn!("textbox element was handed interrupt it doesn't use");
        }
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Textbox").finish_non_exhaustive()
    }
}
