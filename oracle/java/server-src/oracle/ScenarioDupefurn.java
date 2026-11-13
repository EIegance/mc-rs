package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "dupefurn" (dupe audit, parity lane): a block container that is broken while the player has its menu open, and the click that
 * follows in the SAME packet phase (before the server's own validity check closes the menu at the player's next tick). Vanilla's menu slots
 * share the stacks of the block entity; {@code breakBlock} drains them (size 0) to scatter them, so the open menu sees empty "ghost" stacks
 * (size 0, not null). The player is creative from 3 (the dig packet breaks the block at once and nothing drops but the scattered contents).
 * Four containers in a row at pz+2 (furnace, dispenser, hopper, brewing stand); each in turn (T = 10, 30, 50, 70): opened by a right-click
 * (T), a slot picked up and put back (T+4, T+6); at T+8 the dig packet and, in the same packet phase, a shift-click and a pickup of the
 * container's stacks; at T+10 the same window id is clicked again (the menu is closed by then), and closed at T+12. 100 ticks.
 */
final class ScenarioDupefurn extends CartBase {
    // {block id, meta, shift slot, pickup slot, first stack slot}
    static final int[][] KIND = {{61, 2, 0, 1}, {23, 3, 0, 1}, {154, 0, 0, 1}, {117, 0, 3, 0}};
    int win = 0;

    boolean secondPlayer() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            // the brewing stand block's own Random is not among the container blocks the probe pins (6000 + the block id)
            net.minecraft.block.Block blk = net.minecraft.block.Block.BY_ID[117];
            java.lang.reflect.Field rf = null;
            for (java.lang.reflect.Field f : blk.getClass().getDeclaredFields()) {
                if (f.getType() == java.util.Random.class && !java.lang.reflect.Modifier.isStatic(f.getModifiers())) rf = f;
            }
            rf.setAccessible(true);
            ((java.util.Random) rf.get(blk)).setSeed(6000 + 117);
        }
        if (i == 2) {
            stage(c);
            for (int k = 0; k < 4; k++) put(c, px - 3 + 2 * k, py, pz + 2, KIND[k][0], KIND[k][1]);
        }
        if (i == 3) gameMode(c, 1);
        if (i == 4) {
            cset(c, px - 3, 0, 15, 20, 0);
            cset(c, px - 3, 1, 263, 30, 0);
            cset(c, px - 3, 2, 265, 5, 0);
            cset(c, px - 1, 0, 262, 20, 0);
            cset(c, px - 1, 1, 1, 33, 0);
            cset(c, px + 1, 0, 5, 10, 0);
            cset(c, px + 1, 1, 280, 3, 0);
            cset(c, px + 3, 0, 373, 1, 0);
            cset(c, px + 3, 3, 372, 5, 0);
        }
        for (int k = 0; k < 4; k++) {
            int t = 10 + 20 * k;
            int x = px - 3 + 2 * k;
            int shift = KIND[k][2], pick = KIND[k][3];
            if (i == t) PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(x, py, pz + 2, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
            if (i == t + 4) menuClick(c, pick, 0, 0);
            if (i == t + 6) menuClick(c, pick, 0, 0);
            if (i == t + 8) {
                win = c.p.menu.networkId;
                PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.hand(0, x, py, pz + 2, 1));
                menuClick(c, shift, 0, 1);
                menuClick(c, pick, 0, 0);
            }
            if (i == t + 10) {
                PlayerProbe.queue(c.conn, c.lines, i, ScenarioEnchant.clickPacket(win, pick, 0, ++PlayerProbe.interaction, 0, null));
                PlayerProbe.queue(c.conn, c.lines, i, ScenarioEnchant.clickPacket(win, shift, 0, ++PlayerProbe.interaction, 1, null));
            }
            if (i == t + 12) PlayerProbe.queue(c.conn, c.lines, i, new net.minecraft.network.packet.CloseInventoryMenuPacket(win));
        }
    }

    /** A stack in slot {@code slot} of the container at (x, py, pz+2): {@code cset i:tick i:x i:y i:z i:slot i:id i:count i:damage i:0}. */
    void cset(Ctx c, int x, int slot, int id, int count, int damage) {
        net.minecraft.inventory.Inventory inv = (net.minecraft.inventory.Inventory) c.world.getBlockEntity(x, py, pz + 2);
        inv.setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("cset i:" + c.i + " i:" + x + " i:" + py + " i:" + (pz + 2) + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:0");
    }
}
