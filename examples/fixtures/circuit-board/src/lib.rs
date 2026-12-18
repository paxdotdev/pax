use pax_kit::*;

// Host cartridges refer to the board and its child components by module path.
pub mod circuit_board;
pub mod circuit_logo;
pub mod circuit_package;
pub mod circuit_pin;
pub use circuit_board::CircuitBoard;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("lib.pax")]
pub struct Example {}
