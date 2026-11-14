## D-pending: parity gaps closed - firework dye damage > 15, special recipe results with NBT, Double/Float.toString

**What.** Three queued parity items (BUGS-QUEUED), each with an oracle golden and a differential test.

1. **Firework star / fade with dye damage outside 0..15 is not a bug, it is the original's exception.** `FireworksRecipe.matches`
   reads `DyeItem.COLORS[damage]` (an `ArrayIndexOutOfBoundsException`) while a client packet sets a crafting slot; a creative
   client can send any positive damage (the creative-slot packet refuses negative ones). In the original `ConnectionListener.tick`
   catches it, logs "Failed to handle packet" and kicks the sender ("Internal server error"); an integrated (memory) connection
   crashes the server instead. The Rust panic in `crafting.rs::firework_color` is contained exactly like that (`crash.rs`):
   probes `fwdye` (star: gunpowder + dye 40) and `fwdyef` (faded star + dye 40), 90 ticks, both players, identical to the golden
   (the kick packet 255 "Internal server error" at tick 52, the second player gone, the first player unaffected). Only the panic
   text changed to the JVM's (`java.lang.ArrayIndexOutOfBoundsException: 40`, also for a negative index).
2. **Special recipe results with their tags** (`recipenbt`, `oracle_recipenbt`): 4125 grids (leather armour: every piece, five
   colour states, every dye and pair, random triples to eight; stars, faded stars, rockets: every dye and modifier, random mixes,
   too many of anything; map copies; map zoom) in random cells, results compared as `ItemStack.writeNbt` bytes. Identical, no
   code change. The plain recipe table is the existing `recipes` suite (5500 grids).
3. **`Double.toString` / `Float.toString`** (`doubletostr`, `oracle_doubletostr`): about 80 000 doubles and 20 000 floats (specials,
   both zeros, NaN payloads, every power of two and ten +-2 ulps, the 1e-3 / 1e7 switches, integers, halves, ties, subnormals,
   random bits, random decimals), exact string comparison against JDK 8.

**Harness note.** `PlayerProbe.Fake.getAddress()` returns null, which makes the original's "Failed to handle packet" log line throw
(`player.getIp()`); `ScenarioFwdye` swaps the second player's connection for a wrapper with an address (reflection on the handler's
`connection`), so a non-local kick can be probed at all. The first player (a local connection) cannot be kicked: the original crashes.

**Alternatives.** Making `firework_color` return a default instead of panicking would diverge from the original (no kick); not done.
