package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "brewing" (D162): two brewing stands (A in front of the player, B three blocks to the right) fed through the
 * menu: water bottles (and a stack of five glass bottles, which goes whole into a potion slot) shift-clicked into the
 * potion slots, an ingredient into the ingredient slot (a second stack refused by the occupied slot), the ingredient taken
 * out and put back mid-brew (the brew restarts), then one 400-tick brew after another: nether wart (awkward), sugar
 * (swiftness), glowstone (swiftness II), gunpowder (splash) on stand A; nether wart, ghast tear (regeneration), redstone
 * (extended), fermented spider eye (corrupted) on stand B (whose leftover nether wart does nothing to awkward potions
 * after the first brew), with a comparator and a lamp behind stand B. The potions taken out at the end (the "potion"
 * achievement). Gives are recorded as
 * {@code give i:tick i:slot i:id i:count i:meta}, blocks as {@code wfill}; a second player (joined at 40) watches.
 */
final class ScenarioBrewing extends Scenario {
    static final int OPEN_A = 1, OPEN_B = 2, CLICK = 3, CLOSE = 4, SET = 5;
    static final int H = 31;

    int px, py, pz;
    int menuId = 0;
    final List<int[]> script = new ArrayList<int[]>();

    void add(int tick, int op, int a, int b, int c) {
        script.add(new int[]{tick, op, a, b, c});
    }

    /** A set of the hotbar slot {@code slot}: id -1 empties it. */
    void set(int tick, int slot, int id, int count, int meta) {
        script.add(new int[]{tick, SET, slot, id, count * 100000 + meta});
    }

    ScenarioBrewing() {
        // stand A: three water bottles and nether wart (a second stack of wart is refused by the occupied slot)
        set(6, 0, 373, 1, 0);
        set(6, 1, 373, 1, 0);
        set(6, 2, 373, 1, 0);
        set(6, 3, 372, 8, 0);
        set(6, 4, 372, 8, 0);
        add(8, OPEN_A, 0, 0, 0);
        add(12, CLICK, H, 0, 1);
        add(14, CLICK, H + 1, 0, 1);
        add(16, CLICK, H + 2, 0, 1);
        add(18, CLICK, H + 3, 0, 1);
        add(20, CLICK, H + 4, 0, 1);
        add(24, CLOSE, 0, 0, 0);
        // stand B: a stack of five glass bottles and two water bottles, nether wart
        set(28, 0, 374, 5, 0);
        set(28, 1, 373, 1, 0);
        set(28, 2, 373, 1, 0);
        set(28, 3, 372, 8, 0);
        add(30, OPEN_B, 0, 0, 0);
        add(34, CLICK, H, 0, 1);
        add(36, CLICK, H + 1, 0, 1);
        add(38, CLICK, H + 2, 0, 1);
        add(42, CLICK, H + 3, 0, 1);
        add(46, CLOSE, 0, 0, 0);
        // stand A mid-brew: the ingredient out (the timer is reset) and back in (the whole stack, from the main inventory)
        add(100, OPEN_A, 0, 0, 0);
        add(104, CLICK, 3, 0, 1);
        add(108, CLICK, 4, 0, 1);
        add(112, CLOSE, 0, 0, 0);
        // second brews: sugar on A, ghast tear on B
        set(516, 0, 353, 4, 0);
        add(520, OPEN_A, 0, 0, 0);
        add(524, CLICK, 3, 0, 1);
        add(528, CLICK, H, 0, 1);
        add(532, CLOSE, 0, 0, 0);
        set(540, 0, 370, 2, 0);
        add(542, OPEN_B, 0, 0, 0);
        add(546, CLICK, 3, 0, 1);
        add(550, CLICK, H, 0, 1);
        add(554, CLOSE, 0, 0, 0);
        // third brews: glowstone on A, redstone on B
        set(945, 0, 348, 4, 0);
        add(950, OPEN_A, 0, 0, 0);
        add(954, CLICK, 3, 0, 1);
        add(958, CLICK, H, 0, 1);
        add(962, CLOSE, 0, 0, 0);
        set(970, 0, 331, 4, 0);
        add(975, OPEN_B, 0, 0, 0);
        add(979, CLICK, 3, 0, 1);
        add(983, CLICK, H, 0, 1);
        add(987, CLOSE, 0, 0, 0);
        // fourth brews: gunpowder on A (splash), fermented spider eye on B
        set(1376, 0, 289, 4, 0);
        add(1380, OPEN_A, 0, 0, 0);
        add(1384, CLICK, 3, 0, 1);
        add(1388, CLICK, H, 0, 1);
        add(1392, CLOSE, 0, 0, 0);
        set(1396, 0, 376, 4, 0);
        add(1400, OPEN_B, 0, 0, 0);
        add(1404, CLICK, 3, 0, 1);
        add(1408, CLICK, H, 0, 1);
        add(1412, CLOSE, 0, 0, 0);
        // the potions out: stand A (the splash potions), then stand B
        add(1830, OPEN_A, 0, 0, 0);
        add(1834, CLICK, 0, 0, 1);
        add(1836, CLICK, 1, 0, 1);
        add(1838, CLICK, 2, 0, 1);
        add(1842, CLOSE, 0, 0, 0);
        add(1846, OPEN_B, 0, 0, 0);
        add(1850, CLICK, 1, 0, 1);
        add(1852, CLICK, 2, 0, 1);
        add(1854, CLICK, 0, 0, 1);
        add(1858, CLOSE, 0, 0, 0);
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
            // a cleared stage with a stone floor, the stands three blocks ahead
            PotionUtil.fill(c, px - 1, py, pz + 1, px + 4, py + 3, pz + 5, 0, 0);
            PotionUtil.fill(c, px - 1, py - 1, pz + 1, px + 4, py - 1, pz + 5, 1, 0);
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 117, 0);
            PotionUtil.fill(c, px + 3, py, pz + 3, px + 3, py, pz + 3, 117, 0);
            // a comparator behind stand B reads its inventory (facing 2: its input is the block at z - 1), a lamp in front
            PotionUtil.fill(c, px + 3, py, pz + 4, px + 3, py, pz + 4, 149, 2);
            PotionUtil.fill(c, px + 3, py, pz + 5, px + 3, py, pz + 5, 123, 0);
        }
        if (c.i < 2) return;
        for (int[] s : script) {
            if (s[0] != c.i) continue;
            switch (s[1]) {
                case OPEN_A: open(c, px); break;
                case OPEN_B: open(c, px + 3); break;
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
