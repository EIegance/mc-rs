package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativeplace" (D193): a creative player places blocks and items. {@code ServerPlayerInteractionManager.useBlock}
 * calls {@code ItemStack.useOn} and puts the stack's damage and size back, so no stack is used up and no tool wears. At 3
 * the player's game mode becomes creative (the real {@code setGameMode}: game event 3). Slots 0 to 8 hold, in three batches
 * (gives at 5, 60 and 110): stone, torches, wooden doors, signs, beds, a hoe, seeds, flint and steel and paintings; an item
 * frame, redstone dust, slabs, a music disc, a cake, a repeater and a pig spawn egg; a furnace, a chest, a dispenser, a
 * dropper, a hopper, a brewing stand, a cauldron and a flower pot. The stage (px-3..px+3, rows pz+1..pz+4, a stone wall at
 * pz+5) has dirt and farmland in row 1 and a jukebox in row 2. The static {@code Item.random} is pinned at tick 1. A second
 * player watches from 40.
 */
final class ScenarioCreativeplace extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 193);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            put(c, px - 3, py - 1, pz + 1, 3, 0);
            put(c, px - 2, py - 1, pz + 1, 2, 0);
            put(c, px - 1, py - 1, pz + 1, 60, 0);
            // a jukebox at feet level in row 2
            put(c, px + 2, py, pz + 2, 84, 0);
            buildPlan();
            // batch 1
            giveAt(5, 0, 1, 5, 0);
            giveAt(5, 1, 50, 4, 0);
            giveAt(5, 2, 324, 3, 0);
            giveAt(5, 3, 323, 3, 0);
            giveAt(5, 4, 355, 2, 0);
            giveAt(5, 5, 290, 1, 7);
            giveAt(5, 6, 295, 4, 0);
            giveAt(5, 7, 259, 1, 11);
            giveAt(5, 8, 321, 2, 0);
            // batch 2
            giveAt(60, 0, 389, 2, 0);
            giveAt(60, 1, 331, 4, 0);
            giveAt(60, 2, 44, 3, 0);
            giveAt(60, 3, 2256, 1, 0);
            giveAt(60, 4, 354, 1, 0);
            giveAt(60, 5, 356, 2, 0);
            giveAt(60, 6, 383, 2, 90);
            // batch 3
            giveAt(110, 0, 61, 2, 0);
            giveAt(110, 1, 54, 2, 0);
            giveAt(110, 2, 23, 2, 0);
            giveAt(110, 3, 158, 2, 0);
            giveAt(110, 4, 154, 2, 0);
            giveAt(110, 5, 379, 2, 0);
            giveAt(110, 6, 380, 2, 0);
            giveAt(110, 7, 390, 2, 0);
        }
        if (c.i == 3) gameMode(c, 1);
        runGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    void buildPlan() {
        int f = py - 1;
        int r1 = pz + 1, r2 = pz + 2, r3 = pz + 3, r4 = pz + 4, wall = pz + 5;
        int t = 8;
        // batch 1
        // stone: on the floor, against the wall, on the placed stone's top
        select(t, 0);
        click(t + 2, px + 3, f, r4, 1);
        click(t + 4, px, py, wall, 2);
        click(t + 6, px + 3, py, r4, 1);
        // torches: on the wall, on the floor
        select(t + 8, 1);
        click(t + 10, px + 1, py + 1, wall, 2);
        click(t + 12, px - 1, f, r4, 1);
        // doors: two on the floor
        select(t + 14, 2);
        click(t + 16, px - 3, f, r4, 1);
        click(t + 18, px - 2, f, r4, 1);
        // signs: a standing one, one on the wall (each opens the editor)
        select(t + 20, 3);
        click(t + 22, px + 2, f, r4, 1);
        click(t + 24, px + 2, py + 1, wall, 2);
        // beds: one on the floor, a second where the first one is
        select(t + 26, 4);
        click(t + 28, px + 1, f, r3, 1);
        click(t + 30, px + 1, f, r3, 1);
        // the hoe: dirt, grass-less dirt again, stone (nothing)
        select(t + 32, 5);
        click(t + 34, px - 3, f, r1, 1);
        click(t + 36, px - 2, f, r1, 1);
        click(t + 38, px, f, r1, 1);
        // seeds: on the farmland, again on the same
        select(t + 40, 6);
        click(t + 42, px - 1, f, r1, 1);
        click(t + 44, px - 1, f, r1, 1);
        // flint and steel: on stone
        select(t + 46, 7);
        click(t + 48, px + 3, f, r1, 1);
        // paintings: on the wall
        select(t + 50, 8);
        click(t + 52, px - 3, py + 2, wall, 2);
        click(t + 54, px + 3, py + 2, wall, 2);
        // batch 2 (the gives are at 60)
        t = 64;
        select(t, 0);
        click(t + 2, px + 1, py + 2, wall, 2);
        select(t + 4, 1);
        click(t + 6, px, f, r2, 1);
        select(t + 8, 2);
        click(t + 10, px + 3, f, r2, 1);
        click(t + 12, px + 3, py, r2, 1);
        select(t + 14, 3);
        click(t + 16, px + 2, py, r2, 1);
        select(t + 18, 4);
        click(t + 20, px - 3, f, r2, 1);
        select(t + 22, 5);
        click(t + 24, px - 2, f, r2, 1);
        select(t + 26, 6);
        click(t + 28, px - 1, f, r3, 1);
        // batch 3 (the gives are at 110)
        t = 114;
        select(t, 0);
        click(t + 2, px - 3, f, r3, 1);
        select(t + 4, 1);
        click(t + 6, px - 2, f, r3, 1);
        select(t + 8, 2);
        click(t + 10, px, f, r3, 1);
        select(t + 12, 3);
        click(t + 14, px + 2, f, r3, 1);
        select(t + 16, 4);
        click(t + 18, px + 3, f, r3, 1);
        select(t + 20, 5);
        click(t + 22, px + 1, f, r2, 1);
        select(t + 24, 6);
        click(t + 26, px + 2, f, r1, 1);
        select(t + 28, 7);
        click(t + 30, px + 1, f, r1, 1);
    }
}
