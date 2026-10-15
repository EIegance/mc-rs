package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeall" (D22x): the block items whose block has an item of its own (the BlockItem of the block id, given
 * with a /give): bed, piston head and extension, fire, redstone wire, wheat, lit furnace, signs, doors, portal, cake,
 * repeaters, April Fools chest, stems, nether wart, brewing stand, cauldron, end portal, cocoa, command block, flower pot,
 * carrots, potatoes, skull, comparators. A stone floor with clear air above it; one stack per click, given at the tick of
 * its click. Supports (farmland, soul sand, sand beside water, a jungle log) are put where a block needs one, and a few
 * entries click on the wrong ground (refused).
 */
final class ScenarioPlaceall extends StageBase {
    /** {tick, id, damage, x, y, z, face, hy, yaw (NaN: none)}. */
    final java.util.List<Object[]> entries = new java.util.ArrayList<Object[]>();
    int t;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 223);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 9, py, pz - 5, px + 9, py + 4, pz + 8, 0);
            fill(c, px - 9, py - 1, pz - 5, px + 9, py - 1, pz + 8, 1);
            buildPlan();
            buildStage(c);
            selectSlot(c, 0);
        }
        if (c.i < 2) return;
        for (Object[] e : entries) {
            if ((Integer) e[0] != c.i) continue;
            float yaw = (Float) e[8];
            if (!Float.isNaN(yaw)) {
                PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, yaw, c.p.pitch, true));
            }
            give(c, 0, (Integer) e[1], 64, (Integer) e[2]);
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use((Integer) e[3], (Integer) e[4], (Integer) e[5], (Integer) e[6], (Integer) e[1], 64, (Integer) e[2], 0.5F, (Float) e[7], 0.5F));
        }
    }

    /** The cell of slot k: x = px - 8 + 2 * (k % 9), z from the row list. */
    int sx(int k) { return px - 8 + 2 * (k % 9); }
    int sz(int k) { return new int[]{pz + 1, pz + 3, pz + 5, pz + 7, pz - 2, pz - 4}[k / 9]; }
    int k;

    final java.util.List<int[]> extra = new java.util.ArrayList<int[]>();

    void add(int id, int damage, int support, int smeta, int face, float yaw) {
        int x = sx(k), z = sz(k);
        if (support >= 0) extra.add(new int[]{x, py - 1, z, support, smeta});
        if (face == -1) {
            // cocoa: a jungle log pillar at the cell, clicked on its north side
            extra.add(new int[]{x, py, z, 17, 3});
            entries.add(new Object[]{t, id, damage, x, py, z, 2, 0.5F, yaw});
        } else {
            entries.add(new Object[]{t, id, damage, x, py - 1, z, 1, 0.5F, yaw});
        }
        t += 1;
        k += 1;
    }

    void buildPlan() {
        final float none = Float.NaN;
        t = 3;
        k = 0;
        add(26, 0, -1, 0, 1, none);
        add(34, 0, -1, 0, 1, none);
        add(36, 0, -1, 0, 1, none);
        add(51, 0, -1, 0, 1, none);
        add(55, 0, -1, 0, 1, none);
        add(59, 0, 60, 7, 1, none);
        add(62, 0, -1, 0, 1, none);
        add(63, 0, -1, 0, 1, none);
        add(64, 0, -1, 0, 1, none);
        add(68, 0, -1, 0, 1, none);
        add(71, 0, -1, 0, 1, none);
        add(83, 0, 12, 0, 1, none);
        add(90, 0, -1, 0, 1, none);
        add(92, 0, -1, 0, 1, none);
        add(93, 0, -1, 0, 1, 90.0F);
        add(94, 0, -1, 0, 1, 200.0F);
        add(95, 0, -1, 0, 1, none);
        add(104, 0, 60, 0, 1, none);
        add(105, 0, 60, 3, 1, none);
        add(115, 0, 88, 0, 1, none);
        add(117, 0, -1, 0, 1, none);
        add(118, 0, -1, 0, 1, none);
        add(119, 0, -1, 0, 1, none);
        add(127, 0, -1, 0, -1, none);
        add(137, 0, -1, 0, 1, none);
        add(140, 0, -1, 0, 1, none);
        add(141, 0, 60, 7, 1, none);
        add(142, 0, 60, 0, 1, none);
        add(144, 0, -1, 0, 1, 45.0F);
        add(144, 3, -1, 0, 1, 135.0F);
        add(149, 0, -1, 0, 1, 270.0F);
        add(150, 0, -1, 0, 1, 0.0F);
        // the wrong ground: crops, stem, wart and cane on stone, a door and a cake on a flower-free stone
        add(59, 0, -1, 0, 1, none);
        add(104, 0, -1, 0, 1, none);
        add(115, 0, -1, 0, 1, none);
        add(83, 0, -1, 0, 1, none);
        add(127, 0, 1, 0, 1, none);
        add(64, 0, 79, 0, 1, none);
    }

    void buildStage(Ctx c) {
        for (int[] e : extra) put(c, e[0], e[1], e[2], e[3], e[4]);
        // the water beside the sand of the sugar cane (slot 11)
        put(c, sx(11) + 1, py - 1, sz(11), 9, 0);
    }
}
