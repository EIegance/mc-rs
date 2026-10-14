package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "namedcont" (D193): containers placed from an item with a display name keep it ({@code hasCustomHoverName} →
 * {@code setCustomName(getHoverName())} in {@code FurnaceBlock}, {@code ChestBlock}, {@code DispenserBlock},
 * {@code HopperBlock} and {@code BrewingStandBlock.onPlaced}). At 5 the player gets named items ({@code givenamed}): a
 * furnace, two chests, a dispenser, a dropper, a hopper, a brewing stand and a trapped chest, an unnamed chest and a
 * furnace named with the empty string (and, at 100, a dropper named with the empty string; at 110 a chest named
 * differently beside the named single chest, and an unnamed brewing stand, dispenser and hopper). They are placed on the stone floor (survival; row 1: furnace, chest, dispenser,
 * dropper, hopper, brewing stand, a chest; row 2: a named chest beside a named chest, an unnamed chest beside a named one;
 * row 3: the trapped chest and the furnace with the empty name), then each is opened with the empty hand (the window's name and
 * its custom-name flag go out: the first half of a double chest that has a name gives it, else the second) and closed. At
 * 148 the saved chunk is recorded ({@code bechunk}: the {@code CustomName} of each block entity as saved). The static
 * {@code Item.random} is pinned at tick 1. A second player watches from 40.
 */
final class ScenarioNamedcont extends StageMode {
    int win = 0;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 195);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            giveNamedAt(5, 0, 61, 1, 0, "Furn");
            giveNamedAt(5, 1, 54, 4, 0, "Chst");
            giveNamedAt(5, 2, 23, 1, 0, "Disp");
            giveNamedAt(5, 3, 158, 1, 0, "Drop");
            giveNamedAt(5, 4, 154, 1, 0, "Hopp");
            giveNamedAt(5, 5, 379, 1, 0, "Brew");
            giveNamedAt(5, 6, 146, 1, 0, "Trap");
            giveAt(5, 7, 54, 1, 0);
            giveNamedAt(5, 8, 61, 1, 0, "");
            buildPlan();
        }
        if (c.i == 148) {
            for (int cx = (px - 3) >> 4; cx <= (px + 3) >> 4; cx++) {
                for (int cz = (pz + 1) >> 4; cz <= (pz + 4) >> 4; cz++) saveChunk(c, cx, cz);
            }
        }
        runGives(c);
        runNamedGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    /** Opens the container at (x, py, z) with the empty hand and closes its window two ticks later. */
    void open(int t, int x, int z) {
        click(t, x, py, z, 1);
        close(t + 2, ++win);
    }

    void buildPlan() {
        int f = py - 1;
        int r1 = pz + 1, r2 = pz + 2, r3 = pz + 3;
        int t = 8;
        // row 1: furnace, dispenser, dropper, hopper, brewing stand, a named chest
        select(t, 0);
        click(t + 2, px - 3, f, r1, 1);
        select(t + 4, 2);
        click(t + 6, px - 2, f, r1, 1);
        select(t + 8, 3);
        click(t + 10, px - 1, f, r1, 1);
        select(t + 12, 4);
        click(t + 14, px, f, r1, 1);
        select(t + 16, 5);
        click(t + 18, px + 1, f, r1, 1);
        select(t + 20, 1);
        click(t + 22, px + 3, f, r1, 1);
        // row 2: two named chests side by side; an unnamed chest and a named one beside it
        click(t + 24, px - 3, f, r2, 1);
        click(t + 26, px - 2, f, r2, 1);
        select(t + 28, 7);
        click(t + 30, px, f, r2, 1);
        select(t + 32, 1);
        click(t + 34, px + 1, f, r2, 1);
        // row 3: the trapped chest, the furnace with the empty name
        select(t + 36, 6);
        click(t + 38, px + 3, f, r3, 1);
        select(t + 40, 8);
        click(t + 42, px - 1, f, r3, 1);
        // the empty hand: slot 8 held the last item
        select(t + 44, 8);
        int u = t + 46;
        open(u, px - 3, r1);
        open(u + 4, px - 2, r1);
        open(u + 8, px - 1, r1);
        open(u + 12, px, r1);
        open(u + 16, px + 1, r1);
        open(u + 20, px + 3, r1);
        open(u + 24, px - 3, r2);
        open(u + 28, px - 2, r2);
        open(u + 32, px, r2);
        open(u + 36, px + 1, r2);
        open(u + 40, px + 3, r3);
        open(u + 44, px - 1, r3);
        // a dropper named with the empty string (the dispenser's hasCustomName only tests for null): placed, opened
        giveNamedAt(100, 0, 158, 1, 0, "");
        select(102, 0);
        click(104, px + 2, f, r3, 1);
        open(106, px + 2, r3);
        // a chest named differently beside the single named chest (a double chest: the first half's name wins), then a brewing
        // stand, a dispenser and a hopper with no name
        giveNamedAt(110, 0, 54, 1, 0, "Chs2");
        giveAt(110, 1, 379, 1, 0);
        giveAt(110, 2, 23, 1, 0);
        giveAt(110, 3, 154, 1, 0);
        select(112, 0);
        click(114, px + 2, f, r1, 1);
        open(116, px + 3, r1);
        select(120, 1);
        click(122, px - 3, f, pz + 4, 1);
        select(124, 2);
        click(126, px - 1, f, pz + 4, 1);
        select(128, 3);
        click(130, px + 1, f, pz + 4, 1);
        select(132, 4);
        open(134, px - 3, pz + 4);
        open(138, px - 1, pz + 4);
        open(142, px + 1, pz + 4);
    }
}
