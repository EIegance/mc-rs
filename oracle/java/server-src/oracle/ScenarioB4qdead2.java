package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "b4qdead2" (B4b): the dead player's respawn in another dimension. The invulnerable player goes to the Nether through a lone portal
 * block, where it picks 5 cobblestone up onto its cursor and puts one in each of two crafting-grid slots (client packets), is killed
 * ({@code OUT_OF_WORLD}, which hurts an invulnerable player) and asks to respawn 10 ticks later. {@code PlayerManager.respawn} removes the
 * dead body from the Nether with {@code removeEntityNow}, i.e. {@code PlayerEntity.remove()}: the player menu closes and the cursor stack
 * and the grid are dropped as items in the Nether (the death dropped only the inventory proper), before the new player appears at the
 * overworld's spawn point.
 */
final class ScenarioB4qdead2 extends ScenarioB4q {
    int portalTick() {
        return 5;
    }

    void click(Ctx c, int slot, int button, ItemStack expect) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(0, slot, button, ++PlayerProbe.interaction, 0, expect));
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (hops == 1 && dim == -1) {
            if (since == 2) held(c, 0, 4, 5, 0);
            if (since == 3) click(c, 36, 0, new ItemStack(4, 5, 0));
            if (since == 4) click(c, 1, 1, null);
            if (since == 5) click(c, 2, 1, null);
            if (since == 8) {
                boolean took = me(c).takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                c.lines.add("dkill i:" + c.i + " i:" + (took ? 1 : 0));
            }
            if (since == 18) requestRespawn(c);
            // a dead client sends nothing
            if (since < 8) step(c, 0, 0, true);
            return true;
        }
        return false;
    }
}
