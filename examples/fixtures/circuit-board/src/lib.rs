use pax_kit::*;

mod circuit_board;
mod circuit_logo;
mod circuit_package;
mod circuit_pin;
use circuit_board::CircuitBoard;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("lib.pax")]
pub struct Example {}
