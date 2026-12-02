pub mod api;
pub mod cartridge;
mod click_outside;
pub mod component;
pub mod conditional;
pub mod constants;
/// Container-facing child ontology and geometry seams.
pub mod container;
#[cfg(feature = "designtime")]
pub mod designtime_support;
pub mod engine;
pub mod form_event;
pub mod layout;
#[cfg(feature = "3d")]
pub mod mesh_assets;
mod mouse_input;
mod wheel_input;
pub mod node_query;
pub mod node_inspection;
pub mod work_profile;
mod presentation;
pub mod properties;
mod render_instrumentation;
pub mod rendering;
pub mod repeat;
pub mod router;
pub mod scene_geometry;
#[cfg(feature = "shaders")]
pub mod shader_effect;
#[cfg(feature = "shaders")]
pub use shader_effect::bind_shader_effect;
#[cfg(feature = "3d")]
mod camera;
pub mod settings_motion;
pub mod slot;
#[cfg(feature = "3d")]
pub mod spatial;
mod store;
#[cfg(test)]
mod test_support;
pub mod viewport_proximity;
#[cfg(feature = "3d")]
mod visibility;

pub use crate::cartridge::*;
pub use crate::component::*;
pub use crate::conditional::*;
pub use crate::container::*;
pub use crate::engine::*;
pub use crate::layout::*;
pub use crate::node_query::{AnimatedNodeMove, NodeError, NodeKey, NodeQuery, NodeRef};
pub use crate::properties::*;
pub use crate::rendering::*;
pub use crate::repeat::*;
pub use crate::router::*;
pub use crate::settings_motion::*;
pub use crate::slot::*;
#[cfg(feature = "3d")]
pub use crate::spatial::*;

#[allow(unused)]
pub static DEBUG_TEXT_GREEN_BACKGROUND: bool = false;
