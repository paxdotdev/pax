#![allow(unused_imports)]

use crate::*;
use pax_engine::api::LocalProperty;
use pax_engine::api::{
    cursor::CursorStyle, ButtonClick, Click, Color, Duration, EasingCurve, Event, MouseButton,
    Fill, MouseCancel, MouseDown, MouseMove, MouseOut, MouseOver, MouseUp, SelectStart,
};
use pax_engine::*;
use pax_runtime::api::NodeContext;

const DESKTOP_DRAWER_WIDTH_PX: f64 = 430.0;
const MIN_PREVIEW_WIDTH_PX: f64 = 320.0;
const MIN_DRAWER_WIDTH_PX: f64 = 280.0;
const DRAWER_EASE_MS: u64 = 250;

// Canonical Solarized sRGB values: https://ethanschoonover.com/solarized/.
// Only the neutral roles invert; syntax accents stay the same in both modes.
const CODE_TYPE: &str = "#b58900";
const CODE_NUMBER: &str = "#2aa198";
const CODE_STRING: &str = "#2aa198";
const CODE_PROPERTY: &str = "#268bd2";
const CODE_FUNCTION: &str = "#268bd2";
const CODE_KEYWORD: &str = "#859900";

#[derive(Clone, Copy)]
struct SourcePalette {
    background: &'static str,
    foreground: &'static str,
    comment: &'static str,
}

impl SourcePalette {
    fn for_light_mode(light: bool) -> Self {
        if light {
            Self {
                background: "#fdf6e3", // base3
                foreground: "#657b83", // base00
                comment: "#93a1a1",    // base1
            }
        } else {
            Self {
                background: "#002b36", // base03
                foreground: "#839496", // base0
                comment: "#586e75",    // base01
            }
        }
    }
}

/// A display wrapper for documentation/demo examples.
///
/// `ExampleHost` renders every projected child with `slot()` and offers an
/// optional source drawer driven by an explicit `sources` manifest.
/// The desktop drawer slides over the preview, then reserves its width after
/// the opening motion finishes. Closing restores the preview width before
/// sliding away. A tab follows the drawer's leading edge and shows × while open.
/// The code pane offers Solarized Light (default) and Dark through a moon/sun switch.
/// Theme state is local to the host unless `source_light_mode` is explicitly bound.
/// Set `inline_source_viewer=false` to present a separately mounted
/// [`ExampleSourceViewer`], binding its open, selection, and theme properties.
#[pax]
#[engine_import_path("pax_engine")]
#[file("reference/example_host.pax")]
#[custom(Default)]
#[pax_document(children)]
pub struct ExampleHost {
    /// Title shown in the source drawer.
    pub title: Property<String>,
    /// Explicit source files related to the projected example subtree.
    pub sources: Property<Vec<ExampleSource>>,
    /// Selected source index for the drawer tabs.
    pub selected_source: Property<usize>,
    /// Whether the source drawer is visible.
    pub drawer_open: Property<bool>,
    /// Preferred desktop drawer width (default 430px). Percentages resolve against
    /// the host width. Dragging the divider sets this to the chosen pixel width.
    pub drawer_width: Property<Size>,
    /// Use Solarized Light (default) instead of Dark inside the code pane only.
    /// The moon/sun switch edits this value; use `bind:` to share it deliberately.
    pub source_light_mode: Property<bool>,
    /// Show the built-in palette switch (default true). Hide when the app owns the theme.
    pub show_theme_toggle: Property<bool>,
    /// Show a fixed expand button (default false). The owner presents the full-screen viewer.
    pub show_expand: Property<bool>,
    /// The expand button sets this to true. Bind to the owner's full-screen open state.
    pub expanded: Property<bool>,
    /// Light drawer chrome, file tabs and edge handle. Independent of the code palette; default false.
    pub chrome_light_mode: Property<bool>,
    /// Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.
    pub source_tab_rim: Property<bool>,
    /// Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).
    pub source_tab_cloud_density: Property<Option<f64>>,
    /// Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.
    pub source_tab_pool_density: Property<Option<f64>>,
    /// Optional painted face for the source tab. None keeps the contrasting chrome color.
    pub source_tab_fill: Property<Option<Fill>>,
    /// Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
    /// Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
    /// Defaults to None.
    pub source_tab_glass_tint: Property<Option<Color>>,
    /// Present the source viewer beside the preview (default true).
    /// When false, View Source still toggles `drawer_open`, but the caller must
    /// mount an `ExampleSourceViewer` elsewhere, such as above a page Scroller.
    pub inline_source_viewer: Property<bool>,
    // Resolved width after applying compact mode and both panes' minimums.
    pub _drawer_width_px: Property<f64>,
    // Follow the viewer's enter/exit track for the handle and layout reservation.
    pub _drawer_progress: Property<f64>,
    pub _initially_open: Property<bool>,
    // Private last observed public drawer state, used for external control sync.
    pub _drawer_target_open: Property<bool>,
    // Layout reservation is deliberately independent of animated position.
    pub _preview_reserved_width_px: Property<f64>,
    // The preview and its clip share one width, independent of the moving drawer edge.
    pub _preview_layout_width_px: Property<f64>,
    // Remember arrival for one UI tick before committing the preview reflow.
    pub _drawer_arrived: Property<bool>,
    // Private drag state for the source divider.
    pub _is_resizing_drawer: Property<bool>,
    // Pointer events only replace this request; layout consumes it once per UI tick.
    pub _pending_drawer_width_px: Property<Option<f64>>,
    // Private responsive mode where the source drawer replaces the preview.
    pub _compact_drawer: Property<bool>,
}

impl Default for ExampleHost {
    fn default() -> Self {
        Self {
            title: Property::new("Example".to_string()),
            sources: Property::new(vec![]),
            selected_source: Property::new(0),
            drawer_open: Property::new(false),
            drawer_width: Property::new(Size::Pixels(DESKTOP_DRAWER_WIDTH_PX.into())),
            source_light_mode: Property::new(true),
            show_theme_toggle: Property::new(true),
            show_expand: Property::new(false),
            expanded: Property::new(false),
            chrome_light_mode: Property::new(false),
            source_tab_rim: Property::new(false),
            source_tab_cloud_density: Property::new(None),
            source_tab_pool_density: Property::new(None),
            source_tab_fill: Property::new(None),
            source_tab_glass_tint: Property::new(None),
            inline_source_viewer: Property::new(true),
            _drawer_width_px: Property::new(DESKTOP_DRAWER_WIDTH_PX),
            _drawer_progress: Property::new(0.0),
            _initially_open: Property::new(false),
            _drawer_target_open: Property::new(false),
            _preview_reserved_width_px: Property::new(0.0),
            _preview_layout_width_px: Property::new(0.0),
            _drawer_arrived: Property::new(false),
            _is_resizing_drawer: Property::new(false),
            _pending_drawer_width_px: Property::new(None),
            _compact_drawer: Property::new(false),
        }
    }
}

impl ExampleHost {
    // The root Group already occupies the host's padded content box.
    pub fn bind_preview_width(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let reserved = self._preview_reserved_width_px.local();
        let deps = [bounds.untyped(), reserved.untyped()];
        self._preview_layout_width_px
            .replace_with(LocalProperty::computed(
                move || (bounds.get().0 - reserved.get()).max(0.0),
                &deps,
            ));
    }

    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let drawer_open = self.drawer_open.get();
        self._initially_open.set(drawer_open);
        self._drawer_target_open.set(drawer_open);
        self._drawer_progress
            .set(if drawer_open { 1.0 } else { 0.0 });
        self.clamp_drawer_to_host(ctx.bounds_self.get().0);
        // An initially open host starts in its settled split layout.
        let (arrived, reserved) = preview_layout_step(
            drawer_open,
            if drawer_open { 1.0 } else { 0.0 },
            self.inline_source_viewer.get(),
            self._compact_drawer.get(),
            self._drawer_width_px.get(),
            drawer_open,
        );
        self._drawer_arrived.set(arrived);
        self._preview_reserved_width_px.set(reserved);
    }

    // The shell owns the only slide clock. Following the live edge also handles
    // an interrupted exit and a parent resize during the transition.
    pub fn track_drawer(&mut self, ctx: &NodeContext) {
        let Some(viewer) = ctx.expanded_node.upgrade() else {
            return;
        };
        let x = viewer.get_common_properties().borrow().x.clone();
        let parent = ctx.bounds_parent.clone();
        let bounds = ctx.bounds_self.clone();
        let progress = self._drawer_progress.local();
        ctx.subscribe(
            &[x.untyped(), parent.untyped(), bounds.untyped()],
            move || {
                let width = bounds.get().0;
                let host = parent.get().0;
                if let Some(edge) = x.get().filter(|_| width > 0.) {
                    let fraction = (host - edge.get_pixels(host)) / width;
                    progress.set_if_neq(if fraction > 1. - 1e-9 {
                        1.
                    } else {
                        fraction.max(0.)
                    });
                }
            },
        );
    }

    pub fn drawer_removed(&mut self, _ctx: &NodeContext) {
        self._drawer_progress.set_if_neq(0.);
    }

    /// Keeps the preview layout synchronized with drawer motion and external state writes.
    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        self.clamp_drawer_to_host(ctx.bounds_self.get().0);
        if self._is_resizing_drawer.get()
            && (!self.inline_source_viewer.get() || self._compact_drawer.get())
        {
            self._pending_drawer_width_px.set_if_neq(None);
            self._is_resizing_drawer.set(false);
            ctx.set_cursor(CursorStyle::Auto);
        }
        let drawer_open = self.drawer_open.get();
        if drawer_open != self._drawer_target_open.get() {
            self._initially_open.set_if_neq(false);
            self._drawer_target_open.set(drawer_open);
            self._drawer_arrived.set(false);
            self._preview_reserved_width_px.set_if_neq(0.0);
            self._pending_drawer_width_px.set_if_neq(None);
            if self._is_resizing_drawer.get() {
                self._is_resizing_drawer.set(false);
                ctx.set_cursor(CursorStyle::Auto);
            }
        } else {
            // Commit both panes in the same settlement, never from a mouse
            // interrupt between native/canvas presentation opportunities.
            self.commit_pending_resize(ctx.bounds_self.get().0);
            let (arrived, reserved) = preview_layout_step(
                drawer_open,
                self._drawer_progress.get(),
                self.inline_source_viewer.get(),
                self._compact_drawer.get(),
                self._drawer_width_px.get(),
                self._drawer_arrived.get(),
            );
            self._drawer_arrived.set_if_neq(arrived);
            self._preview_reserved_width_px.set_if_neq(reserved);
        }
    }

    /// Toggles the source drawer.
    pub fn toggle_drawer(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        // Route local and externally bound requests through the same lifecycle.
        self.drawer_open.set(!self.drawer_open.get());
    }

    /// Starts dragging the source divider when pressed near the handle.
    pub fn on_resize_mouse_down(&mut self, ctx: &NodeContext, event: Event<MouseDown>) {
        let bounds = ctx.bounds_self.get();
        let divider_px = bounds.0 - self._drawer_width_px.get();
        let local_x = ctx
            .local_point(pax_engine::api::math::Point2::new(event.mouse.x, event.mouse.y))
            .x * bounds.0;
        if (local_x - divider_px).abs() < 12.0 && self.begin_resize(&event) {
            ctx.set_cursor(CursorStyle::EwResize);
        }
    }

    /// Starts dragging from the explicit source divider hit target.
    pub fn on_split_mouse_down(&mut self, ctx: &NodeContext, event: Event<MouseDown>) {
        if self.begin_resize(&event) {
            ctx.set_cursor(CursorStyle::EwResize);
        }
    }

    /// Shows the platform resize cursor over the source divider.
    pub fn on_resize_mouse_over(&mut self, ctx: &NodeContext, _event: Event<MouseOver>) {
        ctx.set_cursor(CursorStyle::EwResize);
    }

    /// Restores the cursor after leaving the source divider.
    pub fn on_resize_mouse_out(&mut self, ctx: &NodeContext, _event: Event<MouseOut>) {
        if !self._is_resizing_drawer.get() {
            ctx.set_cursor(CursorStyle::Auto);
        }
    }

    /// Updates the fixed-sum preview/source split while dragging.
    pub fn on_resize_mouse_move(&mut self, ctx: &NodeContext, event: Event<MouseMove>) {
        if !self._is_resizing_drawer.get() {
            return;
        }

        event.prevent_default();
        event.stop_propagation();
        self.queue_resize_pointer(ctx, event.mouse.x, event.mouse.y);
    }

    /// Ends source divider dragging.
    pub fn on_resize_mouse_up(&mut self, ctx: &NodeContext, event: Event<MouseUp>) {
        if !self._is_resizing_drawer.get() || event.mouse.button != MouseButton::Left {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        // Preserve the release coordinate even if no move delivered that last
        // pixel. The pending request still commits at the next UI tick.
        self.queue_resize_pointer(ctx, event.mouse.x, event.mouse.y);
        self._is_resizing_drawer.set(false);
        ctx.set_cursor(CursorStyle::Auto);
    }

    /// Cancels the gesture without applying an unpresented pointer request.
    pub fn on_resize_mouse_cancel(&mut self, ctx: &NodeContext, event: Event<MouseCancel>) {
        if !self._is_resizing_drawer.get() || event.mouse.button != MouseButton::Left {
            return;
        }
        event.prevent_default();
        event.stop_propagation();
        self._pending_drawer_width_px.set_if_neq(None);
        self._is_resizing_drawer.set(false);
        ctx.set_cursor(CursorStyle::Auto);
    }

    /// Preserve ordinary text selection except while this divider owns a drag.
    pub fn on_select_start(&mut self, _ctx: &NodeContext, event: Event<SelectStart>) {
        if self._is_resizing_drawer.get() {
            event.prevent_default();
        }
    }

    fn begin_resize(&self, event: &Event<MouseDown>) -> bool {
        if event.mouse.button != MouseButton::Left
            || !self.drawer_open.get()
            || !self.inline_source_viewer.get()
            || self._compact_drawer.get()
            || self._preview_reserved_width_px.get() <= 0.0
        {
            return false;
        }
        event.prevent_default();
        event.stop_propagation();
        self._pending_drawer_width_px.set_if_neq(None);
        self._is_resizing_drawer.set(true);
        true
    }

    fn queue_resize_pointer(&self, ctx: &NodeContext, x: f64, y: f64) {
        let width = ctx.bounds_self.get().0;
        let local_x = ctx.local_point(pax_engine::api::math::Point2::new(x, y)).x * width;
        if local_x.is_finite() && width.is_finite() {
            self._pending_drawer_width_px.set_if_neq(Some((width - local_x).round()));
        }
    }

    fn commit_pending_resize(&self, host_width: f64) {
        let Some(requested) = self._pending_drawer_width_px.get() else {
            return;
        };
        self._pending_drawer_width_px.set(None);
        if !self.drawer_open.get()
            || !self.inline_source_viewer.get()
            || self._compact_drawer.get()
            || self._preview_reserved_width_px.get() <= 0.0
        {
            return;
        }
        if let Some((false, width)) = clamped_drawer_layout(host_width, requested) {
            self.drawer_width.set_if_neq(Size::Pixels(width.into()));
            self._drawer_width_px.set_if_neq(width);
            self._preview_reserved_width_px.set_if_neq(width);
        }
    }

    fn clamp_drawer_to_host(&self, host_width: f64) {
        let Some((compact_drawer, next_width)) =
            clamped_drawer_layout(host_width, self.drawer_width.get().get_pixels(host_width))
        else {
            return;
        };
        if compact_drawer && !self._compact_drawer.get() && self.inline_source_viewer.get() {
            self.expanded.set_if_neq(false);
        }
        self._compact_drawer.set_if_neq(compact_drawer);
        self._drawer_width_px.set_if_neq(next_width);
    }
}

// The first endpoint observation leaves a UI tick for the drawer to settle.
// This is not a GPU/native presentation fence. No preview width depends on
// an intermediate progress value, including when opening is interrupted.
fn preview_layout_step(
    open: bool,
    progress: f64,
    inline: bool,
    compact: bool,
    drawer_width: f64,
    previously_arrived: bool,
) -> (bool, f64) {
    let arrived = open && inline && !compact && progress >= 1.0;
    let reserved = if arrived && previously_arrived {
        drawer_width
    } else {
        0.0
    };
    (arrived, reserved)
}

/// Reusable source panel with independently configurable chrome and a Solarized code pane.
///
/// It fills the bounds supplied by its caller, not the global viewport. For a
/// full-screen presentation, mount it above (outside) the page Scroller and bind
/// `open`, `selected_source`, and `source_light_mode` to the owning state. The
/// caller controls mounting; the page-edge close tab sets `open=false`.
#[pax]
#[engine_import_path("pax_engine")]
#[file("reference/example_source_viewer.pax")]
#[has_helpers]
#[custom(Default)]
pub struct ExampleSourceViewer {
    /// Title occupying one file-tab width at the start of the horizontally scrollable strip.
    pub title: Property<String>,
    /// Source files offered by this viewer.
    pub sources: Property<Vec<ExampleSource>>,
    /// Selected source index; bind to preserve it across viewer remounts.
    pub selected_source: Property<usize>,
    /// Close control writes false; the caller decides how to dismiss the viewer.
    pub open: Property<bool>,
    /// True (default) selects Solarized Light; false selects Dark.
    pub source_light_mode: Property<bool>,
    /// Show the built-in palette switch (default true). Hide when the app owns the theme.
    pub show_theme_toggle: Property<bool>,
    /// Show a fixed expand button (default false). The owner presents the full-screen viewer.
    pub show_expand: Property<bool>,
    /// The expand button sets this to true. Bind to the owner's full-screen open state.
    pub expanded: Property<bool>,
    /// Light drawer chrome, file tabs and edge handle. Independent of the code palette; default false.
    pub chrome_light_mode: Property<bool>,
    /// Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.
    pub source_tab_rim: Property<bool>,
    /// Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).
    pub source_tab_cloud_density: Property<Option<f64>>,
    /// Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.
    pub source_tab_pool_density: Property<Option<f64>>,
    /// Optional painted face for the source tab. None keeps the contrasting chrome color.
    pub source_tab_fill: Property<Option<Fill>>,
    /// Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
    /// Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
    /// Defaults to None.
    pub source_tab_glass_tint: Property<Option<Color>>,
    /// Show the page-edge close tab (default true). Set false when the caller
    /// already supplies a persistent `ExampleSourceToggle`, as `ExampleHost` does.
    pub show_close_tab: Property<bool>,
    pub _defer_hidden_tabs: Property<bool>,
    pub _initial_tab_count: Property<usize>,
    pub _tab_count: Property<usize>,
    pub _tab_width: Property<f64>,
    pub _tab_scroll_x: Property<f64>,
    pub _active_source_markup: Property<String>,
    // Scroll belongs to the displayed file, not the source-tab strip.
    pub _code_scroll_x: Property<f64>,
    pub _code_scroll_y: Property<f64>,
}

impl Default for ExampleSourceViewer {
    fn default() -> Self {
        Self {
            title: Property::default(),
            sources: Property::default(),
            selected_source: Property::default(),
            open: Property::default(),
            source_light_mode: Property::new(true),
            show_theme_toggle: Property::new(true),
            show_expand: Property::new(false),
            expanded: Property::new(false),
            chrome_light_mode: Property::new(false),
            source_tab_rim: Property::new(false),
            source_tab_cloud_density: Property::new(None),
            source_tab_pool_density: Property::new(None),
            source_tab_fill: Property::new(None),
            source_tab_glass_tint: Property::new(None),
            show_close_tab: Property::new(true),
            _defer_hidden_tabs: Property::new(false),
            _initial_tab_count: Property::default(),
            _tab_count: Property::default(),
            _tab_width: Property::new(MAX_TAB_WIDTH),
            _tab_scroll_x: Property::new(0.),
            _active_source_markup: Property::default(),
            _code_scroll_x: Property::default(),
            _code_scroll_y: Property::default(),
        }
    }
}

const MAX_TAB_WIDTH: f64 = 190.;

fn tab_layout(viewport: f64, selected: usize, scroll: f64) -> (f64, f64) {
    // Fit the title, first file and a preview of the next filename after its icon.
    let tab = ((viewport - 36.) / 2.5).clamp(80., MAX_TAB_WIDTH);
    let left = (1. + selected as f64) * tab;
    let right = left + tab;
    // A previous selection can leave a short title clipped by the strip
    // even though it fits its own marquee. Restore the start when it fits.
    let offset = if right <= viewport {
        0.
    } else {
        scroll.min(left).max(right - viewport)
    };
    (tab, offset)
}

fn initial_file_count(viewport: f64, selected: usize) -> usize {
    if viewport <= 0. {
        return usize::MAX;
    }
    let (tab, offset) = tab_layout(viewport, selected, 0.);
    // The title occupies the first cell. Include any partially visible file.
    (((offset + viewport) / tab).ceil() as usize).saturating_sub(1)
}

impl ExampleSourceViewer {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let sources = self.sources.local();
        let light = self.source_light_mode.local();
        let selected = self.selected_source.local();
        ctx.subscribe(
            &[selected.untyped()],
            source_selection_effect(
                selected.clone(),
                self._code_scroll_x.local(),
                self._code_scroll_y.local(),
            ),
        );
        let deps = [sources.untyped(), light.untyped(), selected.untyped()];
        self._active_source_markup
            .replace_with(LocalProperty::computed(
                // Hidden tabs can contain large generated geometry files. Do
                // not highlight those merely to open or recolor this panel.
                move || {
                    let (index, light) = (selected.get(), light.get());
                    sources.read(|files| selected_source_markup(files, index, light))
                },
                &deps,
            ));
    }

    pub fn measure_strip(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let selected = self.selected_source.local();
        let width = self._tab_width.local();
        let scroll = self._tab_scroll_x.local();
        // Partition once for this opening. A resize or selection must not
        // move a live tab between loops and restart its marquee or gesture.
        let limit = if self._defer_hidden_tabs.get() {
            initial_file_count(bounds.get().0, selected.get())
        } else {
            usize::MAX
        };
        let files = self.sources.local();
        let deps = [files.untyped()];
        self._tab_count
            .replace_with(LocalProperty::computed(move || files.read(Vec::len), &deps));
        let count = self._tab_count.local();
        let deps = [count.untyped()];
        self._initial_tab_count
            .replace_with(LocalProperty::computed(
                move || count.get().min(limit),
                &deps,
            ));
        // Reveal a restored selection on expansion or resize, but leave manual scrolling alone.
        let deps = [bounds.untyped(), selected.untyped()];
        let reveal = move || {
            let viewport = bounds.get().0;
            if viewport <= 0. {
                return;
            }
            let (tab, offset) = tab_layout(viewport, selected.get(), scroll.get());
            width.set_if_neq(tab);
            scroll.set_if_neq(offset);
        };
        reveal();
        ctx.subscribe(&deps, reveal);
    }

    pub fn expand(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.expanded.set(true);
    }

    pub fn close(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.open.set(false);
    }

    pub fn toggle_theme(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.source_light_mode.set(!self.source_light_mode.get());
    }
}

fn source_selection_effect(
    selected: LocalProperty<usize>,
    scroll_x: LocalProperty<f64>,
    scroll_y: LocalProperty<f64>,
) -> impl Fn() {
    let previous = std::cell::Cell::new(selected.get());
    move || {
        // A shorter file can otherwise open entirely outside the code viewport.
        // Theme changes and reselecting the same tab should preserve the reader's place.
        let current = selected.get();
        if previous.replace(current) != current {
            scroll_x.set_if_neq(0.0);
            scroll_y.set_if_neq(0.0);
        }
    }
}

/// A page-edge source tab, bound to the owning viewer's open state.
///
/// Place at `x=100%`, with 112px width when closed and 28px when open, and 34px
/// height. Its native button remains keyboard-operable in either state.
/// The tab morphs its convex left-pointing tip into a concave notch on
/// opening. The shape stays within its bounds, with a fixed leftmost edge.
#[pax]
#[engine_import_path("pax_engine")]
#[file("reference/example_source_toggle.pax")]
pub struct ExampleSourceToggle {
    /// Draw a dark handle for use on light page surfaces (default false).
    pub chrome_light_mode: Property<bool>,
    /// Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.
    pub source_tab_rim: Property<bool>,
    /// Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).
    pub source_tab_cloud_density: Property<Option<f64>>,
    /// Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.
    pub source_tab_pool_density: Property<Option<f64>>,
    /// Optional painted face for the source tab. None keeps the contrasting chrome color.
    pub source_tab_fill: Property<Option<Fill>>,
    /// Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
    /// Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
    /// Defaults to None.
    pub source_tab_glass_tint: Property<Option<Color>>,
    /// Two-way bind to the owning source viewer's open state.
    pub open: Property<bool>,
    // None selects the painted tab, including in builds without shader support.
    pub _glass_label: Property<Option<Color>>,
    // Animate a scalar, not PathElement commands (which interpolate discretely).
    pub _open_progress: Property<f64>,
    pub _target_open: Property<bool>,
}

// Choose the higher-contrast label against the tint. The preview behind a
// translucent tab can change independently of the drawer's chrome.
fn glass_tab_label(tint: Color) -> Color {
    let [r, g, b, _] = tint.to_rgba_0_1();
    let linear = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if (luminance + 0.05).powi(2) >= 0.05 * 1.05 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

impl ExampleSourceToggle {
    pub fn on_mount(&mut self, _ctx: &NodeContext) {
        if cfg!(feature = "shaders") {
            let tint = self.source_tab_glass_tint.local();
            let deps = [tint.untyped()];
            self._glass_label.replace_with(LocalProperty::computed(
                move || tint.get().map(glass_tab_label),
                &deps,
            ));
        }
        // A separately mounted mobile viewer also folds its tip inward on entry.
        self.sync_open_state();
    }

    pub fn on_pre_render(&mut self, _ctx: &NodeContext) {
        self.sync_open_state();
    }

    pub fn toggle(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.open.set(!self.open.get());
    }

    fn sync_open_state(&self) {
        let open = self.open.get();
        if open == self._target_open.get() {
            return;
        }
        self._target_open.set(open);
        let progress = self._open_progress.local();
        // Reversals continue from the current shape rather than restarting it.
        progress.cancel_transitions();
        progress.ease_to(
            if open { 1.0 } else { 0.0 },
            Duration::Milliseconds(DRAWER_EASE_MS.into()),
            EasingCurve::InOutQuad,
        );
    }
}

#[helpers]
impl ExampleSourceViewer {
    /// Code-pane background for a Solarized mode.
    pub fn source_background(light: bool) -> Color {
        Color::from_hex(&SourcePalette::for_light_mode(light).background[1..])
    }

    /// Code-pane body text for a Solarized mode.
    pub fn source_foreground(light: bool) -> Color {
        Color::from_hex(&SourcePalette::for_light_mode(light).foreground[1..])
    }
}

fn clamped_drawer_layout(host_width: f64, current_width: f64) -> Option<(bool, f64)> {
    if host_width <= 0.0 {
        return None;
    }
    let compact_drawer = host_width < MIN_PREVIEW_WIDTH_PX + MIN_DRAWER_WIDTH_PX;
    let width = if compact_drawer {
        host_width
    } else {
        current_width.clamp(MIN_DRAWER_WIDTH_PX, host_width - MIN_PREVIEW_WIDTH_PX)
    };
    Some((compact_drawer, width))
}

/// One source file shown by `ExampleHost`.
#[pax]
#[engine_import_path("pax_engine")]
pub struct ExampleSource {
    /// File label shown in drawer tabs.
    pub label: String,
    /// Language label shown in the drawer.
    pub language: String,
    /// Source code contents.
    pub code: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_source_selection_resets_both_scroll_axes_but_not_theme_changes() {
        use pax_engine::api::properties::{drain_effects, register_effect_property, PropertyGraph};
        let graph = PropertyGraph::new(|| {});
        let _entered = graph.enter();
        let selected = Property::new(0_usize);
        let inline = ExampleSourceViewer {
            selected_source: selected.clone(),
            ..Default::default()
        };
        let expanded = ExampleSourceViewer {
            selected_source: selected.clone(),
            ..Default::default()
        };
        let viewers = [&inline, &expanded];
        let effects: Vec<_> = viewers
            .iter()
            .map(|viewer| {
                let effect = LocalProperty::computed(
                    source_selection_effect(
                        viewer.selected_source.local(),
                        viewer._code_scroll_x.local(),
                        viewer._code_scroll_y.local(),
                    ),
                    &[viewer.selected_source.untyped()],
                );
                register_effect_property(&effect);
                effect
            })
            .collect();
        drain_effects(16);
        for next in [1, 0, 1] {
            for viewer in viewers {
                viewer._code_scroll_x.set(900.0);
                viewer._code_scroll_y.set(4000.0);
            }
            inline.selected_source.set(next);
            graph.import();
            drain_effects(16);
            assert_eq!(selected.get(), next);
            assert_eq!(expanded.selected_source.get(), next);
            for viewer in viewers {
                assert_eq!(viewer._code_scroll_x.get(), 0.0);
                assert_eq!(viewer._code_scroll_y.get(), 0.0);
            }
        }
        inline._code_scroll_x.set(123.0);
        inline._code_scroll_y.set(456.0);
        inline.source_light_mode.set(false);
        selected.set(1);
        graph.import();
        drain_effects(16);
        assert_eq!(inline._code_scroll_x.get(), 123.0);
        assert_eq!(inline._code_scroll_y.get(), 456.0);
        drop(effects);
    }

    #[test]
    fn first_tab_strip_includes_partial_files_and_restored_selection() {
        assert_eq!(initial_file_count(336., 0), 2);
        assert_eq!(initial_file_count(336., 4), 5);
        assert_eq!(initial_file_count(570., 0), 2);
        assert_eq!(initial_file_count(571., 0), 3);
        assert_eq!(initial_file_count(0., 0), usize::MAX);
    }

    #[test]
    fn reselecting_a_visible_file_restores_the_title_after_horizontal_scroll() {
        let (width, offset) = tab_layout(600., 2, 0.);
        assert_eq!((width, offset), (190., 160.));
        assert_eq!(tab_layout(600., 0, offset), (width, 0.));
        assert_eq!(tab_layout(570., 1, offset), (width, 0.));
        assert_eq!(tab_layout(336., 0, 0.), (120., 0.));
    }

    fn settled_host() -> ExampleHost {
        let host = ExampleHost::default();
        host.drawer_open.set(true);
        host._preview_reserved_width_px.set(430.0);
        host
    }

    #[test]
    fn preferred_drawer_width_follows_the_host_until_the_divider_is_dragged() {
        let host = settled_host();
        host.clamp_drawer_to_host(1280.0);
        assert_eq!(host._drawer_width_px.get(), 430.0);
        host.drawer_width.set(Size::Percent(50.into()));
        for (host_width, expected) in [
            (1280.0, 640.0),
            (1800.0, 900.0),
            (610.0, 290.0),
            (390.0, 390.0),
            (1280.0, 640.0),
        ] {
            host.clamp_drawer_to_host(host_width);
            assert_eq!(host._drawer_width_px.get(), expected);
        }
        host._pending_drawer_width_px.set(Some(532.0));
        host.commit_pending_resize(1280.0);
        host.clamp_drawer_to_host(1800.0);
        assert_eq!(host._drawer_width_px.get(), 532.0);
    }

    #[test]
    fn resize_coalesces_requests_and_commits_both_panes_together() {
        let host = settled_host();
        for width in [500.0, 520.0, 537.0] {
            host._pending_drawer_width_px.set(Some(width));
        }
        assert_eq!(host._drawer_width_px.get(), 430.0);
        assert_eq!(host._preview_reserved_width_px.get(), 430.0);
        // A final release request is also consumed after the drag has ended.
        assert!(!host._is_resizing_drawer.get());
        host.commit_pending_resize(1280.0);
        assert_eq!(host._drawer_width_px.get(), 537.0);
        assert_eq!(host._preview_reserved_width_px.get(), 537.0);
        assert_eq!(host._pending_drawer_width_px.get(), None);
        host.commit_pending_resize(1280.0);
        assert_eq!(host._drawer_width_px.get(), 537.0);
    }

    #[test]
    fn queued_resize_uses_current_host_bounds_and_rejects_ineligible_layouts() {
        let host = settled_host();
        host._pending_drawer_width_px.set(Some(1000.0));
        host.commit_pending_resize(900.0);
        assert_eq!(host._drawer_width_px.get(), 580.0);
        assert_eq!(host._preview_reserved_width_px.get(), 580.0);
        host._pending_drawer_width_px.set(Some(-50.0));
        host.commit_pending_resize(900.0);
        assert_eq!(host._drawer_width_px.get(), 280.0);
        for mode in 0..4 {
            let host = settled_host();
            match mode {
                0 => host.drawer_open.set(false),
                1 => host.inline_source_viewer.set(false),
                2 => host._compact_drawer.set(true),
                _ => host._preview_reserved_width_px.set(0.0),
            }
            host._pending_drawer_width_px.set(Some(600.0));
            host.commit_pending_resize(1280.0);
            assert_eq!(host._drawer_width_px.get(), 430.0);
            assert_eq!(host._pending_drawer_width_px.get(), None);
        }
    }

    #[test]
    fn only_an_owned_primary_resize_cancels_selection_and_bubbling() {
        let press = |button| Event::new(MouseDown {
            mouse: pax_engine::api::MouseEventArgs {
                x: 850.0, y: 200.0, button, modifiers: vec![],
            },
        });
        let host = settled_host();
        let right = press(MouseButton::Right);
        assert!(!host.begin_resize(&right));
        assert!(!right.cancelled());
        assert!(!right.propagation_stopped());
        let left = press(MouseButton::Left);
        assert!(host.begin_resize(&left));
        assert!(left.cancelled());
        assert!(left.propagation_stopped());
        assert!(host._is_resizing_drawer.get());
        let closed = ExampleHost::default();
        let left = press(MouseButton::Left);
        assert!(!closed.begin_resize(&left));
        assert!(!left.cancelled());
    }

    #[test]
    fn compact_drawer_replaces_preview_at_narrow_widths() {
        assert_eq!(clamped_drawer_layout(390.0, 430.0), Some((true, 390.0)));
    }

    #[test]
    fn glass_labels_follow_the_tint_independently_of_drawer_chrome() {
        assert_eq!(glass_tab_label(Color::from_hex("FFFEFA")), Color::BLACK);
        assert_eq!(glass_tab_label(Color::from_hex("0E121C")), Color::WHITE);
        assert_eq!(glass_tab_label(Color::from_hex("00FF00")), Color::BLACK);
        assert_eq!(glass_tab_label(Color::from_hex("0000FF")), Color::WHITE);
    }

    #[test]
    fn standalone_source_viewer_provides_its_close_tab() {
        assert!(ExampleSourceViewer::default().show_close_tab.get());
    }

    #[test]
    fn opening_reserves_width_only_after_a_settled_endpoint_tick() {
        let mut arrived = false;
        for progress in [0.0, 0.1, 0.35, 0.8, 0.999, 1.0] {
            let (next, reserved) = preview_layout_step(true, progress, true, false, 430.0, arrived);
            assert_eq!(reserved, 0.0, "preview reflowed at {progress}");
            arrived = next;
        }
        assert_eq!(
            preview_layout_step(true, 1.0, true, false, 430.0, arrived),
            (true, 430.0)
        );
        // Explicit dragging still changes the settled split immediately.
        assert_eq!(
            preview_layout_step(true, 1.0, true, false, 520.0, true),
            (true, 520.0)
        );
    }

    #[test]
    fn close_and_interrupted_open_never_reserve_intermediate_widths() {
        assert_eq!(
            preview_layout_step(false, 1.0, true, false, 430.0, true),
            (false, 0.0)
        );
        assert_eq!(
            preview_layout_step(false, 0.6, true, false, 430.0, false),
            (false, 0.0)
        );
        assert_eq!(
            preview_layout_step(true, 0.6, true, false, 430.0, false),
            (false, 0.0)
        );
        assert_eq!(
            preview_layout_step(true, 1.0, true, false, 430.0, false),
            (true, 0.0)
        );
        assert_eq!(
            preview_layout_step(false, 1.0, true, false, 430.0, true),
            (false, 0.0)
        );
    }

    #[test]
    fn compact_and_external_viewers_do_not_reserve_preview_width() {
        assert_eq!(
            preview_layout_step(true, 1.0, true, true, 390.0, true),
            (false, 0.0)
        );
        assert_eq!(
            preview_layout_step(true, 1.0, false, false, 430.0, true),
            (false, 0.0)
        );
        // Returning to desktop allows an endpoint tick before reserving again.
        assert_eq!(
            preview_layout_step(true, 1.0, true, false, 430.0, false),
            (true, 0.0)
        );
    }

    #[test]
    fn wide_drawer_preserves_preview_and_clamps_to_available_space() {
        assert_eq!(clamped_drawer_layout(1_280.0, 430.0), Some((false, 430.0)));
        assert_eq!(
            clamped_drawer_layout(1_280.0, 1_100.0),
            Some((false, 960.0))
        );
    }

    #[test]
    fn source_palette_distinguishes_pax_and_rust_tokens() {
        let cases = [
            (
                "pax",
                "<Text width=24px text=\"Hello\" />",
                vec![
                    (CODE_TYPE, "Text"),
                    (CODE_PROPERTY, "width"),
                    (CODE_NUMBER, "24"),
                    (CODE_STRING, "&quot;Hello&quot;"),
                ],
            ),
            (
                "rust",
                "pub fn update(value: f64) { log!(value); } // note",
                vec![
                    (CODE_KEYWORD, "pub"),
                    (CODE_FUNCTION, "update"),
                    (CODE_FUNCTION, "log"),
                    (CODE_PROPERTY, "value"),
                ],
            ),
        ];
        for (language, code, tokens) in cases {
            let source = ExampleSource {
                label: "test".into(),
                language: language.into(),
                code: code.into(),
            };
            for light in [false, true] {
                let markup = highlighted_code_markup(&source, light);
                for (color, token) in &tokens {
                    assert!(
                        markup.contains(&format!("<span style=\"color:{color}\">{token}</span>"))
                    );
                }
                if language == "rust" {
                    let comment = SourcePalette::for_light_mode(light).comment;
                    assert!(
                        markup.contains(&format!("<span style=\"color:{comment}\">// note</span>"))
                    );
                }
            }
        }
    }

    #[test]
    fn highlighted_source_preserves_escaping_and_plain_identifiers() {
        for light in [false, true] {
            let mut markup = String::new();
            highlight_line(
                "value == other && path::call(\"<é & >\")",
                "rust",
                SourcePalette::for_light_mode(light),
                &mut markup,
            );
            assert!(markup.starts_with("value == other "));
            assert!(markup.contains(" path::<span"));
            assert!(markup.contains("&lt;é &amp; &gt;"));
            assert!(!markup.contains(&format!("color:{CODE_PROPERTY}\">value</span>")));
        }
    }

    #[test]
    fn punctuation_inherits_the_pre_color_without_changing_strings_or_comments() {
        let source = ExampleSource {
            label: "test.rs".into(),
            language: "rust".into(),
            code: r#"<>!(){}[] &lt; "**<&>**"; // </pre> & <script>"#.into(),
        };
        for light in [false, true] {
            let palette = SourcePalette::for_light_mode(light);
            let markup = highlighted_code_markup(&source, light);
            assert!(markup.contains(&format!(
                "color:{0};\">&lt;&gt;!(){{}}[] <span style=\"color:{0}\">&amp;</span>lt; ",
                palette.foreground
            )));
            assert!(markup.contains(&format!(
                "<span style=\"color:{CODE_STRING}\">&quot;**&lt;&amp;&gt;**&quot;</span>; "
            )));
            assert!(markup.ends_with(&format!(
                "<span style=\"color:{}\">// &lt;/pre&gt; &amp; &lt;script&gt;</span>\n</pre>",
                palette.comment
            )));
            assert_eq!(markup.matches("<span").count(), 3);
        }
    }

    #[test]
    fn solarized_roles_use_canonical_values_without_brightening() {
        // Solarized intentionally uses selective contrast, including muted
        // comments; it is not the previous all-tokens-4.5:1 high-contrast palette.
        let dark = SourcePalette::for_light_mode(false);
        let light = SourcePalette::for_light_mode(true);
        assert_eq!(dark.background, "#002b36");
        assert_eq!(light.background, "#fdf6e3");
        assert_eq!((dark.foreground, dark.comment), ("#839496", "#586e75"));
        assert_eq!((light.foreground, light.comment), ("#657b83", "#93a1a1"));
        assert_eq!(
            (CODE_TYPE, CODE_STRING, CODE_KEYWORD, CODE_FUNCTION),
            ("#b58900", "#2aa198", "#859900", "#268bd2")
        );
        for mode in [false, true] {
            let palette = SourcePalette::for_light_mode(mode);
            assert_eq!(
                ExampleSourceViewer::source_background(mode),
                Color::from_hex(&palette.background[1..])
            );
            assert_eq!(
                ExampleSourceViewer::source_foreground(mode),
                Color::from_hex(&palette.foreground[1..])
            );
        }
    }

    #[test]
    fn empty_and_multiple_source_manifests_follow_the_selected_theme() {
        let sources = vec![
            fallback_source(),
            ExampleSource {
                label: "hello.rs".into(),
                language: "rust".into(),
                code: "let x = 1; // hello".into(),
            },
        ];
        for mode in [false, true] {
            let foreground = SourcePalette::for_light_mode(mode).foreground;
            for manifest in [&[][..], sources.as_slice()] {
                for selected in [0, 1, usize::MAX] {
                    let markup = selected_source_markup(manifest, selected, mode);
                    assert!(markup.contains(&format!("color:{foreground};")));
                    let expected = manifest
                        .get(selected.min(manifest.len().saturating_sub(1)))
                        .cloned()
                        .unwrap_or_else(fallback_source);
                    assert_eq!(markup, highlighted_code_markup(&expected, mode));
                }
            }
        }
    }

    #[test]
    fn theme_state_defaults_light_and_does_not_leak_between_hosts_or_change_tabs() {
        let first = ExampleHost::default();
        let sibling = ExampleHost::default();
        assert!(first.source_light_mode.get());
        assert!(first.show_theme_toggle.get());
        assert!(!first.chrome_light_mode.get());
        let viewer = ExampleSourceViewer::default();
        assert!(viewer.source_light_mode.get() && viewer.show_theme_toggle.get());
        assert!(!viewer.chrome_light_mode.get());
        first.selected_source.set(3);
        first.source_light_mode.set(false);
        assert!(sibling.source_light_mode.get());
        assert_eq!(first.selected_source.get(), 3);
        first.source_light_mode.set(true);
        assert_eq!(first.selected_source.get(), 3);
    }

    #[test]
    fn explicitly_bound_theme_is_shared_without_sharing_selection_or_open_state() {
        let page_theme = Property::new(true);
        let first = ExampleHost {
            source_light_mode: page_theme.clone(),
            ..Default::default()
        };
        let sibling = ExampleHost {
            source_light_mode: page_theme.clone(),
            ..Default::default()
        };
        let mobile = ExampleSourceViewer {
            source_light_mode: page_theme.clone(),
            ..Default::default()
        };
        first.selected_source.set(2);
        first.drawer_open.set(true);
        first.source_light_mode.set(false);
        assert!(!page_theme.get());
        assert!(!sibling.source_light_mode.get());
        assert!(!mobile.source_light_mode.get());
        mobile.source_light_mode.set(true);
        assert!(first.source_light_mode.get());
        assert!(sibling.source_light_mode.get());
        assert_eq!(first.selected_source.get(), 2);
        assert_eq!(sibling.selected_source.get(), 0);
        assert!(first.drawer_open.get());
        assert!(!sibling.drawer_open.get());
    }
}

#[pax]
#[engine_import_path("pax_engine")]
#[file("reference/example_source_icon.pax")]
pub struct ExampleSourceIcon {
    pub language: Property<String>,
    pub bright: Property<bool>,
    pub light_mode: Property<bool>,
}

#[pax]
#[engine_import_path("pax_engine")]
#[file("reference/example_host_source_tab.pax")]
pub struct ExampleHostSourceTab {
    pub chrome_light_mode: Property<bool>,
    pub label: Property<String>,
    pub language: Property<String>,
    pub is_title: Property<bool>,
    pub index: Property<usize>,
    pub selected: Property<usize>,
    pub _overflow: Property<f64>,
    pub _progress: Property<f64>,
    pub _reading: Property<bool>,
}

impl ExampleHostSourceTab {
    pub fn measure(&mut self, ctx: &NodeContext) {
        let Some(node) = ctx.expanded_node.upgrade() else {
            return;
        };
        let measured = pax_runtime::node_interface::NodeInterface::from(node).measured_size_property();
        let clip = ctx.bounds_parent.clone();
        let deps = [measured.untyped(), clip.untyped()];
        self._overflow.replace_with(LocalProperty::computed(
            move || measured.get().map_or(0., |(w, _)| (w - clip.get().0).max(0.)),
            &deps,
        ));
    }

    pub fn hover(&mut self, _: &NodeContext, _: Event<MouseMove>) {
        self.marquee(true);
    }

    pub fn leave(&mut self, _: &NodeContext, _: Event<MouseOut>) {
        self.marquee(false);
    }

    pub fn tap(&mut self, ctx: &NodeContext, event: Event<Click>) {
        // Suppress the browser's compatibility mouse move after a tap: it
        // would restart the marquee on rewind. Swipes never reach this handler.
        event.prevent_default();
        self.select_source(ctx, event);
        self.marquee(!self._reading.get());
    }

    pub fn select_source(&mut self, _: &NodeContext, _: Event<Click>) {
        if !self.is_title.get() {
            self.selected.set(self.index.get());
        }
    }

    fn marquee(&self, reading: bool) {
        if self._reading.get() == reading || (reading && self._overflow.get() <= 0.) {
            return;
        }
        self._reading.set(reading);
        let progress = self._progress.local();
        progress.cancel_transitions();
        let remaining = (self._overflow.get() + 18.) * (1. - progress.get());
        let (target, ms, curve) = if reading {
            (1., (remaining * 24.).max(250.), EasingCurve::Linear)
        } else {
            (0., 160., EasingCurve::OutQuad)
        };
        progress.ease_to(target, Duration::Milliseconds(ms.into()), curve);
    }
}

fn fallback_source() -> ExampleSource {
    ExampleSource {
        label: "No source".to_string(),
        language: "text".to_string(),
        code: "No source files were provided.".to_string(),
    }
}

fn selected_source_markup(sources: &[ExampleSource], selected: usize, light: bool) -> String {
    let source = sources.get(selected.min(sources.len().saturating_sub(1)));
    match source {
        Some(source) => highlighted_code_markup(source, light),
        None => highlighted_code_markup(&fallback_source(), light),
    }
}

fn highlighted_code_markup(source: &ExampleSource, light: bool) -> String {
    let palette = SourcePalette::for_light_mode(light);
    let mut out = format!(
        "<pre data-pax-code-markup=\"example-host\" style=\"margin:0; white-space:pre; line-height:18px; color:{};\">", palette.foreground,
    );
    for line in source.code.lines() {
        highlight_line(line, source.language.as_str(), palette, &mut out);
        out.push('\n');
    }
    out.push_str("</pre>");
    out
}

fn highlight_line(line: &str, language: &str, palette: SourcePalette, out: &mut String) {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let rest = &line[index..];
        if rest.starts_with("//") {
            push_span(out, palette.comment, rest);
            return;
        }

        let ch = rest.chars().next().unwrap_or_default();
        if ch == '"' {
            let end = string_end(rest, '"');
            push_span(out, CODE_STRING, &rest[..end]);
            index += end;
            continue;
        }
        if ch == '\'' {
            let end = string_end(rest, '\'');
            push_span(out, CODE_STRING, &rest[..end]);
            index += end;
            continue;
        }
        if ch.is_ascii_digit() {
            let len = token_len(rest, |c| c.is_ascii_digit() || c == '.');
            push_span(out, CODE_NUMBER, &rest[..len]);
            index += len;
            continue;
        }
        if is_ident_start(ch) {
            let len = token_len(rest, is_ident_continue);
            let token = &rest[..len];
            let following = rest[len..].trim_start();
            if is_keyword(token, language) {
                push_span(out, CODE_KEYWORD, token);
            } else if token.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                push_span(out, CODE_TYPE, token);
            } else if following.starts_with('(')
                || (following.starts_with('!') && !following.starts_with("!="))
            {
                push_span(out, CODE_FUNCTION, token);
            } else if (following.starts_with('=') && !following.starts_with("=="))
                || (following.starts_with(':') && !following.starts_with("::"))
            {
                push_span(out, CODE_PROPERTY, token);
            } else {
                escape_html_into(out, token);
            }
            index += len;
            continue;
        }
        // Plain punctuation inherits the pre's foreground. Keep '&' isolated:
        // Swift decodes entities per run, so merging "&amp;lt;" would yield "<".
        if ch == '&' {
            push_span(out, palette.foreground, &rest[..ch.len_utf8()]);
            index += ch.len_utf8();
            continue;
        }

        escape_html_into(out, &rest[..ch.len_utf8()]);
        index += ch.len_utf8();
    }
}

fn string_end(input: &str, quote: char) -> usize {
    let mut escaped = false;
    for (offset, ch) in input.char_indices().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            return offset + ch.len_utf8();
        }
    }
    input.len()
}

fn token_len(input: &str, predicate: impl Fn(char) -> bool) -> usize {
    input
        .char_indices()
        .find_map(|(offset, ch)| (!predicate(ch)).then_some(offset))
        .unwrap_or(input.len())
}

fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_ascii_alphabetic()
}

fn is_ident_continue(ch: char) -> bool {
    is_ident_start(ch) || ch.is_ascii_digit()
}

fn is_keyword(token: &str, language: &str) -> bool {
    matches!(
        token,
        "as" | "bind"
            | "break"
            | "const"
            | "continue"
            | "else"
            | "enum"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "return"
            | "self"
            | "Self"
            | "slot"
            | "struct"
            | "true"
            | "type"
            | "use"
            | "where"
            | "while"
    ) || (language == "pax" && matches!(token, "import" | "settings"))
}

fn push_span(out: &mut String, color: &str, text: &str) {
    out.push_str("<span style=\"color:");
    out.push_str(color);
    out.push_str("\">");
    escape_html_into(out, text);
    out.push_str("</span>");
}

fn escape_html_into(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
}
