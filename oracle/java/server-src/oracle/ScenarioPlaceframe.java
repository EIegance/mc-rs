package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "placeframe" (D210): end portal frames and tripwire hooks placed by the player.
 *
 * <p>A stone floor with clear air above it (px-9..px+9, pz-5..pz+8). The player holds 20 end portal frames (slot 0), 20
 * eyes of ender (1), 16 tripwire hooks (2) and 4 strings (3). The frames take their facing from the player's yaw
 * ({@code EndPortalFrameBlock.onPlaced}); a ring of twelve is built twice, east of the player with the yaw turned for
 * every side (each frame facing the hole) and west of it all with yaw 0 (every frame north), eight more frames are placed
 * with yaws on both sides of the quarter boundaries, and the eyes go in: the first ring is completed (nine portal
 * blocks), the second never (the completeness check goes along the clicked frame's own facing); an eye on a frame that
 * has one and on stone does nothing. The hooks ({@code TripwireHookBlock}: {@code canBePlaced(face)}, the metadata
 * from the clicked side, {@code updateState} at the end of the placement) are put on the sides of stone pillars: a pair
 * facing each other along x and one along z, each with a string between (attached on the second hook), four around a
 * single pillar, one on a top face, one on the bottom of a pillar and one on glass (nothing placed). At the end a
 * pillar of the first pair is replaced by air: its hook drops.
 */
final class ScenarioPlaceframe extends StageBase {
    void putlate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 3);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:3");
    }

    int t;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 210);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            give(c, 0, 120, 20, 0);
            give(c, 1, 381, 20, 0);
            give(c, 2, 131, 16, 0);
            give(c, 3, 287, 4, 0);
            fill(c, px - 9, py, pz - 5, px + 9, py + 4, pz + 8, 0);
            fill(c, px - 9, py - 1, pz - 5, px + 9, py - 1, pz + 8, 1);
            // pillars of the hooks
            put(c, px - 4, py, pz - 2, 1, 0);
            put(c, px, py, pz - 2, 1, 0);
            put(c, px + 3, py, pz - 5, 1, 0);
            put(c, px + 3, py, pz - 1, 1, 0);
            put(c, px + 6, py, pz - 2, 1, 0);
            put(c, px - 7, py, pz - 4, 20, 0);
            put(c, px - 6, py + 1, pz - 2, 1, 0);
            buildPlan();
        }
        if (c.i < 2) return;
        runPlan(c);
        // the pillar under the first pair's left hook goes away
        if (c.i == t + 6) putlate(c, px - 4, py, pz - 2, 0, 0);
    }

    void buildPlan() {
        // ring 1: centre (px + 3, pz + 4), ring 2: centre (px - 3, pz + 4)
        int cx1 = px + 3, cx2 = px - 3, cz = pz + 4;
        int fy = py - 1;
        t = 5;
        select(t, 0);
        t += 2;
        int[] cxs = {cx1, cx2};
        for (int r = 0; r < 2; r++) {
            int cx = cxs[r];
            // the north row (facing the hole = south: the player looks north, yaw 180), the south row (yaw 0), the west
            // column (yaw 90), the east column (yaw 270); ring 2 all with yaw 0
            float[] yaws = r == 0 ? new float[]{180.0F, 0.0F, 90.0F, 270.0F} : new float[]{0.0F, 0.0F, 0.0F, 0.0F};
            yaw(t, yaws[0]);
            t += 1;
            for (int k = -1; k <= 1; k++) {
                click(t, cx + k, fy, cz - 2, 1);
                t += 1;
            }
            yaw(t, yaws[1]);
            t += 1;
            for (int k = -1; k <= 1; k++) {
                click(t, cx + k, fy, cz + 2, 1);
                t += 1;
            }
            yaw(t, yaws[2]);
            t += 1;
            for (int k = -1; k <= 1; k++) {
                click(t, cx - 2, fy, cz + k, 1);
                t += 1;
            }
            yaw(t, yaws[3]);
            t += 1;
            for (int k = -1; k <= 1; k++) {
                click(t, cx + 2, fy, cz + k, 1);
                t += 1;
            }
        }
        // eight frames with yaws round the quarter boundaries (row z = pz + 1)
        float[] ys = {-100.0F, -44.0F, 10.0F, 46.0F, 100.0F, 140.0F, 200.0F, 250.0F};
        for (int k = 0; k < ys.length; k++) {
            yaw(t, ys[k]);
            click(t + 1, px - 3 + k, fy, pz + 1, 1);
            t += 2;
        }
        // a frame on the side of a stone pillar (placed beside it, in the air) and one under it (nothing)
        yaw(t, 0.0F);
        click(t + 1, px, py, pz - 2, 3);
        click(t + 2, px, py, pz - 2, 0);
        t += 4;
        // the eyes: ring 1 (its last click completes the ring), ring 2 (never complete), a frame that has an eye, stone
        select(t, 1);
        t += 2;
        for (int r = 0; r < 2; r++) {
            int cx = cxs[r];
            for (int k = -1; k <= 1; k++) click(t++, cx + k, py, cz - 2, 1);
            for (int k = -1; k <= 1; k++) click(t++, cx + k, py, cz + 2, 1);
            for (int k = -1; k <= 1; k++) click(t++, cx - 2, py, cz + k, 1);
            for (int k = -1; k <= 1; k++) click(t++, cx + 2, py, cz + k, 1);
        }
        click(t++, cxs[0] - 2, py, cz, 1);
        click(t++, px - 4, py, pz - 2, 1);
        click(t++, px + 1 - 3 + 2, py, pz + 1, 1);
        // the hooks
        select(t, 2);
        t += 2;
        // a pair along x: east face of the left pillar, west face of the right one, a string between
        click(t++, px - 4, py, pz - 2, 5);
        select(t++, 3);
        click(t++, px - 2, fy, pz - 2, 1);
        select(t++, 2);
        click(t++, px, py, pz - 2, 4);
        // a pair along z: the south face of the far pillar, the north face of the near one, a string between
        click(t++, px + 3, py, pz - 5, 3);
        select(t++, 3);
        click(t++, px + 3, fy, pz - 3, 1);
        select(t++, 2);
        click(t++, px + 3, py, pz - 1, 2);
        // four around a single pillar
        click(t++, px + 6, py, pz - 2, 3);
        click(t++, px + 6, py, pz - 2, 2);
        click(t++, px + 6, py, pz - 2, 5);
        click(t++, px + 6, py, pz - 2, 4);
        // the top face of the floor, the bottom of a pillar, the side of glass: nothing is placed
        click(t++, px - 8, fy, pz - 2, 1);
        click(t++, px - 6, py + 1, pz - 2, 0);
        click(t++, px - 7, py, pz - 4, 5);
        t += 4;
    }
}
