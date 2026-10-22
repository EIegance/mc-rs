package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "menuodd" (container audit, 2026-10-22): clicks on the player's own window (id 0, no screen opened) that the other
 * menu scenarios leave out. (1) A number key (mode 2) onto the four armour slots with the allowed piece, the wrong piece, a pumpkin
 * on the head, an empty hand slot - {@code slot.inventory == playerInventory} holds for the armour slots, so the hotbar item goes
 * INTO the slot when it is allowed there (the port put the worn piece in a free slot and left the armour slot empty). (2) Clicks
 * vanilla ignores without throwing: a slot below 0 in mode 0 / 1 / 3 / 4 / 6, a button other than 0 / 1 in mode 0 / 1, a number key
 * outside 0..8, modes 7 and up, the middle click without creative mode, a drop or double click with something in the wrong
 * place, drag stages out of order and an invalid drag mode. (3) A shift click on the armour slots, the grid and the empty result.
 * Clicks of modes 0 and 1 carry the stack the client sees in the slot ({@code ItemStack.matches}), the others none, as the client
 * sends them; a refused click is answered by the confirmation before the next one.
 *
 * <p>The player gets: hotbar 0..8 an iron chestplate, a leather tunic, a diamond helmet, an iron helmet, iron boots, leather boots,
 * a pumpkin, five apples, eight stone; slot 9 sixteen planks, slot 10 a diamond sword, slot 11 four sticks.
 * Records {@code give i:tick ...} (the stacks) and {@code clientpkt}. A second player joins at 40.
 */
final class ScenarioMenuodd extends StageMode {
    /** {slot, button, mode}: the clicks, one every two ticks from tick 6. */
    static final int[][] CLICKS = {
        // wear: pick the chestplate up, put it on the chest slot; the boots too and take them back
        {36, 0, 0}, {6, 0, 0}, {40, 0, 0}, {8, 0, 0}, {8, 0, 0},
        // number keys onto armour slots: swap with the allowed piece, onto an empty slot, swap heads, boots, the pumpkin on the head
        {6, 1, 2}, {5, 2, 2}, {5, 3, 2}, {8, 5, 2}, {8, 4, 2}, {5, 6, 2},
        // the wrong piece (apples on the chest slot, stone on the leg and boot slots): the worn piece goes to the hotbar, the apples to a free slot
        {6, 7, 2}, {7, 8, 2}, {8, 8, 2},
        // and back
        {5, 0, 2}, {6, 1, 2}, {8, 2, 2}, {5, 6, 2}, {7, 3, 2}, {7, 3, 2},
        // number keys onto the grid, the result and the main slots; a hotbar slot onto itself
        {1, 4, 2}, {0, 4, 2}, {9, 4, 2}, {36, 0, 2}, {10, 8, 2}, {11, 0, 2},
        // clicks vanilla does not throw on
        {-1, 0, 0}, {-5, 1, 1}, {-1, 0, 1}, {-999, 0, 0}, {-999, 1, 1}, {9, 2, 0}, {9, 3, 1}, {9, 5, 0},
        {36, 9, 2}, {36, 127, 2}, {36, -1, 2}, {9, 0, 3}, {-1, 0, 3}, {9, 0, 7}, {9, 0, 8}, {9, 0, 127}, {9, 0, -1},
        {-1, 0, 4}, {-999, 0, 4}, {-5, 1, 6}, {-1, 0, 6},
        // with something on the cursor: a drop and a middle click do nothing, a double click gathers
        {9, 0, 0}, {10, 0, 4}, {10, 0, 3}, {-1, 0, 4}, {-1, 0, 6}, {11, 0, 6}, {9, 0, 6}, {1, 0, 0},
        // drag stages out of order: stage 1, stage 2, an invalid drag mode (3), then a full left drag of the cursor stack over the grid
        {9, 1, 5}, {9, 2, 5}, {-999, 12, 5}, {9, 13, 5}, {9, 14, 5}, {-999, 3, 5}, {-999, 8, 5}, {-999, 0, 5}, {1, 1, 5}, {2, 1, 5}, {-999, 2, 5},
        {-999, 4, 5}, {3, 5, 5}, {-999, 6, 5},
        // a drag whose stage 0 is repeated and one that is cut by another mode in between
        {-999, 0, 5}, {-999, 0, 5}, {4, 1, 5}, {9, 0, 4}, {-999, 2, 5}, {0, 0, 0},
        // shift clicks: the empty result, an armour slot (to the main slots), a grid slot, the hotbar's armour pieces (to their slots)
        {0, 0, 1}, {5, 0, 1}, {1, 0, 1}, {36, 0, 1}, {37, 0, 1}, {38, 0, 1}, {39, 0, 1}, {40, 0, 1}, {41, 0, 1}, {42, 0, 1}, {6, 0, 1}, {7, 0, 1},
    };

    final java.util.List<int[]> planned = new java.util.ArrayList<int[]>();
    int lastId = 0;

    ScenarioMenuodd() {
        giveAt(3, 0, 307, 1, 0);
        giveAt(3, 1, 299, 1, 0);
        giveAt(3, 2, 310, 1, 0);
        giveAt(3, 3, 306, 1, 0);
        giveAt(3, 4, 309, 1, 0);
        giveAt(3, 5, 301, 1, 0);
        giveAt(3, 6, 86, 1, 0);
        giveAt(3, 7, 260, 5, 0);
        giveAt(3, 8, 1, 8, 0);
        giveAt(3, 9, 5, 16, 0);
        giveAt(3, 10, 276, 1, 0);
        giveAt(3, 11, 280, 4, 0);
    }

    ItemStack menuItem(Ctx c, int slot) {
        if (slot < 0 || slot >= c.p.menu.slots.size()) return null;
        ItemStack s = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
        return s == null ? null : s.copy();
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        runGives(c);
        if (c.i < 6 || (c.i - 6) % 2 != 0) return;
        int k = (c.i - 6) / 2;
        if (k >= CLICKS.length) return;
        int[] cl = CLICKS[k];
        // a click the server refused leaves the menu unsynced until the client answers (the confirmation of that click)
        if (!c.p.menu.isSynced(c.p)) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.InventoryMenuConfirmPacket(0, (short) lastId, true));
        }
        ItemStack expect = (cl[2] == 0 || cl[2] == 1) ? menuItem(c, cl[0]) : null;
        lastId = ++PlayerProbe.interaction;
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.clickPacket(0, cl[0], cl[1], lastId, cl[2], expect));
    }
}
