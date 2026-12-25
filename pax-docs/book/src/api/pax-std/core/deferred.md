# core::deferred
<!-- summary: API docs for pax-std::core::deferred. -->
<!-- tags: api, pax-std -->

## Structs
### `Deferred`
Prepare the first presentation of a group of children over one or more frames.

Put this inside an `if` to prepare on each opening. Removing an unseen group
cancels its work. Mounted children can run setup before they become visible.
Keep immediately interactive controls, such as a close button, outside it.

Sizing follows Group. An intrinsic extent can arrive several frames later.
Explicit dimensions still constrain their axes. Content outside the viewport
can finish later if the visible layout does not depend on its size.

#### Properties
##### `autosize`
Type: `Property`<`bool`>

Measure omitted dimensions from the children once their layout is ready.

##### `autosize_x`
Type: `Property`<`Option`<`bool`>>

Override automatic measurement of an omitted width.

##### `autosize_y`
Type: `Property`<`Option`<`bool`>>

Override automatic measurement of an omitted height.
