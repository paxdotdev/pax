use crate::common::{native_geometry_dependency, native_surface_opacity, patch_if_needed};
use crate::ImageFit;
use pax_engine::pax;
use pax_message::{AnyCreatePatch, NativeMessage, NativeVideoPatch};
use pax_runtime::api::{Layer, LocalProperty, Property};
use pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A Web-only video rendered by a browser `<video>` element in Pax's native layer.
///
/// Leave `time` unset for browser playback, or bind it to a number of seconds
/// to scrub a paused video. Seeking is asynchronous and depends on the media
/// format and server. Video loading does not block the rest of the scene.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::media::native_video::NativeVideoInstance")]
pub struct NativeVideo {
    /// Browser-readable video URL or asset path. An empty string clears the source.
    pub url: Property<String>,
    /// Image URL to display before playback. Empty by default.
    pub poster: Property<String>,
    /// How to size the video. Defaults to `ImageFit::Fit`. Use `ImageFit::Paint` to cover.
    pub fit: Property<ImageFit>,
    /// Request playback as soon as the browser allows it. Defaults to false.
    pub autoplay: Property<bool>,
    /// Silence the audio track. Defaults to false. Muting can help browsers allow autoplay.
    pub muted: Property<bool>,
    /// Restart playback when the video ends. Defaults to false.
    pub looping: Property<bool>,
    /// Show the browser's playback controls when `time` is unset. Defaults to false.
    pub controls: Property<bool>,
    /// Pause and seek to this many seconds. Negative or non-finite values seek
    /// to the start. Clear the value to restore browser playback and controls.
    pub time: Property<Option<f64>>,
}

pub struct NativeVideoInstance {
    base: BaseInstance,
}

impl InstanceNode for NativeVideoInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        // Unsupported targets have no host element to mask or hit-test.
        let web = cfg!(target_arch = "wasm32");
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: !web,
                    layer: if web { Layer::Native } else { Layer::DontCare },
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }

    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if !context.globals().platform.is_web() {
            log::warn!("NativeVideo is supported only on the Web target");
            return;
        }
        let id = node.id.to_u32();
        context.enqueue_native_message(NativeMessage::NativeVideoCreate(AnyCreatePatch {
            id,
            parent_frame: node.parent_frame.get().map(|v| v.to_u32()),
            render_layer_id: 0,
        }));

        // A timeline can change time every frame. Reuse the source and placement
        // on those ticks and combine simultaneous edits into one atomic update.
        let (time, deps) = node.with_properties_unwrapped(|video: &mut NativeVideo| {
            (
                video.time.local(),
                [
                    video.url.untyped(),
                    video.poster.untyped(),
                    video.fit.untyped(),
                    video.autoplay.untyped(),
                    video.muted.untyped(),
                    video.looping.untyped(),
                    video.controls.untyped(),
                    native_geometry_dependency(node),
                    node.computed_opacity.untyped(),
                    node.parent_frame.untyped(),
                    node.occlusion.untyped(),
                ],
            )
        });
        let weak_node = Rc::downgrade(node);
        let pending = Rc::new(Cell::new(None));
        let staged = Rc::clone(&pending);
        let placement_context = Rc::clone(context);
        let previous = RefCell::new(NativeVideoPatch::default());
        let source_and_placement = LocalProperty::computed(
            move || {
                let Some(node) = weak_node.upgrade() else {
                    return;
                };
                let mut old = previous.borrow_mut();
                let mut patch = NativeVideoPatch {
                    id,
                    ..Default::default()
                };
                let (width, height) = node.presentation_transform_and_bounds.get().bounds;
                let updates = node.with_properties_unwrapped(|video: &mut NativeVideo| {
                    [
                        patch_if_needed(&mut old.url, &mut patch.url, video.url.local().get()),
                        patch_if_needed(
                            &mut old.poster,
                            &mut patch.poster,
                            video.poster.local().get(),
                        ),
                        patch_if_needed(
                            &mut old.fit,
                            &mut patch.fit,
                            video.fit.local().get().native_object_fit(),
                        ),
                        patch_if_needed(
                            &mut old.autoplay,
                            &mut patch.autoplay,
                            video.autoplay.local().get(),
                        ),
                        patch_if_needed(
                            &mut old.muted,
                            &mut patch.muted,
                            video.muted.local().get(),
                        ),
                        patch_if_needed(
                            &mut old.looping,
                            &mut patch.looping,
                            video.looping.local().get(),
                        ),
                        patch_if_needed(
                            &mut old.controls,
                            &mut patch.controls,
                            video.controls.local().get(),
                        ),
                        patch_if_needed(&mut old.size_x, &mut patch.size_x, width),
                        patch_if_needed(&mut old.size_y, &mut patch.size_y, height),
                        patch_if_needed(
                            &mut old.parent_frame,
                            &mut patch.parent_frame,
                            node.parent_frame.get().map(|v| v.to_u32()),
                        ),
                        patch_if_needed(
                            &mut old.z_index,
                            &mut patch.z_index,
                            node.occlusion.get().z_index,
                        ),
                        patch_if_needed(
                            &mut old.transform,
                            &mut patch.transform,
                            placement_context.native_presentation_matrix_for_node(&node),
                        ),
                        patch_if_needed(
                            &mut old.opacity,
                            &mut patch.opacity,
                            native_surface_opacity(&node, &placement_context),
                        ),
                    ]
                });
                if updates.into_iter().any(|changed| changed) {
                    staged.set(Some(patch));
                }
            },
            &deps,
        );
        let deps = [time.untyped(), source_and_placement.untyped()];
        let previous_time = Cell::new(None);
        let context = Rc::clone(context);
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                source_and_placement.get();
                let mut patch = pending.take();
                // Only an absent binding releases playback. Overshoot from a
                // timeline or scroll expression must keep the player paused.
                let seconds = time
                    .get()
                    .map_or(-1., |t| if t.is_finite() { t.max(0.) } else { 0. });
                if previous_time.replace(Some(seconds)) != Some(seconds) {
                    patch
                        .get_or_insert_with(|| NativeVideoPatch {
                            id,
                            ..Default::default()
                        })
                        .time = Some(seconds);
                }
                if let Some(patch) = patch {
                    context.enqueue_native_message(NativeMessage::NativeVideoUpdate(patch));
                }
            },
            &deps,
        ));
    }

    fn handle_unmount(&self, node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if context.globals().platform.is_web() {
            node.changed_listener.replace_with(LocalProperty::default());
            context.enqueue_native_message(NativeMessage::NativeVideoDelete(node.id.to_u32()));
        }
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn may_supply_clip(&self) -> bool {
        false
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("NativeVideo").finish_non_exhaustive()
    }
}
