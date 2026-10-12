package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "dispensers2": the menus of a dispenser, a dropper and a hopper (over a chest, so it moves what it is given).
 * Arrows, cobblestone, an iron ingot, a sword and sticks go in and out by shift-clicks and every click kind; a cursor
 * stack is dropped by closing; the dropper is removed under its open menu (the server closes it); a second player
 * watches from 40.
 *
 * <p>Every block set is recorded as {@code put i:x i:y i:z i:id i:meta} (and {@code fill}), the removal as
 * {@code gone i:tick i:x i:y i:z}, so the Rust test repeats them.
 */
final class ScenarioDispensers2 extends Scenario {
    int px, py, pz;
    int menuId = 0;

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** A right-click on a block (the face toward the player) with the hotbar's selected stack in hand; opens the next menu. */
    void open(Ctx c, int x, int y, int z) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, 2, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.0F));
        menuId = menuId % 100 + 1;
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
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
            c.p.inventory.items[0] = new ItemStack(262, 10, 0);
            c.p.inventory.items[1] = new ItemStack(4, 20, 0);
            c.p.inventory.items[2] = new ItemStack(265, 1, 0);
            c.p.inventory.items[3] = new ItemStack(4, 40, 0);
            c.p.inventory.items[4] = new ItemStack(280, 64, 0);
            c.p.inventory.items[5] = new ItemStack(276, 1, 0);
            // a cleared stage with a stone floor; a dispenser, a dropper and a hopper over a chest in a row
            fill(c, px - 4, py, pz + 1, px + 4, py + 3, pz + 4, 0);
            fill(c, px - 4, py - 1, pz + 1, px + 4, py - 1, pz + 4, 1);
            put(c, px - 2, py, pz + 2, 23, 3);
            put(c, px, py, pz + 2, 158, 3);
            put(c, px + 2, py - 1, pz + 2, 54, 0);
            put(c, px + 2, py, pz + 2, 154, 0);
        }
        if (c.i < 2) return;
        int dx = px - 2, dy = py, dz = pz + 2;
        // the dispenser: arrows in by a shift-click, cobblestone by hand, then every click kind
        if (c.i == 20) open(c, dx, dy, dz);
        if (c.i == 24) click(c, 36, 0, 1);
        if (c.i == 28) click(c, 37, 0, 0);
        if (c.i == 29) click(c, 4, 0, 0);
        if (c.i == 32) click(c, 4, 1, 0);
        if (c.i == 33) click(c, 0, 0, 0);
        if (c.i == 34) click(c, 5, 1, 0);
        if (c.i == 35) click(c, 36, 0, 0);
        if (c.i == 36) click(c, 4, 4, 2);
        if (c.i == 37) click(c, 5, 0, 4);
        if (c.i == 40) close(c);
        // the dropper: the ingot in, out, in again
        if (c.i == 50) open(c, px, py, pz + 2);
        if (c.i == 54) click(c, 38, 0, 1);
        if (c.i == 56) click(c, 0, 0, 1);
        if (c.i == 58) click(c, 44, 0, 1);
        if (c.i == 60) close(c);
        // the hopper (it passes what it holds down to the chest)
        if (c.i == 70) open(c, px + 2, py, pz + 2);
        if (c.i == 74) click(c, 35, 0, 0);
        if (c.i == 75) click(c, 0, 0, 0);
        if (c.i == 78) click(c, 37, 0, 1);
        if (c.i == 82) click(c, 1, 0, 1);
        if (c.i == 86) click(c, 0, 0, 1);
        if (c.i == 90) close(c);
        // the dispenser again: arrows back in, things out
        if (c.i == 100) open(c, dx, dy, dz);
        if (c.i == 104) click(c, 36, 0, 1);
        if (c.i == 106) click(c, 4, 0, 1);
        if (c.i == 108) click(c, 0, 0, 1);
        if (c.i == 110) close(c);
        // the dropper: a stack on the cursor when the menu closes is dropped
        if (c.i == 120) open(c, px, py, pz + 2);
        if (c.i == 122) click(c, 0, 0, 0);
        if (c.i == 124) close(c);
        // the dropper is broken under its open menu
        if (c.i == 140) open(c, px, py, pz + 2);
        if (c.i == 142) click(c, 36, 0, 1);
        if (c.i == 150) {
            c.world.setBlock(px, py, pz + 2, 0);
            c.lines.add("gone i:150 i:" + px + " i:" + py + " i:" + (pz + 2));
        }
    }
}
