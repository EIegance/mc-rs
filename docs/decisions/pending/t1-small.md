## D-pending: T1 small items (testpar hard timeout, primed TNT brightness, written book title)

**What.**
1. `tools/scripts/testpar.py`: every test process has a hard wall-clock limit. Default 600 s (release) and 1200 s (checked);
   `LONG_TEST_TIMEOUT_S` gives the soaks (name contains "soak") 2400 s (the slowest soaks ran 520-560 s on the VM).
   `--test-timeout S` overrides all limits (0 = none). On expiry the whole process tree is killed (POSIX: the test runs in its
   own session and `os.killpg(SIGKILL)`; Windows: `taskkill /T /F`), the result is `FAIL (timeout)`, the log gets a
   `TIMEOUT after N s` line, and the report lists it under `timeouts`. Grandchildren that leave the process group (setsid)
   are not reached: none of our tests do that.
2. `PrimedTntRenderer` (`crates/client/src/entity_render.rs`, `render_tnt`): the block is drawn with
   `entity.getBrightness(tickDelta)` (the brightness table at the entity's cell, `v.brightness`), not the entity-level 1.0.
   The white flash keeps 1.0 (vanilla `renderAsItem(Block.TNT, 0, 1.0F)`).
3. Written book (387): `item_render::written_book_title` (`WrittenBookItem.getName`: the NBT `title`, used by `hover_name`
   and as the tooltip's first line) and `written_book_author_line` (`addHoverText`: gray `book.byAuthor` right after the name,
   before the enchantments). Scenes: `invbook=<slot>:<title>[:<author>]` puts the tags on a stack (Java probe SceneShot and the
   Rust scene loader).

**Why.** Q26 leftover (TNT lit by a torch drew full bright). Q27 leftover (a titled book was named "Written Book").
The vanilla source is `reference/src/client/net/minecraft/client/render/entity/PrimedTntRenderer.java` and
`reference/src/client/net/minecraft/item/WrittenBookItem.java`.

**Alternatives.** Timeouts through `subprocess.run(timeout=...)` would leave the test's children running (and a cargo test
binary may hold a child). Polling `wait4(WNOHANG)` costs ~0.2 s per test of latency; the timer + `waitid(WNOWAIT)` does not.
Per-profile constants only (no name table) would kill the 520-560 s soaks under load.

**Evidence.**
- testpar timeout unit tests, Windows (`python -I tools/scripts/test_testpar.py`): 6 tests OK, 6.4 s. The tree test
  checks that a grandchild started by the test is dead after the kill.
- Linux: `remote.py test --vm gcp -- --profile release -k oracle_breed --test-timeout 1` gives
  `FAIL (timeout) 1.0s ... oracle_breed` and `TIMEOUT after 1 s: the test's process tree was killed`; exit 1.
- Scene `tnt_cave` (a stone room with one standing torch; e1 3 blocks from the torch, e2 about 6; fuse 40 flashes, 45 does not):
  `screens.py all tnt_cave` mismatch 0.000 %, max 0.
- Scene `book_gui_tip` (hotbar slot 3 titled "My Book" by "Steve", slot 2 untitled): 0.000 % with `mask=336,358,406,389`.
  Unmasked it was 0.300 % (1230 px, all in x 338..405, y 360..387: the two book slots). Books always glint and the glint
  scrolls with the wall clock (`Minecraft.getTime() % 3000`), which no scene pins, so the mask leaves exactly the two slots
  out; the tooltip (x 407 on) is compared.
- Unit: `a_written_book_is_named_after_its_title_and_tagged_with_its_author` (client, GCP); `-p client` 560 passed, 0 failed.
- Clippy: `remote.py clippy --vm gcp` CLIPPY OK.

**Open.** `remote.py test` on the VM runs testpar's timeouts; a long soak that needs more than 2400 s would now fail
with FAIL (timeout) instead of hanging: raise the table entry if one legitimately runs longer.
