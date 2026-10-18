package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "craftspecial" (S1 of the coverage gaps): the four special crafting recipes the port had refused, every result taken
 * by click, shift-click, hotbar key or drop. The grid is filled by the probe straight into the menu's slots
 * ({@code gridset i:tick i:slot x:stack}, {@code gridclear i:tick i:slot}; the stack as {@code ItemStack.writeNbt} saved it), then
 * the result slot is clicked (a real packet). First the 2 x 2 grid of the player's own menu, then a crafting table:
 * dyed leather armour (one to eight dyes, a re-dye, iron armour, two pieces, a stick: no result), firework stars (each modifier,
 * too many shapes, ghast tear, no dye, two gunpowder: none), faded stars (and the ones without the Explosion tag), rockets (paper,
 * one to three gunpowder, up to seven stars, too much of anything: none), map copies (empty maps, a name, no data, none for
 * two filled maps), map zoom (a chain from scale 0 to 4 by clicking the results into the grid, a fifth zoom refused, a map without
 * data, shift-click, hotbar key and drop). Gives are recorded as {@code give}; the maps' save data as {@code mapnbt i:id x:bytes}.
 */
final class ScenarioCraftspecial extends Scenario {
    static final int TICKS = 260;
    static final int GRID = 1, GRIDCLEAR = 2, CLICK = 3, CLEARINV = 4, GIVE = 5, SELECT = 6, USEMAP = 7, OPEN = 8, TABLE = 9, DUMP = 10, CLOSE = 11;

    /** A stack to build when its tick comes (never share a stack object between runs). */
    static final class S {
        final int id, size, meta;
        int kind;
        int[] a;
        String name;

        S(int id, int size, int meta) {
            this.id = id;
            this.size = size;
            this.meta = meta;
        }

        ItemStack make() {
            ItemStack st = new ItemStack(id, size, meta);
            if (kind == 1) {
                // a dyed leather piece
                NbtCompound tag = new NbtCompound();
                NbtCompound d = new NbtCompound("display");
                d.putInt("color", a[0]);
                tag.putCompound("display", d);
                st.setNbt(tag);
            } else if (kind == 2) {
                st.setName(name);
            } else if (kind == 3) {
                // a firework star: a[0] type, a[1] flicker, a[2] trail, a[3] number of fade colours, then the colours, then the fades
                NbtCompound tag = new NbtCompound();
                NbtCompound ex = new NbtCompound("Explosion");
                int nf = a[3];
                int nc = a.length - 4 - nf;
                int[] colors = new int[nc];
                for (int k = 0; k < nc; k++) colors[k] = a[4 + k];
                ex.putIntArray("Colors", colors);
                ex.putByte("Type", (byte) a[0]);
                if (a[1] != 0) ex.putBoolean("Flicker", true);
                if (a[2] != 0) ex.putBoolean("Trail", true);
                if (nf > 0) {
                    int[] fades = new int[nf];
                    for (int k = 0; k < nf; k++) fades[k] = a[4 + nc + k];
                    ex.putIntArray("FadeColors", fades);
                }
                tag.put("Explosion", ex);
                st.setNbt(tag);
            } else if (kind == 4) {
                // a tag without an Explosion
                NbtCompound tag = new NbtCompound();
                tag.putInt("foo", 5);
                st.setNbt(tag);
            }
            return st;
        }
    }

    static S s(int id, int size, int meta) {
        return new S(id, size, meta);
    }

    static S dye(int meta) {
        return s(351, 1, meta);
    }

    static S colored(int id, int rgb) {
        S x = s(id, 1, 0);
        x.kind = 1;
        x.a = new int[]{rgb};
        return x;
    }

    static S named(int id, int meta, String name) {
        S x = s(id, 1, meta);
        x.kind = 2;
        x.name = name;
        return x;
    }

    /** A star: type, flicker, trail, fade colours, then the colours. */
    static S star(int type, int flicker, int trail, int[] fades, int... colors) {
        S x = s(402, 1, 0);
        x.kind = 3;
        x.a = new int[4 + colors.length + fades.length];
        x.a[0] = type;
        x.a[1] = flicker;
        x.a[2] = trail;
        x.a[3] = fades.length;
        System.arraycopy(colors, 0, x.a, 4, colors.length);
        System.arraycopy(fades, 0, x.a, 4 + colors.length, fades.length);
        return x;
    }

    static final int[] NONE = new int[0];
    static S gp() {
        return s(289, 1, 0);
    }

    static S paper() {
        return s(339, 1, 0);
    }

    static S map(int meta) {
        return s(358, 1, meta);
    }

    static S empty() {
        return s(395, 1, 0);
    }

    int px, py, pz;
    int menuId = 0;
    int t = 12;
    int row = 0;
    final List<Object[]> script = new ArrayList<Object[]>();

    void add(int tick, int op, Object... a) {
        Object[] o = new Object[a.length + 2];
        o[0] = tick;
        o[1] = op;
        System.arraycopy(a, 0, o, 2, a.length);
        script.add(o);
    }

    /**
     * One craft: the cells set (null: empty), the result clicked in {@code mode} (0 and the click puts the cursor on a hotbar slot,
     * 1 shift-click, 2 hotbar key {@code btn}, 4 drop), then the grid and the inventory cleared.
     */
    void craft(int base, int hot, int mode, int btn, S... cells) {
        for (int i = 0; i < cells.length; i++) if (cells[i] != null) add(t, GRID, base + i, cells[i]);
        t++;
        add(t, CLICK, 0, btn, mode);
        if (mode == 0) {
            t++;
            add(t, CLICK, hot + (row % 9), 0, 0);
        }
        t++;
        for (int i = 0; i < cells.length; i++) if (cells[i] != null) add(t, GRIDCLEAR, base + i);
        add(t, CLEARINV);
        row++;
    }

    void table(int mode, int btn, S... cells) {
        craft(1, 37, mode, btn, cells);
    }

    void own(int mode, int btn, S... cells) {
        craft(1, 36, mode, btn, cells);
    }

    ScenarioCraftspecial() {
        // an empty map used in the air makes map_0 (scale 0, around the player)
        add(4, GIVE, 0, 395, 2, 0);
        add(6, SELECT, 0);
        add(8, USEMAP, 395, 2, 0);
        add(10, CLEARINV);

        // ---- the 2 x 2 grid of the player's own menu (window 0) ----
        own(0, 0, s(298, 1, 0), dye(1), null, null);
        own(1, 0, dye(4), s(301, 1, 0), dye(2), null);
        own(0, 0, gp(), dye(3), null, null);
        own(1, 0, map(0), empty(), null, null);
        own(2, 3, colored(299, 0x336699), dye(1), dye(5), null);
        own(0, 0, paper(), gp(), null, null);
        t++;
        // ---- a crafting table three blocks ahead ----
        add(t, OPEN, 0);
        t += 4;

        // dyed leather armour
        table(0, 0, s(298, 1, 0), dye(1));
        table(1, 0, s(299, 1, 0), dye(2), dye(4));
        table(0, 0, dye(15), s(300, 1, 0), dye(11), dye(5));
        table(2, 1, s(301, 1, 0), dye(0));
        table(0, 0, s(298, 1, 0), dye(1), dye(1), dye(1), dye(1), dye(1), dye(1), dye(1), dye(1));
        table(0, 0, colored(299, 0xFF0000), dye(4));
        table(1, 0, colored(298, 0x00FF00), dye(1), dye(1), dye(11));
        table(0, 0, s(306, 1, 0), dye(1));
        table(0, 0, s(298, 1, 0), s(301, 1, 0), dye(1));
        table(0, 0, s(298, 1, 0), dye(1), s(280, 1, 0));
        table(0, 0, s(301, 2, 0), dye(15));
        table(1, 0, s(298, 1, 20), dye(14));
        table(0, 0, named(300, 0, "Pants"), dye(6), dye(7));
        table(0, 0, s(298, 1, 0));
        table(0, 0, dye(1), dye(2));
        table(0, 0, s(299, 1, 0), dye(0), dye(2), dye(3), dye(4), dye(5), dye(6), dye(7), dye(8));
        table(1, 0, s(300, 1, 0), dye(1), dye(9), dye(10), dye(11), dye(12), dye(13), dye(14), dye(15));

        // firework stars
        table(0, 0, gp(), dye(1));
        table(1, 0, gp(), dye(1), dye(4), s(348, 1, 0));
        table(0, 0, s(264, 1, 0), dye(2), gp());
        table(0, 0, gp(), dye(3), s(385, 1, 0));
        table(2, 2, gp(), dye(5), s(288, 1, 0));
        table(0, 0, gp(), dye(6), s(371, 1, 0));
        table(1, 0, gp(), dye(7), s(397, 1, 3));
        table(0, 0, gp(), dye(8), s(288, 1, 0), s(397, 1, 0));
        table(0, 0, gp(), dye(9), s(370, 1, 0));
        table(0, 0, gp(), s(348, 1, 0));
        table(0, 0, gp(), gp(), dye(1));
        table(0, 0, gp(), dye(1), s(348, 1, 0), s(264, 1, 0), dye(12), dye(13), s(371, 1, 0));
        table(1, 0, gp(), dye(15), dye(14), dye(13), dye(12), dye(11), dye(10), dye(9));
        table(0, 0, dye(1), gp(), dye(0));

        // faded stars
        table(0, 0, star(1, 0, 0, NONE, 0xFF0000, 0x00FF00), dye(4));
        table(1, 0, star(2, 1, 1, NONE, 0x112233), dye(4), dye(5), dye(6));
        table(0, 0, star(0, 0, 0, NONE, 5), dye(4), s(348, 1, 0));
        table(0, 0, s(402, 1, 0), dye(4));
        table(0, 0, dye(4), s(402, 1, 0));
        table(0, 0, tagged(), dye(4));
        table(0, 0, star(3, 0, 1, new int[]{7, 8}, 9), dye(2));
        table(0, 0, star(0, 0, 0, NONE, 5), star(0, 0, 0, NONE, 6), dye(4));
        table(2, 4, star(4, 1, 0, NONE, 1, 2, 3), dye(15), dye(0));

        // rockets
        table(0, 0, paper(), gp());
        table(1, 0, paper(), gp(), gp(), gp());
        table(0, 0, paper(), gp(), star(1, 0, 0, NONE, 0xFF0000));
        table(2, 5, paper(), gp(), gp(), star(2, 1, 1, new int[]{3}, 0x00FF00), star(0, 0, 0, NONE, 7));
        table(1, 0, paper(), gp(), star(0, 0, 0, NONE, 1), star(1, 0, 0, NONE, 2), star(2, 0, 0, NONE, 3), star(3, 0, 0, NONE, 4),
              star(4, 0, 0, NONE, 5), star(0, 1, 0, NONE, 6), star(1, 0, 1, NONE, 7));
        table(0, 0, paper(), gp(), s(402, 1, 0), star(2, 0, 0, NONE, 5));
        table(0, 0, paper(), gp(), gp(), gp(), gp());
        table(0, 0, paper(), paper(), gp());
        table(0, 0, paper(), gp(), dye(1));
        table(0, 0, gp(), star(1, 0, 0, NONE, 1));
        table(0, 0, paper(), star(1, 0, 0, NONE, 1));
        table(4, 1, paper(), gp(), star(1, 0, 0, NONE, 1), star(2, 0, 0, NONE, 2), star(3, 0, 0, NONE, 3));

        // map copies
        table(0, 0, map(0), empty());
        table(1, 0, map(0), empty(), empty());
        table(0, 0, empty(), empty(), empty(), empty(), empty(), empty(), empty(), empty(), map(0));
        table(0, 0, named(358, 0, "Atlas"), empty());
        table(0, 0, map(0), map(1), empty());
        table(0, 0, empty(), empty());
        table(0, 0, map(0));
        table(0, 0, map(0), empty(), paper());
        table(0, 0, map(77), empty());
        table(2, 7, map(0), empty(), empty(), empty());

        // map zoom: a chain from scale 0 to 4 (each result clicked into the centre), the fifth refused
        for (int k = 0; k < 9; k++) if (k != 4) add(t, GRID, 1 + k, paper());
        add(t, GRID, 5, map(0));
        t++;
        add(t, CLICK, 0, 0, 0);
        t++;
        for (int round = 0; round < 3; round++) {
            for (int k = 0; k < 9; k++) if (k != 4) add(t, GRID, 1 + k, paper());
            add(t, CLICK, 5, 0, 0);
            t++;
            add(t, CLICK, 0, 0, 0);
            t++;
        }
        for (int k = 0; k < 9; k++) if (k != 4) add(t, GRID, 1 + k, paper());
        add(t, CLICK, 5, 0, 0);
        t++;
        add(t, CLICK, 5, 0, 0);
        t++;
        add(t, CLICK, 37, 0, 0);
        t++;
        for (int k = 0; k < 9; k++) if (k != 4) add(t, GRIDCLEAR, 1 + k);
        add(t, GRIDCLEAR, 5);
        add(t, CLEARINV);
        // the same with a shift-click (the original makes the data twice), a hotbar key, a drop, a map that has no data
        table(1, 0, paper(), paper(), paper(), paper(), map(2), paper(), paper(), paper(), paper());
        table(2, 0, paper(), paper(), paper(), paper(), map(1), paper(), paper(), paper(), paper());
        table(0, 0, paper(), paper(), paper(), paper(), map(90), paper(), paper(), paper(), paper());
        table(0, 0, paper(), paper(), paper(), paper(), map(4), paper(), paper(), paper(), paper());
        table(0, 0, paper(), paper(), paper(), paper(), map(3), paper(), paper(), paper(), empty());
        table(0, 0, paper(), paper(), paper(), paper(), map(3), paper(), paper(), paper());
        table(4, 0, paper(), paper(), paper(), paper(), map(0), paper(), paper(), paper(), paper());
        table(0, 0, paper(), paper(), paper(), paper(), named(358, 3, "Zoomed"), paper(), paper(), paper(), paper());
        t++;
        // one more empty map in the air: the id it takes shows the counter
        add(t, GIVE, 0, 395, 1, 0);
        add(t, SELECT, 0);
        t += 2;
        add(t, USEMAP, 395, 1, 0);
        if (t >= TICKS - 5) throw new IllegalStateException("the script is too long: " + t);
    }

    static S tagged() {
        S x = s(402, 1, 0);
        x.kind = 4;
        return x;
    }

    ItemStack held(Ctx c) {
        return c.p.inventory.items[c.p.inventory.selectedSlot];
    }

    void open(Ctx c) throws Exception {
        ItemStack h = held(c);
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px, py, pz + 3, 1, h == null ? -1 : h.id, h == null ? 0 : h.size, h == null ? 0 : h.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    /** A click in the current menu (the table once opened, else window 0); modes 0 and 1 carry the stack the client sees. */
    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        int window = tableOpen ? menuId : 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(window, slot, button, ++PlayerProbe.interaction, mode, expect));
        // the client answers a rejected click with a confirmation (a menu the server holds back until it comes ignores every click)
        confirmWindow = window;
        confirmId = PlayerProbe.interaction;
    }

    int confirmWindow = -1;
    short confirmId;

    boolean tableOpen;

    void gridSet(Ctx c, int slot, S st) throws Exception {
        ItemStack s = st.make();
        NbtCompound n = new NbtCompound();
        s.writeNbt(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).setItem(s);
        c.lines.add("gridset i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void dump(Ctx c) throws Exception {
        for (int id = 0; id < 30; id++) {
            net.minecraft.world.map.SavedMapData d = (net.minecraft.world.map.SavedMapData) c.world.loadSavedData(net.minecraft.world.map.SavedMapData.class, "map_" + id);
            if (d == null) continue;
            NbtCompound n = new NbtCompound();
            d.writeNbt(n);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
            c.lines.add("mapnbt i:" + id + " " + ServerProbe.hex(bo.toByteArray()));
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 7, py + 10, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
            // the crafting table, three blocks ahead
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 58, 0);
        }
        if (c.i < 2) return;
        if (confirmWindow >= 0) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.InventoryMenuConfirmPacket(confirmWindow, confirmId, true));
            confirmWindow = -1;
        }
        for (Object[] s : script) {
            if ((Integer) s[0] != c.i) continue;
            switch ((Integer) s[1]) {
                case GRID: gridSet(c, (Integer) s[2], (S) s[3]); break;
                case GRIDCLEAR:
                    ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get((Integer) s[2])).setItem(null);
                    c.lines.add("gridclear i:" + c.i + " i:" + s[2]);
                    break;
                case CLICK: click(c, (Integer) s[2], (Integer) s[3], (Integer) s[4]); break;
                case CLEARINV:
                    for (int k = 0; k < 36; k++) if (c.p.inventory.items[k] != null) PotionUtil.clear(c, k);
                    break;
                case GIVE: PotionUtil.give(c, (Integer) s[2], (Integer) s[3], (Integer) s[4], (Integer) s[5]); break;
                case SELECT: selectSlot(c, (Integer) s[2]); break;
                case USEMAP: PotionUtil.use(c, (Integer) s[2], (Integer) s[3], (Integer) s[4]); break;
                case OPEN:
                    ItemStack h = held(c);
                    if (h != null) throw new IllegalStateException("an empty hand opens the table");
                    open(c);
                    tableOpen = true;
                    break;
                default: throw new IllegalStateException();
            }
        }
        if (c.i == TICKS - 1) dump(c);
    }
}
