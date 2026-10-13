package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "enderchest" (D164): ender chests. Three set by the probe in a row (A, C, and B under a stone block), a fourth
 * placed with the item (it turns to face the player). The player fills the ender inventory through chest A (shift-clicks
 * from the hotbar, picks up and places stacks, a right-click split), closes it, finds the same items in chest C, empties
 * a slot through it, tries chest B (a solid block above: nothing opens), opens the placed chest D, has chest A removed
 * while it is open (the menu closes by itself), and mines C with a diamond pickaxe (eight obsidian drop). The lid
 * animation, the sounds and the block events every 20 ticks go to the second player (joined at 40), who is out of reach
 * of the menu. Gives are recorded as {@code give i:tick i:slot i:id i:count i:meta}, blocks as {@code wfill}; the player's
 * save data at the end has the {@code EnderItems}.
 */
final class ScenarioEnderchest extends Scenario {
    static final int OPEN = 1, CLICK = 2, CLOSE = 3, SET = 4, USE = 5, DIG = 6, FILL = 7;
    /** The first hotbar slot of a 27 + 36 slot menu. */
    static final int H = 54;

    int px, py, pz;
    int menuId = 0;
    final List<int[]> script = new ArrayList<int[]>();

    void add(int tick, int op, int a, int b, int c) {
        script.add(new int[]{tick, op, a, b, c});
    }

    void set(int tick, int slot, int id, int count, int meta) {
        script.add(new int[]{tick, SET, slot, id, count * 100000 + meta});
    }

    ScenarioEnderchest() {
        set(4, 0, 264, 5, 0);
        set(4, 1, 4, 64, 0);
        set(4, 2, 257, 1, 0);
        set(4, 3, 260, 3, 0);
        set(4, 4, 278, 1, 0);
        set(4, 8, 130, 3, 0);
        // chest A: the hotbar stacks shift-clicked in, a stack picked up and put down, another split with the right button
        add(8, OPEN, 0, 0, 0);
        add(12, CLICK, H, 0, 1);
        add(14, CLICK, H + 1, 0, 1);
        add(16, CLICK, H + 2, 0, 1);
        add(18, CLICK, H + 3, 0, 1);
        add(22, CLICK, 0, 0, 0);
        add(24, CLICK, 13, 0, 0);
        add(26, CLICK, 1, 1, 0);
        add(28, CLICK, 14, 0, 0);
        add(32, CLOSE, 0, 0, 0);
        // chest C (three blocks to the right): the same items; the stack in slot 13 comes back into the inventory
        add(44, OPEN, 3, 0, 0);
        add(48, CLICK, 13, 0, 1);
        add(52, CLOSE, 0, 0, 0);
        // chest B: a solid block above, nothing opens
        add(58, OPEN, -3, 0, 0);
        // the item placed on the floor (slot 8), then its menu
        add(62, USE, 1, 1, 0);
        add(66, OPEN, 1, 0, -2);
        add(70, CLICK, H + 1, 0, 1);
        add(72, CLOSE, 0, 0, 0);
        // chest A is removed while it is open
        add(76, OPEN, 0, 0, 0);
        add(80, CLICK, 5, 0, 0);
        add(82, FILL, 0, 0, 0);
        // it comes back (a new block entity), chest A is opened and closed again; the lid
        add(90, FILL, 1, 0, 0);
        add(94, OPEN, 0, 0, 0);
        add(110, CLOSE, 0, 0, 0);
        // mining chest C with the diamond pickaxe
        set(114, 4, 278, 1, 0);
        add(116, DIG, 0, 0, 0);
        add(200, DIG, 1, 0, 0);
    }

    void open(Ctx c, int dx, int dz) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + dx, py, pz + 3 + dz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 5, py + 3, pz + 6, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 5, py - 1, pz + 6, 1, 0);
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 130, 2);
            PotionUtil.fill(c, px + 3, py, pz + 3, px + 3, py, pz + 3, 130, 2);
            PotionUtil.fill(c, px - 3, py, pz + 3, px - 3, py, pz + 3, 130, 2);
            PotionUtil.fill(c, px - 3, py + 1, pz + 3, px - 3, py + 1, pz + 3, 1, 0);
        }
        if (c.i < 2) return;
        for (int[] s : script) {
            if (s[0] != c.i) continue;
            switch (s[1]) {
                case OPEN:
                    open(c, s[2], s[4]);
                    if (s[2] != -3) menuId = menuId % 100 + 1;
                    break;
                case CLICK: click(c, s[2], s[3], s[4]); break;
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case SET:
                    if (s[3] < 0) PotionUtil.clear(c, s[2]);
                    else PotionUtil.give(c, s[2], s[3], s[4] / 100000, s[4] % 100000);
                    break;
                case USE: {
                    selectSlot(c, 8);
                    // the floor block at (px + 1, py - 1, pz + 1), its top face
                    ItemStack held = c.p.inventory.items[8];
                    PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 1, py - 1, pz + 1, 1, held.id, held.size, held.getMetadata(), 0.5F, 1.0F, 0.5F));
                    break;
                }
                case DIG:
                    if (s[2] == 0) {
                        selectSlot(c, 4);
                        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px + 3, py, pz + 3, 1));
                    } else {
                        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, px + 3, py, pz + 3, 1));
                    }
                    break;
                case FILL:
                    if (s[2] == 0) PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 0, 0);
                    else PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 130, 2);
                    break;
                default: throw new IllegalStateException();
            }
        }
    }
}
