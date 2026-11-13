package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "carrotrod": the carrot on a stick, the one recipe made with {@code setCopyNbt()}: {@code ShapedRecipe.getResult(inventory)}
 * puts the tag of the LAST grid stack that has one (slot order) on the result. The grid is filled by the probe straight into the menu's
 * slots ({@code gridset i:tick i:slot x:stack}, {@code gridclear i:tick i:slot}), the result slot is clicked (a real packet):
 * a fishing rod with Unbreaking III, a name and a RepairCost; a renamed carrot with a plain rod; both tagged (the carrot's wins: it
 * is later in the grid); a rod with an empty tag; plain ones; the mirrored shape; click, shift-click, hotbar key and drop; the
 * player's own 2 x 2 grid and a crafting table. Same machinery as {@code craftspecial}.
 */
final class ScenarioCarrotrod extends Scenario {
    static final int TICKS = 140;
    static final int GRID = 1, GRIDCLEAR = 2, CLICK = 3, CLEARINV = 4, OPEN = 8;

    /** A stack to build when its tick comes (never share a stack object between runs). */
    static final class S {
        final int id, size, meta;
        int kind;

        S(int id, int size, int meta) {
            this.id = id;
            this.size = size;
            this.meta = meta;
        }

        ItemStack make() {
            ItemStack st = new ItemStack(id, size, meta);
            if (kind == 1) {
                // Unbreaking III, a name and a RepairCost
                NbtCompound tag = new NbtCompound();
                NbtList ench = new NbtList("ench");
                NbtCompound e = new NbtCompound();
                e.putShort("id", (short) 34);
                e.putShort("lvl", (short) 3);
                ench.addElement(e);
                tag.put("ench", ench);
                tag.putInt("RepairCost", 3);
                NbtCompound d = new NbtCompound("display");
                d.putString("Name", "x");
                tag.put("display", d);
                st.setNbt(tag);
            } else if (kind == 2) {
                // a renamed carrot
                st.setName("Named");
            } else if (kind == 3) {
                // an empty tag
                st.setNbt(new NbtCompound());
            } else if (kind == 4) {
                // another tag
                NbtCompound tag = new NbtCompound();
                tag.putInt("foo", 5);
                st.setNbt(tag);
            }
            return st;
        }
    }

    static S s(int id, int size, int meta, int kind) {
        S x = new S(id, size, meta);
        x.kind = kind;
        return x;
    }

    static S rod(int kind) {
        return s(346, 1, 0, kind);
    }

    static S carrot(int kind) {
        return s(391, 1, 0, kind);
    }

    int px, py, pz;
    int menuId = 0;
    int t = 12;
    int row = 0;
    boolean tableOpen;
    int confirmWindow = -1;
    short confirmId;
    final List<Object[]> script = new ArrayList<Object[]>();

    void add(int tick, int op, Object... a) {
        Object[] o = new Object[a.length + 2];
        o[0] = tick;
        o[1] = op;
        System.arraycopy(a, 0, o, 2, a.length);
        script.add(o);
    }

    /** One craft: the cells set (null: empty), the result clicked in {@code mode}, then the grid and the inventory cleared. */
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

    ScenarioCarrotrod() {
        // ---- the 2 x 2 grid of the player's own menu (window 0): rod at slot 1, carrot at slot 4 ----
        own(0, 0, rod(1), null, null, carrot(0));
        own(1, 0, rod(0), null, null, carrot(2));
        own(0, 0, rod(0), null, null, carrot(0));
        t++;
        // ---- a crafting table three blocks ahead (the 3 x 3 grid: rod, then carrot one row down and one column right) ----
        add(t, OPEN, 0);
        t += 4;
        table(0, 0, rod(1), null, null, null, carrot(0));
        table(0, 0, rod(0), null, null, null, carrot(2));
        table(1, 0, rod(1), null, null, null, carrot(2));
        table(2, 3, rod(3), null, null, null, carrot(0));
        table(0, 0, rod(1), null, null, null, carrot(3));
        table(0, 0, rod(4), null, null, null, carrot(1));
        table(0, 0, rod(0), null, null, null, carrot(0));
        table(4, 0, rod(1), null, null, null, carrot(0));
        // the mirrored shape (rod at the top right) and the shape one step lower
        table(0, 0, null, rod(1), null, carrot(0));
        table(0, 0, null, rod(0), null, carrot(2));
        table(0, 0, null, null, null, rod(1), null, null, null, carrot(4));
        table(1, 0, null, null, null, null, rod(4), null, null, null, carrot(2));
        // not a carrot on a stick: a rod and a stick, tagged
        table(0, 0, rod(1), null, null, null, s(280, 1, 0, 0));
        if (t >= TICKS - 5) throw new IllegalStateException("the script is too long: " + t);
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
        confirmWindow = window;
        confirmId = PlayerProbe.interaction;
    }

    void gridSet(Ctx c, int slot, S st) throws Exception {
        ItemStack s = st.make();
        NbtCompound n = new NbtCompound();
        s.writeNbt(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).setItem(s);
        c.lines.add("gridset i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 7, py + 10, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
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
                case OPEN:
                    ItemStack h = held(c);
                    if (h != null) throw new IllegalStateException("an empty hand opens the table");
                    open(c);
                    tableOpen = true;
                    break;
                default: throw new IllegalStateException();
            }
        }
    }
}
