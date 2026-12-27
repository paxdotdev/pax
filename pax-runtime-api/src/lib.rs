//! Public runtime API types shared across Pax crates, user components, and platform backends.
//!
//! Most names are reexported at the crate root for compatibility, while their source modules
//! provide the browsing ontology used by the generated API docs.

pub mod async_runtime;
pub use async_runtime::{
    AsyncError, AsyncLimits, AsyncScope, Closed, Completion, GuardedPublisher, TaskControl,
    TaskOutcome, TaskStatus, TrySendError, UiSender, UiSubscription,
};
pub mod loading;
pub use loading::{
    LoaderContext, LoaderDownload, LoaderKind, LoaderMount, LoaderStage, LoaderState,
};

pub mod application_shutdown;
pub use application_shutdown::{ShutdownComplete, ShutdownTicket};
pub mod application;
pub use application::{
    AppClosed, AppContext, AppOptions, AppPhase, AppResult, InitContext, StopReason,
    HOST_MESSAGE_LIMIT,
};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Display;
use std::hash::{Hash, Hasher};
use std::ops::{Add, Deref, Mul, Neg, Sub};
use std::rc::{Rc, Weak};
use std::time::Instant;

use crate::constants::COMMON_PROPERTIES_TYPE;
use crate::math::Space;
use kurbo::BezPath;
pub use paste;
pub use pax_message::serde;
pub use pax_message::*;
pub use pax_value::numeric::Numeric;
pub use pax_value::{CoercionRules, ImplToFromPaxAny, PaxValue, ToPaxValue};
use properties::{PropertyValue, UntypedProperty};
use serde::{Deserialize, Serialize};

pub mod animation;
pub mod camera;
pub mod color;
pub mod clipboard;
pub mod constants;
pub mod cursor;
pub mod drawing;
pub mod events;
pub mod hit;
pub mod layout;
pub mod math;
#[cfg(feature = "3d")]
pub mod mesh3;
pub mod pax_value;
pub mod platform;
pub mod properties;
pub mod rendering;
#[cfg(feature = "shaders")]
pub mod shader_effect;
pub mod store;
pub mod transform;
pub mod unit_value;
pub mod variables;
#[cfg(feature = "3d")]
pub mod visibility;

pub use animation::*;
pub use camera::CameraMode;
pub use color::*;
pub use clipboard::{Clipboard, ClipboardError, ClipboardReply};
pub use drawing::*;
pub use events::*;
pub use hit::HitShape;
pub use layout::*;
pub use pax_value::functions;
pub use pax_value::functions::register_function;
pub use pax_value::functions::Functions;
pub use pax_value::functions::HelperFunctions;
pub use platform::*;
pub use properties::{LocalProperty, Property, PropertyBinding, PropertyGraph, Published};
pub use rendering::*;
#[cfg(feature = "shaders")]
pub use shader_effect::*;
pub use store::*;
pub use transform::*;
pub use unit_value::*;
pub use variables::*;

/// Whether the target runtime includes spatial scene composition.
/// Compiler vocabulary and serialized values are independent of this capability.
pub const SUPPORTS_3D: bool = cfg!(feature = "3d");
