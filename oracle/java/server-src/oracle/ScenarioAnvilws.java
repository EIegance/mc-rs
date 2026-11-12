package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.enchantment.Enchantment;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.CloseInventoryMenuPacket;
import net.minecraft.network.packet.CustomPayloadPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "anvilws": renames to names of white space (and nearly). Each row puts two stacks in the first hotbar slots, opens
 * the anvil, shift-clicks both in, optionally types a name, shift-clicks the result out and closes: enchanted books on
 * every kind of item (allowed and not allowed ones, incompatible enchantments, books on books), and renames to an item's
 * own default name (English), to its custom name, to the name of another item, to a blank name.
 */
final class ScenarioAnvilws extends Scenario {
    static final int H = 30;
    int px, py, pz;
    int menuId = 0;
    final List<Object[]> rows = new ArrayList<Object[]>();

    static ItemStack book(int... ench) {
        return ScenarioAnvil.book(ench);
    }

    static ItemStack ench(int id, int damage, int... ench) {
        return ScenarioAnvil.enchanted(id, damage, ench);
    }

    static ItemStack named(ItemStack s, String name) {
        s.setName(name);
        return s;
    }

    static ItemStack skull(String owner) {
        ItemStack s = new ItemStack(397, 1, 3);
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        t.putString("SkullOwner", owner);
        s.nbt = t;
        return s;
    }

    static ItemStack writtenBook(String title) {
        return ScenarioBook.book(387, new String[]{"p"}, title, "me", false);
    }

    void row(ItemStack a, ItemStack b, String name) {
        rows.add(new Object[]{a, b, name});
    }

    ScenarioAnvilws() {
        // names made of one kind of white space: Character.isWhitespace is false for the no-break spaces and U+0085, true for the
        // rest; the control U+001F is stripped (stripInvalidChars) and leaves a blank name
        String[] names = {"\u00a0", "\u2007", "\u202f", "\u0085", "\u180e", "\u3000", "\u2003", "\u001f", " \u00a0 ", "\u00a0x"};
        for (String n : names) {
            row(new ItemStack(267, 1, 0), null, n);
            row(named(new ItemStack(267, 1, 0), "Excalibur"), null, n);
        }
    }

    void open(Ctx c) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px, py, pz + 3, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
        menuId = menuId % 100 + 1;
    }

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(menuId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        if (s == null) {
            c.lines.add("give i:" + c.i + " i:" + slot + " i:-1 i:0 i:0");
            return;
        }
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 2, px + 7, py + 10, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
            PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 145, 3);
        }
        if (c.i < 4) return;
        int k = (c.i - 4) / 16, t = (c.i - 4) % 16;
        if (k >= rows.size()) return;
        Object[] r = rows.get(k);
        switch (t) {
            case 0:
                PotionUtil.fill(c, px, py, pz + 3, px, py, pz + 3, 145, 3);
                c.p.addXp(40);
                c.lines.add("xplevels i:" + c.i + " i:40");
                nbt(c, 0, ((ItemStack) r[0]).copy());
                nbt(c, 1, r[1] == null ? null : ((ItemStack) r[1]).copy());
                break;
            case 1: open(c); break;
            case 4: click(c, H, 0, 1); break;
            case 6: if (r[1] != null) click(c, H + 1, 0, 1); break;
            case 8:
                if (r[2] != null) PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", ((String) r[2]).getBytes("UTF-8")));
                break;
            case 10: click(c, 2, 0, 1); break;
            case 12: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
            default: break;
        }
    }
}
