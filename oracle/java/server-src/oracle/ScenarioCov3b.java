package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "cov3b" (COV3a, the second probe): the {@code Entity.baseTick} of an eye of ender and of a firework rocket in water, in lava and in
 * fire. A stone arena (33 x 33, 15 high) with a sheet of still water (two blocks thick, 4 blocks over the floor) and a sheet of still
 * lava (8 blocks over it) above the player.
 * <ul>
 * <li>6: the player throws an eye of ender (right-click in the air; {@code EnderEyeItem.startUsing}); it flies at the nearest stronghold,
 * up through the water (the splash, the fire put out) and to the lava level ({@code takeLavaDamage}, the fire timer, damaged every
 * second), for 80 ticks, then drops as an item or breaks.</li>
 * <li>100 to 140: four firework rockets ({@code FireworksItem.useOn} on the block: it spawns at the block's centre) in a column of water,
 * in a column of lava, in a fire block, and in a column of lava with water over it. From 80 it rains and a chimney is cut through both
 * sheets over the lava column, so the rocket that rises out of the lava burning is wet ({@code isRainingAt}): the fizz of
 * {@code Entity.move}.</li>
 * </ul>
 * Records: the stage's ({@code fill}, {@code put}, {@code putlate}, {@code give}, {@code itemrandom}, {@code wweather},
 * {@code clientpkt}). 220 ticks, no second player.
 */
final class ScenarioCov3b extends StageBase {
    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 2718);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 16, py, pz - 16, px + 16, py + 14, pz + 16, 0);
            fill(c, px - 16, py - 1, pz - 16, px + 16, py - 1, pz + 16, 1);
            put(c, px, py - 1, pz, 7, 0);
            // the sheets: still water 4 and 5 blocks up, still lava 8 and 9 up
            fill(c, px - 16, py + 4, pz - 16, px + 16, py + 5, pz + 16, 9);
            fill(c, px - 16, py + 8, pz - 16, px + 16, py + 9, pz + 16, 11);
            // the rockets' places: columns of water (+x), lava (-x), a fire block (+z), lava under water (-z); the sheets are 4 blocks up
            // (the columns are below them)
            for (int y = 0; y <= 2; y++) {
                put(c, px + 3, py + y, pz, 9, 0);
                put(c, px - 3, py + y, pz, 11, 0);
            }
            put(c, px, py, pz + 3, 51, 0);
            put(c, px, py, pz - 3, 11, 0);
            put(c, px, py + 1, pz - 3, 11, 0);
            put(c, px, py + 2, pz - 3, 9, 0);
            // the eyes and the rockets
            give(c, 0, 401, 8, 0);
            give(c, 1, 381, 2, 0);
            select(5, 1);
            click(6, -1, 255, -1, 255);
            select(98, 0);
            click(100, px + 3, py, pz, 1);
            click(112, px - 3, py, pz, 1);
            click(124, px, py, pz + 3, 1);
            click(136, px, py, pz - 3, 1);
        }
        runPlan(c);
        // a chimney through both sheets over the lava column and rain from 80 on: a rocket that burns (it rose out of the lava) and is wet
        // (rain on the open column, `isRainingAt`) is put out with a fizz (`Entity.move`)
        if (i == 80) {
            for (int y : new int[]{4, 5, 8, 9}) late(c, px - 3, py + y, pz, 0, 0, 2);
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:" + i + " i:1 i:100000");
        }
    }

    void late(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }
}
