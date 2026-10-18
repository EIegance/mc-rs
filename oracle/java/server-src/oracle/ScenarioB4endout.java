package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4endout" (B4): entities OUT of the End by an end portal block ({@code Entity.changeDimension(1)} with {@code dimension == 1}
 * goes to the overworld: the entity is moved to the overworld's spawn point, a copy made from its NBT; no platform, no forcer). The player
 * goes overworld -> Nether (a lone portal block) -> End (a forced end portal block in its cell), stands on the platform; from 15 ticks
 * after the arrival, every 5 ticks, an entity is made in a forced end portal block two blocks beside it.
 */
class ScenarioB4endout extends ScenarioDims {
    int hops = 0;
    int[] block;
    int zoff = 8;
    int[][] script = {{90, 0}, {52, 0}, {50, 0}, {57, 0}, {92, 0}, {120, 0}, {1, 0}, {2, 3}, {42, 0}, {90, 1}, {57, 1}};

    void arrived(Ctx c, int dim) {
        hops++;
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (dim == 0 && hops == 0) {
            if (i == 2) invulnerable(c);
            if (i == 5) put(c, 0, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 90, 0, 2);
            step(c, 0, 0, true);
            return;
        }
        if (dim == -1) {
            if (since == 10) put(c, -1, MathHelper.floor(me(c).x), MathHelper.floor(me(c).y), MathHelper.floor(me(c).z), 119, 0, 2, true);
            step(c, 0, 0, true);
            return;
        }
        if (dim == 1) {
            if (since == 10) {
                block = new int[]{MathHelper.floor(me(c).x) + 2, MathHelper.floor(me(c).y), MathHelper.floor(me(c).z) + zoff};
                put(c, 1, block[0], block[1], block[2], 119, 0, 2, true);
            }
            if (block != null && since >= 15 && (since - 15) % 5 == 0 && (since - 15) / 5 < script.length) {
                int[] s = script[(since - 15) / 5];
                ent(c, 1, s[0], block[0] + 0.5, block[1] + 0.1, block[2] + 0.5, 0.0, 0.0, 0.0, s[1]);
            }
            step(c, 0, 0, true);
            return;
        }
        step(c, 0, 0, true);
    }
}
