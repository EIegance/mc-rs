package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "horsegone" (T2, N2): a horse that leaves the world while its menu is open. The stage of {@link ScenarioHorsemenu} (a walled pen,
 * a tame adult horse 2.5 blocks east of the player, a saddle in the first hotbar slot): the saddle in hand opens the horse menu (10), the
 * saddle is shift-clicked into the horse's saddle slot (14), the horse is removed ({@code mkill}, {@code Entity.remove()}) at 16: the
 * menu is no longer valid (the horse is not alive) and the server closes it at the player's next tick; the clicks that follow (every slot
 * picked up and put down, shift-clicked, a click outside the window) belong to a window that is closed, then the old window id is closed
 * again. 140 ticks.
 */
final class ScenarioHorsegone extends Scenario {
    int px, py, pz;
    int horse = -1;
    /** The id of the horse's window, as the client keeps using it. */
    int win = 0;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(win, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void close(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(win));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        D167.hashes(c, hashed);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 6, py + 4, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz + 5, px + 5, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 4, px - 5, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 5, py, pz - 4, px + 5, py + 2, pz + 4, 1, 0);
            horse = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 0, 0x0201, true, 40.0, 0.2, 0.6).networkId;
        }
        if (i == 4) {
            D167.give(c, 0, 329, 1);
            D167.give(c, 1, 420, 1);
            D167.give(c, 2, 280, 1);
        }
        int h2 = 29;
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, horse, 0);
        if (i == 12) win = c.p.menu.networkId;
        if (i == 14) click(c, h2, 0, 1);
        if (i == 16) {
            net.minecraft.entity.Entity h = entity(c, horse);
            h.remove();
            c.lines.add("mkill i:" + i + " i:" + horse);
        }
        // every slot picked up and put down again (two ticks each), then shift-clicked, a click outside the window
        if (i >= 20 && i < 20 + 2 * 38) {
            int s = (i - 20) / 2;
            click(c, s, 0, 0);
        }
        if (i >= 100 && i < 138) click(c, i - 100, 0, 1);
        if (i == 138) click(c, -999, 0, 0);
        if (i == 139) close(c);
    }
}
