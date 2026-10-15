package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "overopen" (D228): a menu opened while another one is open. Vanilla's {@code openBeaconMenu} and its relatives
 * (anvil, enchanting table, brewing stand, furnace, dispenser, crafting table) only {@code incrementSyncId} and replace
 * {@code menu}: the old menu is not closed (a crafting grid's items are lost, a chest keeps its viewer count and its lid
 * open, the cursor stack stays); only the chest and ender chest close the old menu first. The client then clicks in the
 * new window, and once in the old (stale) window.
 */
final class ScenarioOveropen extends Scenario {
    int px, py, pz;
    int menuId = 0;

    void useAt(Ctx c, int dx, int dz) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + dx, py, pz + dz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    void click(Ctx c, int id, int slot) throws Exception {
        ItemStack expect = null;
        if (id == menuId && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(id, slot, 0, ++PlayerProbe.interaction, 0, expect));
    }

    void close(Ctx c) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 3, py, pz - 3, px + 3, py + 3, pz + 3, 0, 0);
            PotionUtil.fill(c, px + 2, py, pz, px + 2, py, pz, 58, 0);
            PotionUtil.fill(c, px - 2, py, pz, px - 2, py, pz, 138, 0);
            PotionUtil.fill(c, px, py, pz + 2, px, py, pz + 2, 54, 0);
            PotionUtil.fill(c, px, py, pz - 2, px, py, pz - 2, 117, 0);
            PotionUtil.fill(c, px + 2, py, pz + 2, px + 2, py, pz + 2, 145, 0);
            PotionUtil.fill(c, px - 2, py, pz + 2, px - 2, py, pz + 2, 116, 0);
            PotionUtil.fill(c, px + 2, py, pz - 2, px + 2, py, pz - 2, 61, 0);
            PotionUtil.fill(c, px - 2, py, pz - 2, px - 2, py, pz - 2, 23, 0);
        }
        if (c.i == 5) PotionUtil.give(c, 0, 280, 5, 0);
        // the crafting table, an item in its grid, then the beacon (the grid's item is lost)
        if (c.i == 10) useAt(c, 2, 0);
        if (c.i == 12) click(c, menuId, 37);
        if (c.i == 14) click(c, menuId, 1);
        if (c.i == 16) useAt(c, -2, 0);
        if (c.i == 17) PotionUtil.give(c, 0, 280, 5, 0);
        if (c.i == 18) click(c, menuId, 28);
        if (c.i == 19) click(c, menuId - 1, 38);
        if (c.i == 20) close(c);
        // a chest (the chest's lid), the brewing stand over it
        if (c.i == 30) useAt(c, 0, 2);
        if (c.i == 32) useAt(c, 0, -2);
        if (c.i == 34) click(c, menuId, 31);
        if (c.i == 36) close(c);
        // the anvil, the cursor stack picked up, the enchanting table, the furnace, the dispenser, the crafting table
        if (c.i == 40) useAt(c, 2, 2);
        if (c.i == 41) PotionUtil.give(c, 0, 280, 5, 0);
        if (c.i == 42) click(c, menuId, 30);
        if (c.i == 44) useAt(c, -2, 2);
        if (c.i == 46) click(c, menuId, 0);
        if (c.i == 48) useAt(c, 2, -2);
        if (c.i == 50) click(c, menuId, 0);
        if (c.i == 52) useAt(c, -2, -2);
        if (c.i == 54) click(c, menuId, 9);
        if (c.i == 56) useAt(c, 2, 0);
        if (c.i == 58) click(c, menuId, 37);
        if (c.i == 60) close(c);
        // the beacon over the beacon
        if (c.i == 64) useAt(c, -2, 0);
        if (c.i == 66) useAt(c, -2, 0);
        if (c.i == 68) close(c);
    }
}
