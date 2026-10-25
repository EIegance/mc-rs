## D-pending: dropped items drawn at the tick rate (item-framerate)

**What.** User report 2026-10-25: "dropped items in view render at a much lower frame rate". Cause: in the client's tick
(`game/remote.rs::tick_remote`) the items the server told about were moved by `World.client_item_tick` in the entity phase,
and the network phase after it (`Entities::tick` -> `tick_entity`) then stored `prev = pos` for every entity. For an item that
store ran AFTER its move, so `prev == pos` at every draw and `entity_render::position` (`prev + (pos - prev) * partial`) had
nothing to interpolate: items stepped once per tick (20 Hz) while mobs, arrows, orbs and carts (whose motion is inside
`tick_entity`, after the store) were smooth.

**Vanilla.** `World.tickEntity` stores `lastTickPos = pos` immediately before `onUpdate`, and `RenderItem` draws at
`lastTickPos + (pos - lastTickPos) * partialTicks`. The port's two phases had split the store from the move for items only.

**Fix.** The item loop moved into `Entities::tick_items` (net_client/entities.rs), which stores `prev = pos` right before each
item's `client_item_tick`; `tick_entity` no longer stores it for `Entity::Item`. Nothing else changes: `ticks` is still counted in
`tick_entity` (the item's lava/merge `ticks % 25` check reads the same value as before), spawn/teleport packets still pin `prev`.

**Not the cause (checked).** The render transform (`render_item_forced`: `(age + partial)` bob and spin, `v.partial`) is vanilla;
GFXFIX-1, item sink, entity batches and dry sink all receive the same `position(e, partial)`.

**Alternatives.** Moving the item tick into `tick_entity` (the real `updateEntities` order) would change the order of item
physics against the network packets of the same tick; not done, no parity change wanted in a render fix.

**Evidence.** `a_dropped_item_is_drawn_between_its_last_and_current_position` failed before (drawn at 63.96 = pos, want 64 at
partial 0) and passes; `the_other_moving_entities_are_drawn_between_their_last_and_current_position` (arrow, snowball, TNT, falling
sand, minecart, orb: partial 0, .25, .5, .75, 1) passes unchanged by the fix. Item frame items are drawn with tickDelta 0 by vanilla.
