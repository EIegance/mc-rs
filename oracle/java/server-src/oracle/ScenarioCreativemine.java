package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "creativemine" (D194): a creative player mines. {@code ServerPlayerInteractionManager.startMiningBlock} puts out
 * the fire next to the face or mines at once ({@code tryMineBlock}: the break event, {@code beforeMinedByPlayer}, the
 * removal, {@code onBroken}, a block update for the player; no drops, no wear, no statistic); a creative player holding a
 * sword mines nothing. At 3 the player becomes creative. The stage (px-3..px+3, rows pz+1..pz+4): stone, a bed (head
 * mined, foot mined), a door (upper half), primed-on-break TNT, an infested block, a skull, a cake, a furnace, a
 * bookshelf, diamond ore, a torch, a piston under its head powered by a redstone block, a lone head, leaves, ice, a
 * trapped chest, a stone under sand, bedrock, a second bed (facing +x, head mined), fire over a stone, stones mined holding swords, and a tripwire with shears.
 * Slots: 0 empty, 1 iron sword, 2 golden sword, 3 shears. The static {@code Item.random} is pinned at tick 1. A second
 * player watches from 40.
 */
final class ScenarioCreativemine extends StageMode {
    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 194);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            int a = pz + 1, b = pz + 2, d = pz + 3, e = pz + 4;
            give(c, 1, 267, 1, 0);
            give(c, 2, 283, 1, 0);
            give(c, 3, 359, 1, 0);
            // row a
            put(c, px - 3, py, a, 1, 0);
            put(c, px - 2, py, a, 26, 0);
            put(c, px - 1, py, a, 64, 0);
            put(c, px - 1, py + 1, a, 64, 8);
            put(c, px, py, a, 46, 1);
            put(c, px + 1, py, a, 97, 0);
            put(c, px + 2, py, a, 144, 1);
            put(c, px + 3, py, a, 26, 0);
            // row b
            put(c, px - 3, py, b, 50, 5);
            put(c, px - 2, py, b, 26, 8);
            put(c, px - 1, py, b, 92, 0);
            put(c, px, py, b, 61, 2);
            put(c, px + 1, py, b, 47, 0);
            put(c, px + 2, py, b, 56, 0);
            put(c, px + 3, py, b, 26, 8);
            // row d: the powered piston and its head, a lone head, leaves, ice, a trapped chest, stone under sand
            put(c, px - 3, py, d, 152, 0);
            put(c, px - 2, py, d, 33, 9);
            put(c, px - 2, py + 1, d, 34, 1);
            put(c, px - 1, py, d, 34, 1);
            put(c, px, py, d, 1, 0);
            put(c, px, py + 1, d, 12, 0);
            put(c, px + 1, py, d, 18, 0);
            put(c, px + 2, py, d, 79, 0);
            put(c, px + 3, py, d, 146, 2);
            // row e: fire over a stone floor block, stones for the swords, bedrock, a tripwire
            put(c, px - 3, py, e, 51, 0);
            put(c, px - 2, py, e, 1, 0);
            put(c, px - 1, py, e, 1, 0);
            put(c, px, py, e, 132, 0);
            put(c, px + 1, py, e, 7, 0);
            put(c, px + 2, py, e, 26, 3);
            put(c, px + 3, py, e, 26, 11);
            buildPlan();
        }
        if (c.i == 3) gameMode(c, 1);
        runGives(c);
        if (c.i < 4) return;
        runPlan(c);
    }

    void buildPlan() {
        int a = pz + 1, b = pz + 2, d = pz + 3, e = pz + 4;
        select(6, 0);
        mine(8, 9, px - 3, py, a);
        mine(12, 0, px - 2, py, b);
        mine(14, 15, px - 1, py + 1, a);
        mine(18, 0, px, py, a);
        at(20, 1, px, py, a);
        mine(22, 0, px + 1, py, a);
        mine(24, 0, px + 2, py, a);
        mine(26, 0, px - 1, py, b);
        mine(28, 0, px, py, b);
        mine(30, 0, px + 1, py, b);
        mine(32, 0, px + 2, py, b);
        mine(34, 0, px - 3, py, b);
        mine(36, 0, px + 3, py, a);
        // the piston head over the powered piston (the piston goes too), the redstone block, the lone head
        mine(38, 0, px - 2, py + 1, d);
        mine(42, 0, px - 3, py, d);
        mine(46, 0, px - 1, py, d);
        mine(50, 0, px + 1, py, d);
        mine(52, 0, px + 2, py, d);
        mine(54, 0, px + 3, py, d);
        // the head of a bed facing +x: its foot is the block before it (before the TNT blows at 98)
        mine(56, 0, px + 3, py, e);
        // the stone under the sand
        mine(58, 0, px, py, d);
        // the stone floor under the fire: the fire is put out and the stone stays
        mine(64, 65, px - 3, py - 1, e);
        // bedrock
        mine(68, 0, px + 1, py, e);
        // swords: nothing is mined
        select(70, 1);
        mine(72, 73, px - 2, py, e);
        select(74, 2);
        mine(76, 77, px - 1, py, e);
        // the same stone with the empty hand
        select(78, 0);
        mine(80, 81, px - 1, py, e);
        // shears on the tripwire (metadata bit 4 before the removal)
        select(84, 3);
        mine(86, 0, px, py, e);
        // the sword and the bed's foot (the head is mined last)
        select(88, 1);
        mine(90, 0, px - 2, py, e);
        select(92, 0);
        mine(94, 0, px - 2, py, e);
        mine(96, 0, px + 3, py, a);
        mine(98, 0, px - 2, py, a);
        mine(100, 0, px - 1, py, a);
    }
}
