package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.stat.Stat;
import net.minecraft.stat.Stats;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statcraft" (A1 part 1, the statistics and achievements the server sends: packet 200). At tick 1 the probe dumps
 * every statistic the server may send ({@code Stats.ALL} without the local ones: {@code statset}) and the ids of the four
 * per-id arrays ({@code statarr i:array i:n (i:index i:statId){n}}; array 0 mined, 1 crafted, 2 used, 3 broken), which the test
 * compares with the port's tables. Then a survival player crafts through the menus: a log into planks and four planks into a
 * crafting table in the 2x2 grid of the player's menu (the table taken by a shift-click), and in a crafting table's 3x3 grid a
 * wooden pickaxe, a furnace, a hoe, bread, a cake (three milk buckets: the empty ones come back), a stone pickaxe, a wooden
 * sword, an enchanting table and a bookshelf (the result taken by hand or by shift-click), and 24 sticks by one shift-click; then
 * two furnace outputs (the probe puts the smelted stacks into the furnace's output slot: iron ingots taken by a shift-click,
 * cooked fish by a click). Every click is a client packet; the stacks are given by the probe ({@code give}).
 */
final class ScenarioStatcraft extends Scenario {
    static final int OPEN = 1, CLICK = 2, CLOSE = 3, SET = 4, CSET = 5, OPENF = 6;

    int px, py, pz;
    int menuId = 0;
    final List<Object[]> script = new ArrayList<Object[]>();
    /** Counts the script believes the inventory slots hold (to know whether the cursor still has a rest to put back). */
    final int[] have = new int[36];
    /** The next free tick of the script and the next empty inventory slot for results. */
    int t = 4;
    int dest = 20;
    boolean table;

    void add(int tick, int op, Object... a) {
        Object[] o = new Object[a.length + 2];
        o[0] = tick;
        o[1] = op;
        System.arraycopy(a, 0, o, 2, a.length);
        script.add(o);
    }

    void set(int slot, int id, int count) {
        add(4, SET, slot, id, count, 0);
        have[slot] = count;
    }

    /** The menu slot of inventory slot {@code s} in the open menu (the player's own, or a crafting table's). */
    int ms(int s) {
        if (table) return s < 9 ? 37 + s : s + 1;
        return s < 9 ? 36 + s : s;
    }

    /** The menu slot of inventory slot {@code s} in a furnace's menu. */
    static int msf(int s) {
        return s < 9 ? 30 + s : s - 6;
    }

    void click(int slot, int button, int mode) {
        add(t++, CLICK, slot, button, mode);
    }

    /**
     * One recipe: {@code src[cell]} is the inventory slot that supplies grid cell {@code cell} (1..9 in the table, 1..4 in the player's
     * menu; index 0 unused), -1 for an empty cell. Each source is picked up whole, put one by one into its cells and the rest put
     * back. The result is taken by a shift-click ({@code shift}) or picked up and put into an empty inventory slot.
     */
    void recipe(int[] src, boolean shift) {
        boolean[] done = new boolean[src.length];
        for (int a = 1; a < src.length; a++) {
            if (src[a] < 0 || done[a]) continue;
            int s = src[a];
            click(ms(s), 0, 0);
            int placed = 0;
            for (int b = a; b < src.length; b++) {
                if (src[b] == s && !done[b]) {
                    click(b, 1, 0);
                    done[b] = true;
                    placed++;
                }
            }
            have[s] -= placed;
            if (have[s] > 0) click(ms(s), 0, 0);
        }
        if (shift) {
            click(0, 0, 1);
        } else {
            click(0, 0, 0);
            click(ms(dest++), 0, 0);
        }
        t++;
    }

    ScenarioStatcraft() {
        // the inventory: the ingredients
        set(0, 17, 4);      // logs
        set(1, 5, 64);      // planks
        set(2, 280, 32);    // sticks
        set(3, 4, 32);      // cobblestone
        set(4, 296, 16);    // wheat
        set(5, 353, 4);     // sugar
        set(6, 344, 4);     // eggs
        set(7, 49, 8);      // obsidian
        set(8, 264, 2);     // diamonds
        set(9, 340, 4);     // books
        set(10, 335, 1);    // milk buckets
        set(11, 335, 1);
        set(12, 335, 1);
        set(13, 5, 6);      // two stacks of six planks for the shift-click of sticks
        set(14, 5, 6);
        t = 8;
        // the player's menu: a log into planks (by hand), four planks into a crafting table (shift-click)
        table = false;
        recipe(new int[]{0, 0, -1, -1, -1}, false);
        recipe(new int[]{0, 1, 1, 1, 1}, true);
        // the crafting table: opened by a right-click on the block three ahead
        add(t++, OPEN);
        t++;
        table = true;
        recipe(new int[]{0, 1, 1, 1, -1, 2, -1, -1, 2, -1}, false);                // wooden pickaxe
        recipe(new int[]{0, 3, 3, 3, 3, -1, 3, 3, 3, 3}, true);                    // furnace
        recipe(new int[]{0, 1, 1, -1, -1, 2, -1, -1, 2, -1}, false);               // wooden hoe
        recipe(new int[]{0, -1, -1, -1, 4, 4, 4, -1, -1, -1}, true);               // bread
        recipe(new int[]{0, 10, 11, 12, 5, 6, 5, 4, 4, 4}, false);                 // cake (the milk buckets come back empty)
        recipe(new int[]{0, 3, 3, 3, -1, 2, -1, -1, 2, -1}, false);                // stone pickaxe
        recipe(new int[]{0, -1, 1, -1, -1, 1, -1, -1, 2, -1}, false);              // wooden sword
        recipe(new int[]{0, -1, 9, -1, 8, 7, 8, 7, 7, 7}, false);                  // enchanting table
        recipe(new int[]{0, 1, 1, 1, 9, 9, 9, 1, 1, 1}, true);                     // bookshelf
        // 24 sticks by one shift-click: a stack of six planks in each of two cells, one above the other
        click(ms(13), 0, 0);
        click(2, 0, 0);
        click(ms(14), 0, 0);
        click(5, 0, 0);
        click(0, 0, 1);
        t++;
        add(t++, CLOSE);
        t += 2;
        // a furnace: iron ingots in the output slot taken by a shift-click, then cooked fish taken by a click
        add(t++, CSET, 265, 4);
        add(t++, OPENF);
        t++;
        table = false;
        click(2, 0, 1);
        t += 2;
        add(t++, CSET, 350, 5);
        t++;
        click(2, 0, 0);
        click(msf(30), 0, 0);
        t++;
        add(t++, CLOSE);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) dump(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 7, py + 6, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 58, 0);
            PotionUtil.fill(c, px + 3, py, pz + 3, px + 3, py, pz + 3, 61, 0);
        }
        if (c.i < 2) return;
        for (Object[] s : script) {
            if ((Integer) s[0] != c.i) continue;
            switch ((Integer) s[1]) {
                case OPEN: open(c, px, pz + 3); break;
                case OPENF: open(c, px + 3, pz + 3); break;
                case CLICK: click(c, (Integer) s[2], (Integer) s[3], (Integer) s[4]); break;
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case SET: PotionUtil.give(c, (Integer) s[2], (Integer) s[3], (Integer) s[4], (Integer) s[5]); break;
                case CSET: {
                    int x = px + 3, y = py, z = pz + 3;
                    ((net.minecraft.inventory.Inventory) c.world.getBlockEntity(x, y, z)).setItem(2, new ItemStack((Integer) s[2], (Integer) s[3], 0));
                    c.lines.add("cset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:2 i:" + s[2] + " i:" + s[3] + " i:0 i:0");
                    break;
                }
                default: throw new IllegalStateException();
            }
        }
    }

    /** Right-click on the top face of the block at (x, py, z). */
    void open(Ctx c, int x, int z) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, py, z, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    /** A click in the open menu; modes 0 and 1 carry the stack the client sees in the slot. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(c.p.menu.networkId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    /** {@code statset i:n (i:id){n}} for every statistic the server may send and {@code statarr i:array i:n (i:index i:id){n}}. */
    void dump(Ctx c) {
        List<Integer> ids = new ArrayList<Integer>();
        for (Object o : Stats.ALL) {
            Stat s = (Stat) o;
            if (!s.local) ids.add(s.id);
        }
        java.util.Collections.sort(ids);
        StringBuilder sb = new StringBuilder("statset i:" + ids.size());
        for (int id : ids) sb.append(" i:").append(id);
        c.lines.add(sb.toString());
        Stat[][] arrays = {Stats.BLOCKS_MINED, Stats.ITEMS_CRAFTED, Stats.ITEMS_USED, Stats.ITEMS_BROKEN};
        for (int a = 0; a < arrays.length; a++) {
            int n = 0;
            StringBuilder body = new StringBuilder();
            for (int i = 0; i < arrays[a].length; i++) {
                if (arrays[a][i] != null) {
                    body.append(" i:").append(i).append(" i:").append(arrays[a][i].id);
                    n++;
                }
            }
            c.lines.add("statarr i:" + a + " i:" + n + body);
        }
    }
}
