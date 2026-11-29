# Circuit board

An interactive illustration of its own component tree, built from lit cuboids, traces, and ellipsoidal solder joints. The packages depict `CircuitBoard`, its loop over chips, and the `CircuitPackage`, `Text`, loop, and `CircuitPin` elements inside. Cyan, magenta, and yellow signals follow the copper traces from the connector to the leaves.

Run `pax-cli run --path examples/fixtures/circuit-board --target web` from the repository root. Drag sideways to turn the board over and read the back-face inscription. Vertical touch gestures remain available for scrolling. The GPU view rocks gently when idle; the CPU fallback is a static front view.

The [3D guide](../../../pax-docs/book/src/layout-responsiveness.md#turn-a-circuit-board-over) embeds this fixture. Start in [the board template](src/circuit_board.pax) for the assembly, or [CircuitPin](src/circuit_pin.pax) for a single lead and its solder joints. The [font notes](assets/fonts/README.md#circuit-greek) document the reverse inscription’s font and license.
