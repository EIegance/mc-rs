package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4qend" (B4d): the way out of the End with the player menu in use. Like {@code b4n119} the invulnerable player goes
 * overworld -> Nether (lone portal block) -> End (end portal block in the Nether); on the End platform it picks 5 cobblestone up onto
 * its cursor and puts one in each of two crafting-grid slots (client packets), then an end portal block is forced into its cell:
 * {@code ServerPlayerEntity.changeDimension(1)} in the End ends in {@code world.removeEntity(player)}, i.e. {@code PlayerEntity.remove()}:
 * the menu closes at once and the cursor stack and the grid are dropped as items in the End. The client asks to respawn later.
 */
final class ScenarioB4qend extends ScenarioDims {
    int hops = 0;

    void arrived(Ctx c, int dim) {
        hops++;
    }

    void click(Ctx c, int slot, int button, ItemStack expect) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(0, slot, button, ++PlayerProbe.interaction, 0, expect));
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
            if (since == 10) cell(c, -1, 119, 2, true);
            step(c, 0, 0, true);
            return;
        }
        if (dim == 1) {
            if (since == 2) held(c, 0, 4, 5, 0);
            if (since == 3) click(c, 36, 0, new ItemStack(4, 5, 0));
            if (since == 4) click(c, 1, 1, null);
            if (since == 5) click(c, 2, 1, null);
            if (since == 10) cell(c, 1, 119, 2, true);
            if (since == 22 && respawnRequestedAt < 0) {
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
