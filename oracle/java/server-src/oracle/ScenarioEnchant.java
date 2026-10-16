package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.inventory.menu.EnchantingTableMenu;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.MenuClickButtonPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "enchant": the enchanting table. A table with 0, then 8, 15 and 32 (more than the 15 that count) bookshelves
 * around it; the player (xp levels set by the scenario, recorded as {@code xp i:tick i:level}) puts a sword, a
 * pickaxe, a book, a bow, armour and a hoe into the table's slot (shift-click, hotbar swap, hand), clicks the three
 * buttons (some too dear for the levels), takes the item out, drops it, drags a stack over the slot, and closes the
 * menu with an item in the slot, and the table is removed under an open menu.
 *
 * <p>The menu's own {@code Random} ({@code new Random()} in vanilla) is pinned to a recorded seed when the menu has
 * been made ({@code enchpin i:tick l:seed}); the menu's costs and last {@code seed} are recorded before each tick
 * ({@code enchinfo i:tick i:cost0 i:cost1 i:cost2 l:seed i:level}). Blocks are recorded as
 * {@code bput i:tick i:x i:y i:z i:id} (flags 2), the table's removal as {@code gone i:tick i:x i:y i:z}, its custom
 * name as {@code ename i:tick i:x i:y i:z}.
 */
final class ScenarioEnchant extends Scenario {
    static final int OPEN = 1, CLICK = 2, BUTTON = 3, CLOSE = 4, XP = 5, SHELVES = 6, GONE = 7, NAME = 8, PUT = 9, SUPPLY = 10;

    int px, py, pz;
    int menuId = 0;
    int pins = 0;
    Object lastPinned;
    final List<int[]> script = new ArrayList<int[]>();

    void add(int tick, int op, int a, int b, int c) {
        script.add(new int[]{tick, op, a, b, c});
    }

    ScenarioEnchant() {
        // phase A: no bookshelves, 30 levels
        add(2, XP, 30, 0, 0);
        add(10, OPEN, 0, 0, 0);
        add(14, CLICK, 28, 0, 1);   // the sword in
        add(18, BUTTON, 0, 0, 0);
        add(22, BUTTON, 1, 0, 0);   // already enchanted: the costs are 0
        add(26, CLICK, 0, 0, 1);    // out
        add(30, CLICK, 29, 0, 1);   // the pickaxe in
        add(34, BUTTON, 2, 0, 0);
        add(38, CLICK, 0, 0, 0);    // by hand: to the cursor
        add(40, CLICK, 29, 0, 0);   // and back
        add(44, CLICK, 30, 0, 1);   // a book in
        add(48, BUTTON, 1, 0, 0);
        add(52, CLICK, 0, 0, 1);
        add(56, CLICK, 34, 0, 1);   // one of five books in
        add(60, BUTTON, 0, 0, 0);
        add(64, CLICK, 0, 0, 1);
        add(68, CLICK, 35, 0, 1);   // a hoe: enchantable, enchantability 0
        add(72, BUTTON, 0, 0, 0);
        add(76, CLICK, 0, 0, 1);
        add(80, CLICK, 32, 0, 1);   // iron chestplate
        add(84, BUTTON, 1, 0, 0);
        add(88, CLICK, 0, 0, 1);
        add(92, CLOSE, 0, 0, 0);
        // phase B: 8 bookshelves, 10 levels
        add(96, SUPPLY, 0, 0, 0);
        add(96, SHELVES, 8, 0, 0);
        add(96, XP, 10, 0, 0);
        add(100, OPEN, 0, 0, 0);
        add(104, CLICK, 0, 3, 2);   // the bow in by a hotbar swap
        add(108, BUTTON, 2, 0, 0);
        add(112, BUTTON, 1, 0, 0);
        add(116, BUTTON, 0, 0, 0);
        add(120, CLICK, 0, 0, 4);   // dropped
        add(124, CLICK, 28, 0, 1);
        add(128, BUTTON, 1, 0, 0);
        add(131, CLICK, 0, 0, 1);   // the sword out
        add(133, CLICK, 34, 0, 0);  // the books to the cursor
        add(134, CLICK, -999, 0, 5);
        add(135, CLICK, 0, 1, 5);
        add(138, CLICK, -999, 2, 5);
        add(142, CLICK, 0, 0, 0);   // the cursor's book for the table's sword
        add(144, XP, 20, 0, 0);
        add(146, BUTTON, 0, 0, 0);
        add(150, CLICK, 0, 0, 1);
        add(154, CLICK, -999, 0, 0);
        add(158, CLOSE, 0, 0, 0);
        // phase C: 15 bookshelves, 50 levels
        add(162, SUPPLY, 0, 0, 0);
        add(162, SHELVES, 15, 0, 0);
        add(162, XP, 50, 0, 0);
        add(166, OPEN, 0, 0, 0);
        add(170, CLICK, 28, 0, 1);
        add(174, BUTTON, 2, 0, 0);
        add(178, CLICK, 0, 0, 1);
        add(182, CLICK, 31, 0, 1);
        add(186, BUTTON, 2, 0, 0);
        add(190, CLICK, 0, 0, 1);
        add(194, CLICK, 29, 0, 1);
        add(198, BUTTON, 1, 0, 0);
        add(202, CLICK, 0, 0, 1);
        add(206, CLICK, 30, 0, 1);
        add(210, BUTTON, 2, 0, 0);
        add(214, CLICK, 0, 0, 1);
        add(218, CLICK, 33, 0, 1);
        add(222, BUTTON, 2, 0, 0);
        add(226, CLICK, 0, 0, 1);
        add(230, CLICK, 36, 0, 1);
        add(234, BUTTON, 2, 0, 0);
        add(238, CLICK, 0, 0, 1);
        add(242, CLICK, 32, 0, 1);
        add(246, CLOSE, 0, 0, 0);   // closed with an item in the slot
        // phase D: 32 bookshelves (15 count), 100 levels
        add(250, SUPPLY, 0, 0, 0);
        add(250, SHELVES, 32, 0, 0);
        add(250, XP, 100, 0, 0);
        add(254, OPEN, 0, 0, 0);
        add(258, CLICK, 28, 0, 1);
        add(262, BUTTON, 2, 0, 0);
        add(266, CLICK, 0, 0, 1);
        add(270, CLICK, 33, 0, 1);
        add(274, BUTTON, 2, 0, 0);
        add(278, CLICK, 0, 0, 1);
        add(282, CLICK, 34, 0, 1);
        add(286, BUTTON, 2, 0, 0);
        add(290, CLOSE, 0, 0, 0);
        // the table is removed under an open menu
        add(296, SUPPLY, 0, 0, 0);
        add(300, OPEN, 0, 0, 0);
        add(304, CLICK, 31, 0, 1);
        add(310, GONE, 0, 0, 0);
        // a named table
        add(320, PUT, 0, 0, 0);
        add(320, SUPPLY, 0, 0, 0);
        add(322, NAME, 0, 0, 0);
        add(326, OPEN, 0, 0, 0);
        add(330, CLICK, 29, 0, 1);
        add(334, BUTTON, 0, 0, 0);
        add(338, CLOSE, 0, 0, 0);
    }

    void put(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("bput i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id);
    }

    /** The 16 positions of the ring two blocks out, at the table's height and one above: corners first. */
    int[][] ring() {
        List<int[]> l = new ArrayList<int[]>();
        int[][] corners = {{-2, -2}, {2, -2}, {-2, 2}, {2, 2}};
        int[][] mids = {{-2, 0}, {2, 0}, {0, -2}, {0, 2}};
        int[][] rest = {{-2, -1}, {-2, 1}, {2, -1}, {2, 1}, {-1, -2}, {1, -2}, {-1, 2}, {1, 2}};
        for (int h = 0; h < 2; h++) for (int[] o : corners) l.add(new int[]{o[0], h, o[1]});
        for (int h = 0; h < 2; h++) for (int[] o : mids) l.add(new int[]{o[0], h, o[1]});
        for (int h = 0; h < 2; h++) for (int[] o : rest) l.add(new int[]{o[0], h, o[1]});
        return l.toArray(new int[0][]);
    }

    void shelves(Ctx c, int n) {
        int[][] r = ring();
        for (int k = 0; k < n && k < r.length; k++) put(c, px + r[k][0], py + r[k][1], pz + 3 + r[k][2], 47);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("bfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void open(Ctx c) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px, py, pz + 3, 2, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.0F));
        menuId = menuId % 100 + 1;
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    /** PlayerProbe.clickPacket, but the stack carries its tag (an enchanted item: {@code Packet.writeItem}). */
    static net.minecraft.network.packet.Packet clickPacket(int menu, int slot, int button, int id, int action, ItemStack item) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        java.io.DataOutputStream o = new java.io.DataOutputStream(bo);
        o.writeByte(menu);
        o.writeShort(slot);
        o.writeByte(button);
        o.writeShort(id);
        o.writeByte(action);
        net.minecraft.network.packet.Packet.writeItem(item, o);
        net.minecraft.network.packet.Packet pk = new net.minecraft.network.packet.InventoryMenuClickSlotPacket();
        pk.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
        return pk;
    }

    /** The menu's Random is pinned once per menu, the tick after it was opened. */
    void pin(Ctx c) throws Exception {
        Object m = c.p.menu;
        if (m instanceof EnchantingTableMenu && m != lastPinned) {
            lastPinned = m;
            java.lang.reflect.Field rf = Names.field(EnchantingTableMenu.class, "random");
            rf.setAccessible(true);
            long seed = 91000 + ++pins;
            ((java.util.Random) rf.get(m)).setSeed(seed);
            c.lines.add("enchpin i:" + c.i + " l:" + seed);
        }
    }

    /** A fresh set of unenchanted items in the hotbar. */
    void supply(Ctx c) {
        c.p.inventory.items[0] = new ItemStack(276, 1, 0);
        c.p.inventory.items[1] = new ItemStack(257, 1, 0);
        c.p.inventory.items[2] = new ItemStack(340, 1, 0);
        c.p.inventory.items[3] = new ItemStack(261, 1, 0);
        c.p.inventory.items[4] = new ItemStack(307, 1, 0);
        c.p.inventory.items[5] = new ItemStack(314, 1, 0);
        c.p.inventory.items[6] = new ItemStack(340, 5, 0);
        c.p.inventory.items[7] = new ItemStack(290, 1, 0);
        c.p.inventory.items[8] = new ItemStack(301, 1, 0);
        c.lines.add("supply i:" + c.i);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            supply(c);
            // a cleared stage with a stone floor, the table three blocks ahead
            fill(c, px - 3, py, pz + 1, px + 3, py + 3, pz + 5, 0);
            fill(c, px - 3, py - 1, pz + 1, px + 3, py - 1, pz + 5, 1);
            put(c, px, py, pz + 3, 116);
        }
        if (c.i < 2) return;
        pin(c);
        if (c.p.menu instanceof EnchantingTableMenu) {
            EnchantingTableMenu m = (EnchantingTableMenu) c.p.menu;
            c.lines.add("enchinfo i:" + c.i + " i:" + m.enchantingCosts[0] + " i:" + m.enchantingCosts[1] + " i:" + m.enchantingCosts[2] + " l:" + m.seed + " i:" + c.p.xpLevel);
        }
        for (int[] s : script) {
            if (s[0] != c.i) continue;
            switch (s[1]) {
                case OPEN: open(c); break;
                case CLICK: click(c, s[2], s[3], s[4]); break;
                case BUTTON: {
                    MenuClickButtonPacket bp = new MenuClickButtonPacket();
                    bp.menuId = menuId;
                    bp.buttonId = s[2];
                    PlayerProbe.queue(c.conn, c.lines, c.i, bp);
                    break;
                }
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case XP:
                    c.p.xpLevel = s[2];
                    c.lines.add("xp i:" + c.i + " i:" + s[2]);
                    break;
                case SHELVES: shelves(c, s[2]); break;
                case SUPPLY: supply(c); break;
                case GONE:
                    c.world.setBlock(px, py, pz + 3, 0);
                    c.lines.add("gone i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 3));
                    break;
                case PUT: put(c, px, py, pz + 3, 116); break;
                case NAME:
                    ((net.minecraft.block.entity.EnchantingTableBlockEntity) c.world.getBlockEntity(px, py, pz + 3)).setCustomName("Arcane");
                    c.lines.add("ename i:" + c.i + " i:" + px + " i:" + py + " i:" + (pz + 3));
                    break;
                default: throw new IllegalStateException();
            }
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }
}
