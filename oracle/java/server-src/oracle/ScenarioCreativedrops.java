package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativedrops" (P22): what breaking a mob head and a piston head drops, in creative and in survival.
 * {@code ServerPlayerInteractionManager.tryMineBlock} in creative: {@code SkullBlock.beforeMinedByPlayer} sets metadata | 8
 * (flags 4), so {@code onRemoved} drops no skull; {@code PistonHeadBlock.beforeMinedByPlayer} removes the piston behind the
 * head (a normal or a sticky one) with {@code removeBlock}, so nothing drops. In survival the same breaks drop the skull, and
 * the head's {@code onRemoved} drops the piston behind it (the piston item, or the sticky one's). The stage (px-3..px+3,
 * pz+1..pz+4): creative skulls on row pz+1 (px-1, px+1), a west-facing piston head at px+2 with its base at px+3 (row pz+1),
 * creative piston and sticky piston with their heads on row pz+2
 * (px-2, px+2, heads at py+1), survival skull, piston and sticky piston on rows pz+3 and pz+4 (px-3; px+3 and px; heads at
 * py+1). The pistons stand apart from each other so that no neighbour update reaches another one, and each base is powered
 * by a redstone block under it (so it stays extended). Slots: 0 empty. The
 * static {@code Item.random} is pinned at tick 1. A second player watches from 40.
 */
final class ScenarioCreativedrops extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 222);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            int a = pz + 1, b = pz + 2, d = pz + 3, e = pz + 4;
            // the redstone blocks first: a piston placed extended without power retracts at once (a block event at tick 2
            // in the original), so each base is placed over its redstone block (under it) and stays extended
            put(c, px - 2, py - 1, b, 152, 0);
            put(c, px + 2, py - 1, b, 152, 0);
            // a horizontal one on row a: a base facing west (metadata 12: extended, facing 4) at px+3 and its head at px+2
            put(c, px + 3, py - 1, a, 152, 0);
            put(c, px + 3, py - 1, d, 152, 0);
            put(c, px, py - 1, e, 152, 0);
            // row a: two mob heads (floor skulls, metadata 1)
            put(c, px - 1, py, a, 144, 1);
            put(c, px + 1, py, a, 144, 1);
            put(c, px + 3, py, a, 33, 12);
            put(c, px + 2, py, a, 34, 4);
            // row b: a piston (extended, facing up: metadata 9) with its head, and a sticky piston with its head
            put(c, px - 2, py, b, 33, 9);
            put(c, px - 2, py + 1, b, 34, 1);
            put(c, px + 2, py, b, 29, 9);
            put(c, px + 2, py + 1, b, 34, 1);
            // row d: a survival skull, a survival piston with its head; row e: a survival sticky piston with its head
            put(c, px - 3, py, d, 144, 1);
            put(c, px + 3, py, d, 33, 9);
            put(c, px + 3, py + 1, d, 34, 1);
            put(c, px, py, e, 29, 9);
            put(c, px, py + 1, e, 34, 1);
            buildPlan();
        }
        if (c.i == 3) gameMode(c, 1);
        if (c.i == 41) gameMode(c, 0);
        runGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    void buildPlan() {
        int a = pz + 1, b = pz + 2;
        select(6, 0);
        // creative: instant breaks (the skulls first, then the heads: the piston behind each goes with no drop)
        mine(10, 0, px - 1, py, a);
        mine(12, 0, px - 2, py + 1, b);
        mine(14, 0, px + 1, py, a);
        mine(16, 0, px + 2, py + 1, b);
        // the horizontal head (facing west): its base is the block to the east, which goes with no drop
        mine(18, 0, px + 2, py, a);
        // survival from 41: a skull, then the piston head (its base drops), then the sticky piston's head (its base drops);
        // each break takes about 100 ticks with the empty hand, the finish is later than that
        mine(42, 182, px - 3, py, pz + 3);
        mine(184, 324, px + 3, py + 1, pz + 3);
        mine(326, 466, px, py + 1, pz + 4);
    }
}
