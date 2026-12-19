# core::overlay
<!-- summary: API docs for pax-std::core::overlay. -->
<!-- tags: api, pax-std -->

## Structs
### `Overlay`
Contributes viewport-local content above the ordinary scene. Multiple
declarations compose in authored traversal order, with earlier content above
later content. Its declaration still owns its lifetime and reactive scope.
The root camera still projects the content, including transferred nodes.

#### Properties
##### `screen_space`
Type: `Property`<`bool`>

Ignore the root camera for fixed screen controls. Defaults to false.
