pub extern crate pax_macro;
pub use pax_macro::*;

pub use log;
pub use pax_language;
pub use pax_manifest;
pub use pax_message;
pub use pax_runtime;
pub use pax_runtime::api;
pub use pax_runtime::api::math;
pub use pax_runtime::api::serde;
pub use pax_runtime::api::CoercionRules;
pub use pax_runtime::api::PaxValue;
pub use pax_runtime::api::ToPaxValue;
pub use pax_runtime::api::{LocalProperty, Property};
pub use pax_runtime::engine::node_interface::*;
pub use pax_runtime::layout as node_layout;
pub use pax_runtime::rendering;
pub use pax_runtime::Container;
pub use pax_runtime::ContainerFrame;
pub use pax_runtime::Slot;
pub use pax_runtime::{AnimatedNodeMove, NodeError, NodeKey, NodeQuery, NodeRef};

#[cfg(feature = "designtime")]
pub use pax_designtime;

#[cfg(feature = "web")]
pub use {pax_chassis_web, wasm_bindgen, wasm_bindgen_futures};

#[cfg(any(
    feature = "macos",
    feature = "ios",
    feature = "windows",
    feature = "linux",
    feature = "android"
))]
pub use pax_chassis_common;

#[cfg(feature = "json")]
pub use serde_json;

// The procedural macro emits paths through this facade. Import the alias
// inside each expansion so direct and renamed pax-kit dependencies both work.
#[doc(hidden)]
pub use crate as __paxel_engine;

mod declarative_macros {
    /// Create a reactive [`LocalProperty`](crate::LocalProperty) from a PAXEL formula.
    ///
    /// Use `self.field` for component properties and bare names for local handles.
    /// The macro parses the formula at compile time and captures the referenced
    /// properties in the current UI graph. As in templates, the target type
    /// determines how the evaluated PAXEL value is converted.
    ///
    /// ```
    /// use pax_engine::{paxel, LocalProperty};
    /// # pax_engine::api::Functions::register_all_functions();
    /// let playing = LocalProperty::new(true);
    /// let animated = LocalProperty::new(false);
    /// let running: LocalProperty<bool> = paxel!{playing && animated};
    /// assert!(!running.get());
    /// animated.set(true);
    /// assert!(running.get());
    /// ```
    ///
    /// A watch can also take a temporary expression directly.
    ///
    /// ```
    /// # use pax_engine::{api::NodeContext, paxel, Property};
    /// # fn install(ctx: &NodeContext, fraction: &Property<f64>) {
    /// ctx.watch(&paxel!{fraction >= 0.70}, |previous, visible: bool| {
    ///     if previous == Some(false) && visible {
    ///         // Entered after the initial observation.
    ///     }
    /// });
    /// # }
    /// ```
    #[macro_export]
    macro_rules! paxel {
        ($($tokens:tt)*) => {{
            use $crate::__paxel_engine;
            $crate::pax_macro::__paxel!($($tokens)*)
        }};
    }

    #[macro_export]
    macro_rules! pax_struct {
        ($name:ident { $($field:ident : $value:expr),* $(,)? }) => {
            $name {
                $(
                    $field: Property::new($value),
                )*
            }
        };
    }
}

#[cfg(feature = "linux")]
pub use pax_chassis_linux;
#[cfg(feature = "windows")]
pub use pax_chassis_windows;
#[cfg(feature = "web")]
#[doc(hidden)]
pub use wasm_split_helpers;

#[cfg(feature = "android")]
pub use pax_chassis_android;
