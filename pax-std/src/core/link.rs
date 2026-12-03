#![allow(unused)]
use crate::Rectangle;
use pax_engine::api::cursor::CursorStyle;
use pax_engine::api::LocalProperty;
use pax_engine::api::{Click, MouseOut, MouseOver, Property};
use pax_engine::api::{Event, NavigationTarget};
use pax_engine::*;
use pax_runtime::api::NodeContext;
use pax_runtime::bind_content_autosize;

#[pax]
#[engine_import_path("pax_engine")]
#[inlined(
    slot()
    <Rectangle id=_link_raycast_ignore fill={paint: TRANSPARENT, material: {Material::unlit()}}/>

    @settings {
        @mouse_over: self.mouse_over
        @mouse_out: self.mouse_out
        @mount: on_mount
        @click: on_click
    }

)]
/// Navigates to a URL when a click or tap reaches this component through its
/// authored parent chain. Content projected through another component's slot
/// keeps its original event ancestry.
///
/// `Link` remains router-agnostic: it writes a URL, while `Router` and `Route`
/// declaratively read the current location. On web targets, same-origin
/// `target=Current` navigation can be serviced through client-side history
/// updates instead of a full document reload. Paths declared in Cargo metadata's
/// `[package.metadata.pax.web].server_owned_prefixes` use ordinary browser
/// navigation instead, preserving the query and fragment. The hosting server
/// must separately serve those paths. This web setting does not change native
/// routing or `target=New` behavior.
#[pax_document(link)]
pub struct Link {
    /// Destination URL.
    pub url: Property<String>,
    /// Whether to open the URL in the current or a new browsing context.
    pub target: Property<Target>,
    /// Automatically sizes the link wrapper to its slotted content when possible.
    pub autosize: Property<bool>,
    /// Optional override for whether autosize manages the `x` axis.
    pub autosize_x: Property<Option<bool>>,
    /// Optional override for whether autosize manages the `y` axis.
    pub autosize_y: Property<Option<bool>>,
    // Keep the projected count available to existing property readers.
    pub _projected_children: Property<usize>,
}

/// Navigation target for `Link`.
#[pax]
#[engine_import_path("pax_engine")]
pub enum Target {
    /// Navigate in the current window or tab.
    #[default]
    Current,
    /// Navigate in a new window or tab.
    New,
}

impl From<Target> for NavigationTarget {
    fn from(value: Target) -> Self {
        match value {
            Target::Current => NavigationTarget::Current,
            Target::New => NavigationTarget::New,
        }
    }
}

impl Link {
    // Keep slot count and autosizing reactive as the caller changes its content.
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let s = ctx.projected_children_count.clone();
        let deps = [s.untyped()];
        self._projected_children
            .replace_with(LocalProperty::computed(move || s.get(), &deps));
        let Some(expanded_node) = ctx.expanded_node.upgrade() else {
            return;
        };
        bind_content_autosize(
            &expanded_node,
            ctx,
            "link autosize",
            self.autosize.local(),
            self.autosize_x.local(),
            self.autosize_y.local(),
        );
    }

    // Dispatches navigation through the active runtime context.
    pub fn on_click(&mut self, ctx: &NodeContext, _event: Event<Click>) {
        ctx.navigate_to(&self.url.get(), self.target.get().into());
    }

    // Uses a pointer cursor while hovering the link.
    pub fn mouse_over(&mut self, ctx: &NodeContext, _event: Event<MouseOver>) {
        ctx.set_cursor(CursorStyle::Pointer);
    }

    // Restores the default cursor after hover.
    pub fn mouse_out(&mut self, ctx: &NodeContext, _event: Event<MouseOut>) {
        ctx.set_cursor(CursorStyle::Auto);
    }
}
