package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "dupehorse" (dupe audit, parity lane): a horse that dies while the player's menu of it is open, and the click that follows in
 * the SAME packet phase (before the server's validity check closes the menu at the player's next tick). The stage of
 * {@link ScenarioHorsegone}; the tame horse has 1 health. A saddle and iron horse armour are shift-clicked into the horse (14, 16); at 20 the
 * player hits the horse with the empty hand (it dies; {@code dropInventory} drops the saddle and the armour as the same stack objects the
 * menu shows) and, in the same packet phase, picks up the saddle and puts it into the hotbar; at 22 the armour slot of the old window id is
 * picked up and put down; the window is closed at 26. From 30 the player walks 2.25 blocks towards the drops and picks them up.
 * 70 ticks.
 */
final class ScenarioDupehorse extends Scenario {
    int px, py, pz;
    double x0;
    int horse = -1;
    int win = 0;
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(win != 0 && c.i > 20 ? win : c.p.menu.networkId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        if (i >= 30 && i <= 38) {
            PlayerProbe.queue(c.conn, c.lines, i, new PlayerMovePacket.PositionAndAngles(x0 + 0.25 * (i - 29), c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        D167.hashes(c, hashed);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            x0 = c.p.x;
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 6, py + 4, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 5, px + 5, py + 2, pz - 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz + 5, px + 5, py + 2, pz + 5, 1, 0);
            PotionUtil.fill(c, px - 5, py, pz - 4, px - 5, py + 2, pz + 4, 1, 0);
            PotionUtil.fill(c, px + 5, py, pz - 4, px + 5, py + 2, pz + 4, 1, 0);
            horse = D167.horse(c, px + 2.5, py, pz + 0.5, 90.0F, 0, 0x0201, true, 1.0, 0.2, 0.6).networkId;
        }
        if (i == 4) {
            D167.give(c, 0, 329, 1);
            D167.give(c, 1, 417, 1);
        }
        if (i == 8) selectSlot(c, 0);
        if (i == 10) interact(c, horse, 0);
        if (i == 14) click(c, 29, 0, 1);
        if (i == 16) click(c, 30, 0, 1);
        if (i == 20) {
            win = c.p.menu.networkId;
            interact(c, horse, 1);
            click(c, 0, 0, 0);
            click(c, 29, 0, 0);
        }
        if (i == 22) {
            click(c, 1, 0, 0);
            click(c, 30, 0, 0);
        }
        if (i == 26) PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(win));
    }
}
