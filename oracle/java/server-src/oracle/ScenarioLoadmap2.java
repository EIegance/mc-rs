package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "loadmap2" (T3, suite worldviewdistmap2, view-distance 3): ScenarioB4qmap2 with a small view distance (recorded as viewdist) - : maps and the End. The player holds a filled map (slot 0) and two empty maps (slot 1); an end portal block in its
 * cell takes it to the End, where it uses an empty map (a map of the End: no sky, dimension 1; the player's mark on it), leaves by an
 * exit portal block (the credits, the respawn request) and is back in the overworld holding both maps (the player is a new object:
 * the maps' holders are made again).
 */
final class ScenarioLoadmap2 extends ScenarioB4q {
    void script(Ctx c, int dim) throws Exception {
        if (c.i == 2) c.lines.add("viewdist i:" + c.server.getPlayerManager().getChunkViewDistance());
        super.script(c, dim);
    }

    int portalTick() {
        return -1;
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) {
            held(c, 0, 358, 1, 0);
            held(c, 1, 395, 2, 0);
        }
        if (i == 12) put(c, 0, bx, by, bz, 119, 0, 2);
        return false;
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (dim == 1 && hops == 1) {
            if (since == 6) selectSlot(c, 1);
            if (since == 8) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 395, 2, 0, 0.0F, 0.0F, 0.0F));
            if (since == 40) put(c, 1, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 119, 0, 2, true);
            if (since == 50 && respawnRequestedAt < 0) {
                requestRespawn(c);
                return true;
            }
            return respawnRequestedAt >= 0;
        }
        return false;
    }
}
