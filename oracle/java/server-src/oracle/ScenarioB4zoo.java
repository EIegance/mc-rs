package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4zoo" (B4): entities through a nether portal the other way round, NETHER to overworld (the older oracles go overworld to
 * Nether with the player in the destination). A lone portal block in the overworld takes the standing player to the Nether after
 * the 80 ticks of a survival player; there, from 10 ticks after the arrival, every 5 ticks one entity is made in the cell of the
 * portal the {@code PortalForcer} built: its coordinates times eight are in the overworld's spawn chunks (loaded, nobody there).
 * Items, orbs, mobs of many kinds, carts, a boat, throwables and a rocket (the {@code ScenarioDims} kinds); {@code extra} 1 for a mob
 * means health 0.
 */
class ScenarioB4zoo extends ScenarioDims {
    /** kind, extra */
    int[][] script = {
        {1, 0}, {2, 3}, {90, 0}, {92, 0}, {91, 0}, {120, 0}, {95, 0}, {65, 0}, {96, 0}, {98, 0}, {97, 0}, {99, 0}, {93, 0}, {57, 0},
        {41, 0}, {42, 0}, {43, 1}, {45, 0}, {46, 0}, {44, 0}, {7, 0}, {11, 0}, {14, 0}, {16, 16385}, {17, 0}, {10, 0}, {22, 0}, {20, 0},
        {21, 12}, {90, 1}, {57, 1},
    };
    int hops = 0;
    int[] portal;
    /** The overworld cell of the lone portal block the player started in. */
    int[] origin;

    /** Makes one entity of the script, where the subclass wants it (default: the Nether portal's cell). */
    void spawn(Ctx c, int[] s) throws Exception {
        made(c, ent(c, -1, s[0], portal[0] + 0.5, portal[1] + 0.1, portal[2] + 0.5, 0.0, 0.0, 0.0, s[1]), s);
    }

    /** Hook: an entity of the script was made. */
    void made(Ctx c, net.minecraft.entity.Entity e, int[] s) throws Exception {
    }

    void arrived(Ctx c, int dim) {
        hops++;
        portal = null;
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (dim == 0 && hops == 0) {
            if (i == 3) {
                origin = new int[]{MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z)};
                put(c, 0, origin[0], origin[1], origin[2], 90, 0, 2);
            }
            step(c, 0, 0, true);
            return;
        }
        if (dim == -1 && hops == 1) {
            if (since == 6) {
                portal = findBlock(c, -1, 90, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 5, 3, 5);
                c.lines.add("portal i:" + c.i + " i:" + (portal == null ? 0 : 1));
            }
            if (portal != null && since >= 10 && (since - 10) % 5 == 0 && (since - 10) / 5 < script.length) {
                spawn(c, script[(since - 10) / 5]);
            }
            step(c, 0, 0, true);
            return;
        }
        step(c, 0, 0, true);
    }
}
