package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeextra" (D217): the block items that had no placement arm before (note blocks, jukeboxes, mob spawners,
 * enchanting tables, daylight sensors, the four pressure plates, trapdoors, fence gates, stairs and fences as the support).
 *
 * <p>A stone floor with clear air above it (px-9..px+9, pz-5..pz+8). The player holds one stack per placement in slot 0,
 * given at the tick of its click ({@code give}). A row of entries on the floor (z + 1, clicked on top): four plates,
 * four fence gates with yaws 0, 90, 180, 270, 45 and -100 ({@code FenceGateBlock.onPlaced}), a note block, a jukebox, a
 * spawner and an enchanting table. A row of pillars at z + 4 (stone, a fence at x + 2, stairs at x + 6): trapdoors on
 * the four sides with the hit height below and above the middle ({@code getPlacementMetadata}: the side, | 8 above
 * 0.5), a trapdoor refused on the fence and on the top face; plates, gates, a daylight sensor and a note on the pillar
 * tops and sides, a jukebox on a side, a spawner on a stone (its cell taken: refused), a plate on a plate (no support:
 * refused). The clicks are within 7 of the feet, the hit point is passed as the face's y ({@code hy}).
 */
final class ScenarioPlaceextra extends StageBase {
    /** {tick, id, damage, x, y, z, face, hy, yaw (NaN: none)}. */
    final java.util.List<Object[]> entries = new java.util.ArrayList<Object[]>();
    int t;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 217);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 9, py, pz - 5, px + 9, py + 4, pz + 8, 0);
            fill(c, px - 9, py - 1, pz - 5, px + 9, py - 1, pz + 8, 1);
            // the pillar row (z + 4): stone, a fence at x + 2, stairs at x + 6
            put(c, px - 6, py, pz + 4, 1, 0);
            put(c, px - 4, py, pz + 4, 1, 0);
            put(c, px - 2, py, pz + 4, 1, 0);
            put(c, px, py, pz + 4, 1, 0);
            put(c, px + 2, py, pz + 4, 85, 0);
            put(c, px + 4, py, pz + 4, 1, 0);
            put(c, px + 6, py, pz + 4, 53, 0);
            // a flower on the floor: no solid support for a gate on its top
            put(c, px + 7, py, pz + 1, 37, 0);
            buildPlan();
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

    void add(int id, int damage, int x, int y, int z, int face, float hy, float yaw) {
        entries.add(new Object[]{t, id, damage, x, y, z, face, hy, yaw});
        t += 1;
    }

    void buildPlan() {
        int fy = py - 1;
        final float none = Float.NaN;
        t = 3;
        // the floor row (z + 1), clicked on the top of the floor
        add(70, 0, px - 7, fy, pz + 1, 1, 0.5F, none);
        add(72, 0, px - 6, fy, pz + 1, 1, 0.5F, none);
        add(147, 0, px - 5, fy, pz + 1, 1, 0.5F, none);
        add(148, 0, px - 4, fy, pz + 1, 1, 0.5F, none);
        add(107, 0, px - 3, fy, pz + 1, 1, 0.5F, 0.0F);
        add(107, 0, px - 2, fy, pz + 1, 1, 0.5F, 90.0F);
        add(107, 0, px - 1, fy, pz + 1, 1, 0.5F, 180.0F);
        add(107, 0, px, fy, pz + 1, 1, 0.5F, 270.0F);
        add(107, 0, px + 1, fy, pz + 1, 1, 0.5F, 45.0F);
        add(107, 0, px + 2, fy, pz + 1, 1, 0.5F, -100.0F);
        add(25, 0, px + 3, fy, pz + 1, 1, 0.5F, none);
        add(84, 0, px + 4, fy, pz + 1, 1, 0.5F, none);
        add(52, 0, px + 5, fy, pz + 1, 1, 0.5F, none);
        add(116, 0, px + 6, fy, pz + 1, 1, 0.5F, none);
        // a plate on a plate: no support, nothing
        add(148, 0, px - 7, py, pz + 1, 1, 0.5F, none);
        // trapdoors on the sides of the pillars (z + 4): the clicked side, the hit below and above the middle
        add(96, 0, px - 6, py, pz + 4, 2, 0.25F, none);
        add(96, 0, px - 4, py, pz + 4, 3, 0.75F, none);
        add(96, 0, px - 2, py, pz + 4, 4, 0.9F, none);
        add(96, 0, px, py, pz + 4, 5, 0.5F, none);
        add(96, 0, px + 2, py, pz + 4, 2, 0.75F, none);
        add(96, 0, px + 6, py, pz + 4, 2, 0.75F, none);
        add(96, 0, px - 6, py, pz + 4, 1, 0.5F, none);
        // the tops and sides of the pillars
        add(70, 0, px - 4, py, pz + 4, 1, 0.5F, none);
        add(147, 0, px + 2, py, pz + 4, 1, 0.5F, none);
        add(107, 0, px - 2, py, pz + 4, 1, 0.5F, 180.0F);
        add(148, 0, px + 4, py, pz + 4, 1, 0.5F, none);
        add(151, 0, px, py, pz + 4, 1, 0.5F, none);
        add(72, 0, px - 6, py, pz + 4, 3, 0.5F, none);
        add(25, 0, px + 6, py, pz + 4, 3, 0.5F, none);
        add(84, 0, px + 4, py, pz + 4, 4, 0.5F, none);
        add(52, 0, px, py, pz + 4, 0, 0.5F, none);
        add(116, 0, px + 6, py, pz + 4, 1, 0.5F, none);
        add(107, 0, px + 4, py, pz + 4, 1, 0.5F, 0.0F);
        // a gate on a flower: the flower is not a solid support, nothing is placed
        add(107, 0, px + 7, py, pz + 1, 1, 0.5F, 0.0F);
    }
}
