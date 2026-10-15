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
 * Variant "anvil2" (D228): the anvil with many pairs of stacks. Each row puts two stacks in the first hotbar slots, opens
 * the anvil, shift-clicks both in, optionally types a name, shift-clicks the result out and closes: enchanted books on
 * every kind of item (allowed and not allowed ones, incompatible enchantments, books on books), and renames to an item's
 * own default name (English), to its custom name, to the name of another item, to a blank name.
 */
final class ScenarioAnvil2 extends Scenario {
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

    ScenarioAnvil2() {
        // enchanted books on items
        row(new ItemStack(257, 1, 0), book(32, 3), null);
        row(new ItemStack(276, 1, 0), book(16, 5), null);
        row(new ItemStack(311, 1, 0), book(0, 4), null);
        row(new ItemStack(261, 1, 0), book(48, 3), null);
        row(new ItemStack(267, 1, 0), book(17, 2), null);
        row(new ItemStack(267, 1, 0), book(0, 2), null);
        row(book(16, 3), book(16, 3), null);
        row(new ItemStack(258, 1, 0), book(16, 2), null);
        row(new ItemStack(269, 1, 0), book(34, 2), null);
        row(new ItemStack(298, 1, 0), book(7, 1, 5, 2), null);
        row(new ItemStack(280, 1, 0), book(34, 2), null);
        row(new ItemStack(359, 1, 0), book(32, 2), null);
        row(new ItemStack(313, 1, 0), book(2, 4), null);
        row(ench(278, 0, 33, 1), book(35, 3), null);
        row(new ItemStack(276, 1, 0), book(16, 2, 21, 3), null);
        row(new ItemStack(267, 1, 100), book(16, 1, 34, 1), "Slayer");
        row(book(34, 1), new ItemStack(267, 1, 0), null);
        row(new ItemStack(403, 1, 0), book(34, 1), null);
        row(new ItemStack(276, 1, 0), new ItemStack(403, 1, 0), null);
        row(ench(276, 0, 16, 4), book(16, 4), null);
        row(ench(276, 0, 16, 5), book(16, 5), null);
        row(ench(276, 0, 17, 2), book(16, 3), null);
        // renames
        row(new ItemStack(267, 1, 0), null, "Iron Sword");
        row(new ItemStack(280, 3, 0), null, "Stick");
        row(new ItemStack(3, 5, 0), null, "Dirt");
        row(new ItemStack(35, 2, 3), null, "Light Blue Wool");
        row(new ItemStack(35, 2, 3), null, "Wool");
        row(new ItemStack(276, 1, 0), null, "Iron Sword");
        row(named(new ItemStack(267, 1, 0), "Excalibur"), null, "Excalibur");
        row(named(new ItemStack(267, 1, 0), "Excalibur"), null, "Iron Sword");
        row(named(new ItemStack(267, 1, 0), "Excalibur"), null, "");
        row(named(new ItemStack(267, 1, 0), "Excalibur"), null, "   ");
        row(new ItemStack(267, 1, 0), null, "  ");
        row(new ItemStack(5, 1, 1), null, "Spruce Wood Planks");
        row(new ItemStack(5, 1, 1), null, "Oak Wood Planks");
        row(new ItemStack(262, 1, 0), null, "Arrow");
        row(new ItemStack(264, 2, 0), null, "Diamond");
        row(ench(276, 0, 16, 2), null, "Diamond Sword");
        row(book(16, 2), null, "Enchanted Book");
        row(new ItemStack(403, 1, 0), null, "Enchanted Book");
        row(new ItemStack(386, 1, 0), null, "Book and Quill");
        row(new ItemStack(2, 1, 0), null, "Grass Block");
        row(new ItemStack(1, 1, 0), null, "Stone");
        row(new ItemStack(1, 1, 0), null, "stone");
        row(new ItemStack(373, 1, 0), null, "Water Bottle");
        row(new ItemStack(397, 1, 3), null, "Head");
        row(new ItemStack(383, 1, 90), null, "Spawn Pig");
        row(new ItemStack(383, 1, 50), null, "Spawn Creeper");
        row(new ItemStack(383, 1, 57), null, "Spawn Zombie Pigman");
        row(new ItemStack(383, 1, 65), null, "Spawn Bat");
        row(new ItemStack(383, 1, 95), null, "Spawn Wolf");
        row(new ItemStack(383, 1, 9), null, "Spawn Painting");
        row(new ItemStack(383, 1, 17), null, "Spawn entity.ThrownExpBottle.name");
        row(new ItemStack(383, 1, 42), null, "Spawn entity.MinecartRideable.name");
        row(new ItemStack(373, 1, 8195), null, "Potion of Fire Resistance");
        row(new ItemStack(373, 1, 8193), null, "Potion of Regeneration");
        row(new ItemStack(373, 1, 16386), null, "Splash Potion of Swiftness");
        row(new ItemStack(373, 1, 16), null, "Awkward Potion");
        row(new ItemStack(373, 1, 8197), null, "Potion of Healing");
        row(new ItemStack(383, 1, 0), null, "Spawn");
        row(skull("Notch"), null, "Notch's Head");
        row(skull("Notch"), null, "Head");
        row(new ItemStack(397, 1, 4), null, "Creeper Head");
        row(writtenBook("Foo"), null, "Foo");
        row(writtenBook("Foo"), null, "Written Book");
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
                if (r[2] != null) PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", ((String) r[2]).getBytes()));
                break;
            case 10: click(c, 2, 0, 1); break;
            case 12: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
            default: break;
        }
    }
}
