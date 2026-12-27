# core::deferred
<!-- summary: API docs for pax-std::core::deferred. -->
<!-- tags: api, pax-std -->

## Structs
### `Deferred`
Prepare the first presentation of a group of children over one or more frames.

Put this inside an `if` to prepare on each opening. Removing an unseen group
cancels its work. Mounted children can run setup before they become visible.
Keep immediately interactive controls, such as a close button, outside it.

Add one direct `LoaderPax`, `LoaderBasic` or custom `Loader` for an
indicator sized to this boundary. Its exit delays content input without
holding back surrounding controls or contributing to measurement.

Sizing follows Group. An intrinsic extent can arrive several frames later.
Explicit dimensions still constrain their axes. Content outside the viewport
can finish later if the visible layout does not depend on its size.

#### Properties
##### `preflight`
Type: `Property`<[`Duration`](../../../api/pax-runtime-api/animation.md#duration)>

Upper allowance for nearby content after visible layout is ready.
Defaults to zero. Unused time never holds back the first presentation.

##### `autosize`
Type: `Property`<`bool`>

Measure omitted dimensions from the children once their layout is ready.

##### `autosize_x`
Type: `Property`<`Option`<`bool`>>

Override automatic measurement of an omitted width.

##### `autosize_y`
Type: `Property`<`Option`<`bool`>>

Override automatic measurement of an omitted height.

---

### `Loader`
Temporary presentation while a live Deferred or ordinary Route prepares.

Place directly inside a Deferred, Router or Route. Use the built-ins
directly for a single indicator or put custom content inside this slot.
Custom descendants inherit `@loader` and `ctx.loader()`. Loader content
is separate from the prepared subtree, its slots and intrinsic size.
An empty `<Loader/>` overrides an inherited Router indicator with silence.
Initial Web startup uses the application's configured loading screen.
