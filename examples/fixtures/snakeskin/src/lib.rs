pub use pax_kit::Snakeskin;

#[cfg(feature = "demo")]
pub mod demo;
#[cfg(feature = "demo")]
pub use demo::Example;
#[cfg(feature = "demo")]
pax_kit::runnable! { root: crate::demo::Example }
