package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4n119" (B4): end portal blocks (119) where vanilla never puts them. {@code EndPortalBlock.onAdded} removes the block
 * outside the overworld unless the static {@code forcePlace} is set (the dragon's exit portal sets it); the probe sets it. A lone
 * nether portal block in the overworld takes the invulnerable player to the Nether (no frame); there an end portal block in its cell
 * sends it to the End from the NETHER (stat {@code ENTER_THE_NETHER}, no teleport before the respawn packet, the End's forced spawn
 * point and platform); in the End another one is the way out (the credits' game event, the respawn request, the overworld again).
 * Also, set without the force: the block removes itself in {@code onAdded} (flags 0, 1, 2, 3, 4) in the Nether and the End.
 */
final class ScenarioB4n119 extends ScenarioDims {
    int hops = 0;

    void arrived(Ctx c, int dim) {
        hops++;
    }

    void cell(Ctx c, int dim, int id, int flags, boolean force) {
        put(c, dim, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), id, 0, flags, force);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (dim == 0 && hops == 0) {
            if (i == 2) invulnerable(c);
            if (i == 5) cell(c, 0, 90, 2, false);
            step(c, 0, 0, true);
            return;
        }
        if (dim == -1) {
            // (not forced: the block removes itself, whatever the flags; the cells beside the player)
            int bx = MathHelper.floor(me(c).x), by = MathHelper.floor(me(c).y), bz = MathHelper.floor(me(c).z);
            if (since >= 2 && since <= 6) put(c, -1, bx + 2, by, bz + since, 119, 0, since - 2, false);
            if (since == 10) cell(c, -1, 119, 2, true);
            step(c, 0, 0, true);
            return;
        }
        if (dim == 1) {
            int bx = MathHelper.floor(me(c).x), by = MathHelper.floor(me(c).y), bz = MathHelper.floor(me(c).z);
            if (since >= 2 && since <= 6) put(c, 1, bx + 2, by, bz + since, 119, 0, since - 2, false);
            if (since == 10) cell(c, 1, 119, 2, true);
            if (since == 16 && respawnRequestedAt < 0) {
                requestRespawn(c);
                return;
            }
            if (respawnRequestedAt >= 0) return;
            step(c, 0, 0, true);
            return;
        }
        step(c, 0, 0, true);
    }
}
