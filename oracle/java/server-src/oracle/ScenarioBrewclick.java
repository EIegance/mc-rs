package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "brewclick": the clicks on a brewing stand's slots that move part of a stack. {@code BrewingStandBlockEntity.removeItem}
 * hands over the whole stack whatever the amount: a right-click (mode 0 button 1) takes all of it, Q (mode 4) drops all of it, a
 * double-click (mode 6) takes {@code n} for the cursor and the slot's rest is gone; a stack of glass bottles that went whole into a
 * potion slot comes out whole by a right-click too. One stand in front of the player, fed and emptied through the menu.
 * Gives are recorded as {@code give i:tick i:slot i:id i:count i:meta}, blocks as {@code wfill}.
 */
final class ScenarioBrewclick extends Scenario {
    static final int OPEN_A = 1, CLICK = 3, CLOSE = 4, SET = 5;
    static final int H = 31;

    int px, py, pz;
    int menuId = 0;
    final List<int[]> script = new ArrayList<int[]>();

    void add(int tick, int op, int a, int b, int c) {
        script.add(new int[]{tick, op, a, b, c});
    }

    void set(int tick, int slot, int id, int count, int meta) {
        script.add(new int[]{tick, SET, slot, id, count * 100000 + meta});
    }

    ScenarioBrewclick() {
        // ten nether wart into the ingredient slot; the right-click takes it all, put it back, Q drops it all
        set(6, 0, 372, 10, 0);
        set(6, 1, 372, 10, 0);
        set(6, 2, 372, 60, 0);
        set(6, 3, 374, 5, 0);
        set(6, 4, 372, 64, 0);
        add(8, OPEN_A, 0, 0, 0);
        add(12, CLICK, H, 0, 1);
        add(16, CLICK, 3, 1, 0);
        add(20, CLICK, 3, 0, 0);
        add(24, CLICK, 3, 0, 4);
        // the next ten, dropped with ctrl-Q (the whole stack in both)
        add(28, CLICK, H + 1, 0, 1);
        add(32, CLICK, 3, 1, 4);
        // ten again, then the double-click: 60 wart on the cursor (n = 4), the slot's ten are taken and the rest is gone
        set(34, 0, 372, 10, 0);
        add(36, CLICK, H, 0, 1);
        add(40, CLICK, H + 2, 0, 0);
        add(44, CLICK, 0, 0, 6);
        add(48, CLICK, H + 2, 0, 0);
        // a stack of five glass bottles goes whole into a potion slot; the right-click takes it whole
        add(52, CLICK, H + 3, 0, 1);
        add(56, CLICK, 0, 1, 0);
        add(60, CLICK, H + 3, 0, 0);
        // the ingredient slot holding more than the double-click wants: a full stack and a cursor of 10
        set(62, 5, 372, 10, 0);
        add(64, CLICK, H + 4, 0, 1);
        add(68, CLICK, H + 5, 0, 0);
        add(72, CLICK, 1, 0, 6);
        add(76, CLICK, H + 5, 0, 0);
        add(80, CLOSE, 0, 0, 0);
    }

    void open(Ctx c, int x) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, py, pz + 3, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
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
            PotionUtil.fill(c, px - 1, py, pz + 1, px + 4, py + 3, pz + 5, 0, 0);
            PotionUtil.fill(c, px - 1, py - 1, pz + 1, px + 4, py - 1, pz + 5, 1, 0);
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 117, 0);
        }
        if (c.i < 2) return;
        for (int[] s : script) {
            if (s[0] != c.i) continue;
            switch (s[1]) {
                case OPEN_A: open(c, px); break;
                case CLICK: click(c, s[2], s[3], s[4]); break;
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case SET:
                    if (s[3] < 0) PotionUtil.clear(c, s[2]);
                    else PotionUtil.give(c, s[2], s[3], s[4] / 100000, s[4] % 100000);
                    break;
                default: throw new IllegalStateException();
            }
        }
    }
}
