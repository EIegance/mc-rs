## D-pending: PERF-7 - the rest of the visible entity models native (SOD-18 step 2): nothing left to convert, no code landed

**Finding.** The premise (model types still on the GL emulation path) is out of date, as SOD-18 step 1 already found for the GL list replay. Every model
class in `entity_model.rs`, `animal_models.rs`, `mob_models.rs`, `vehicle_models.rs` (Quadruped, Chicken, Humanoid, Creeper, Spider, Slime, Squid, Bat,
Wolf, Horse, Villager, IronGolem, SnowGolem, Ghast, MagmaCube, Wither, Blaze, Witch, Silverfish, Ocelot, Minecart, Boat, Crystal, Dragon) opens an
`mx::region()` and `Part::render` opens its own when it is the outermost: all part matrices and part draws are native (N1b) and, with `emu_thread`,
batched (SOD-18). There is no model type to "convert one by one". What stays GL calls is outside the model classes: the renderers' entity-level
transform (`render_living_with`: push, translate, applyRotation, applyScale, pop; the same in `vehicle_render.rs`, `block_entity_render.rs`,
`equipment_render.rs`) and the state calls (colour, enable / disable, depth mask, active texture, multi-tex-coord, blend, bind).

**Tried (exact, reverted).** The living prelude (about 8 matrix calls per mob, 742 of the 4 799 calls a frame in `n1_mobs`) as one native region
(`mx::outer()`, same bits: the region writes the product back to the emulator). `MC_GFX_DIFF=vk_native_model_walk` 300 cameras x 5 entity scenes
(n1_mobs, occl_open, ents_players / hostile / passive): 0 differing. A/B (5 interleaved rounds, 1280x720, modern tier, PC RTX 4060 Ti, median of the
per-frame medians; step1 = SOD-18 as landed, walk = with the prelude region), main CPU / entities span ms:
`n1_mobs` 0.560 / 0.335 -> 0.551 / 0.341; `occl_open` 0.746 / 0.536 -> 0.764 / 0.551; `occl_zoo2` 0.359 / 0.149 -> 0.361 / 0.152.
Calls handed over fall 4 799 -> 4 329 but the walk batches rise 145 -> 369 a frame (each prelude is cut off from the model's region by a state
call: `Enable(RESCALE_NORMAL)`, colour, texture bind), so the saving is eaten by the extra batch flushes. Break-even, not shipped.

**Why the rest is small.** A queued call is an arena write (`Threaded::push`, ~5 ns): SOD-18 removed 25 166 queue entries for -0.116 ms main. The
12-14 k calls a frame left in `occl_open` are worth about 0.1 ms main plus 0.1 ms on the worker at the same price, i.e. at most ~10 % of a
0.95 ms frame (estimate, not measured), for a state-op format in the walk buffer (colour, caps, depth mask, active texture, blend, bind, tex coord).
A sampling profile of `occl_open` is flat: `walk::Buf::put` 2.3 %, `Emu::walk_take` 2.2 %, `render_living_with` 1.6 %, `Part::render_in` 1.4 %.
The survey's "-0.5..0.8 ms" had no measured basis (see the SOD-18 note: it assumed a GL replay that no longer exists).

**Open / next if wanted.** (1) State ops in the walk buffer (ordered with the region ops, same worker closures, so exact by construction): the only
way to merge the 145-369 batches/frame and drop most of the 12 k queue entries; est. <= 0.1-0.2 ms main in mob crowds. (2) Fewer source calls: the
`for layer in 0..4 { Color4f(bright..) }` style repeats in the renderers (needs a GL-trace-neutral guard). Neither is in this slice.
