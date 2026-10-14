package oracle;

import net.minecraft.block.entity.ChestBlockEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "chestmulti" (D196): a chest with chests on several sides ({@code ChestBlock.getInventory}: nested
 * {@code DoubleInventory}s, west, east, north and south in turn: slots north, west, centre, east, south). Five chests are set
 * with {@code put} (flags 2: no facing is worked out) in a cross; at 4 each gets stacks ({@code chestset i:tick i:x i:y i:z
 * i:slot i:id i:count i:damage}) and the east and south chests a custom name ({@code chestname i:tick i:x i:y i:z u:name}: the
 * first custom name in slot order is the window's). At 6 the player opens the centre chest (a 135-slot window, "Eastern"),
 * picks a stack up and puts it down (9 to 10), shift-clicks a stack of the east chest (12) and closes (16); at 20 he opens the
 * west chest (a double chest with the centre one) and shift-clicks the centre's first stack (24). A second player joins at 40.
 * {@code Item.random} is pinned at tick 1.
 */
final class ScenarioChestmulti extends StageMode {
    int menuId = 0;
    int cx, cz;

    void chestSet(Ctx c, int x, int z, int slot, int id, int count, int damage) {
        ChestBlockEntity ch = (ChestBlockEntity) c.world.getBlockEntity(x, py, z);
        ch.setItem(slot, new ItemStack(id, count, damage));
        c.lines.add("chestset i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage);
    }

    void chestName(Ctx c, int x, int z, String name) {
        ChestBlockEntity ch = (ChestBlockEntity) c.world.getBlockEntity(x, py, z);
        ch.setCustomName(name);
        StringBuilder u = new StringBuilder("u:");
        for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
        c.lines.add("chestname i:" + c.i + " i:" + x + " i:" + py + " i:" + z + " " + u);
    }

    /** A click in the open menu: the stack the client sees in the slot goes along. */
    void menuClick(Ctx c, int slot, int button, int mode) throws Exception {
        net.minecraft.inventory.slot.InventorySlot s = (net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot);
        ItemStack cur = s.getItem();
        ItemStack expect = cur == null ? null : cur.copy();
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void open(Ctx c, int x, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, py, z, 1, -1, 0, 0, 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            cx = px;
            cz = pz + 2;
            put(c, cx, py, cz, 54, 2);
            put(c, cx - 1, py, cz, 54, 2);
            put(c, cx + 1, py, cz, 54, 2);
            put(c, cx, py, cz - 1, 54, 2);
            put(c, cx, py, cz + 1, 54, 2);
        }
        if (c.i == 4) {
            chestSet(c, cx, cz - 1, 0, 4, 5, 0);
            chestSet(c, cx - 1, cz, 0, 3, 6, 0);
            chestSet(c, cx, cz, 0, 12, 7, 0);
            chestSet(c, cx + 1, cz, 0, 13, 8, 0);
            chestSet(c, cx, cz + 1, 0, 20, 9, 0);
            chestSet(c, cx, cz + 1, 26, 265, 3, 0);
            chestName(c, cx + 1, cz, "Eastern");
            chestName(c, cx, cz + 1, "Southern");
            selectSlot(c, 8);
        }
        if (c.i == 6) open(c, cx, cz);
        // [north 0-26, west 27-53, centre 54-80, east 81-107, south 108-134]
        if (c.i == 9) menuClick(c, 0, 0, 0);
        if (c.i == 10) menuClick(c, 1, 0, 0);
        if (c.i == 12) menuClick(c, 81, 0, 1);
        if (c.i == 16) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
        if (c.i == 20) open(c, cx - 1, cz);
        // [west 0-26, centre 27-53]
        if (c.i == 24) menuClick(c, 27, 0, 1);
        if (c.i == 28) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(menuId));
    }
}
