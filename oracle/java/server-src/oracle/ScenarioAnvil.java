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
 * Variant "anvil" (D164): anvils. Anvil items placed on the floor (they turn to face the player; one very damaged),
 * the menu of the anvil set by the probe: an iron sword renamed (too few levels at first), a damaged iron sword repaired
 * with ingots (two used up, the rest dropped on closing), two damaged diamond swords combined with an enchantment from
 * one, an enchanted book put on a sword, a sword with a high prior-work penalty (too expensive), the renaming of single
 * sticks until the anvil wears out and breaks (the menu closes by itself); then, from 300, an anvil set in the air above a
 * zombie that stands in a shaft (it falls onto the zombie: damage by the fall distance, the anvil's landing), a
 * second one onto the first, and one onto the player standing at the edge of the neighbouring block. Gives are recorded as {@code give}, with item tags as {@code givenbt i:tick i:slot x:nbt}, levels
 * as {@code xplevels i:tick i:n}, blocks as {@code wfill}, mobs as {@code mobat}; a second player (joined at 40) watches.
 */
final class ScenarioAnvil extends Scenario {
    static final int OPEN = 1, CLICK = 2, CLOSE = 3, SET = 4, NAME = 5, XP = 6, NBT = 7, USE = 8, FILL = 9, LOOK = 10, ZOMBIE = 11, SELECT = 12, EDGE = 13;
    /** The first hotbar slot of a 3 + 36 slot menu. */
    static final int H = 30;

    int px, py, pz;
    int menuId = 0;
    final List<Object[]> script = new ArrayList<Object[]>();

    void add(int tick, int op, Object... a) {
        Object[] o = new Object[a.length + 2];
        o[0] = tick;
        o[1] = op;
        System.arraycopy(a, 0, o, 2, a.length);
        script.add(o);
    }

    static ItemStack enchanted(int id, int damage, int... ench) {
        ItemStack s = new ItemStack(id, 1, damage);
        for (int k = 0; k < ench.length; k += 2) s.addEnchantment(Enchantment.BY_ID[ench[k]], ench[k + 1]);
        return s;
    }

    static ItemStack book(int... ench) {
        ItemStack s = new ItemStack(403, 1, 0);
        for (int k = 0; k < ench.length; k += 2) Item.ENCHANTED_BOOK.addEnchantment(s, new net.minecraft.enchantment.EnchantmentEntry(ench[k], ench[k + 1]));
        return s;
    }

    ScenarioAnvil() {
        // the hotbar: an iron sword, a damaged iron sword, ingots, two damaged diamond swords (one enchanted), a book
        add(4, SET, 0, 267, 1, 0);
        add(4, SET, 1, 267, 1, 100);
        add(4, SET, 2, 265, 6, 0);
        add(4, NBT, 3, enchanted(276, 600));
        add(4, NBT, 4, enchanted(276, 900, 16, 2));
        add(4, NBT, 5, book(34, 3, 16, 3));
        add(4, SET, 7, 145, 3, 0);
        add(4, SET, 8, 145, 1, 2);
        add(4, SET, 6, 280, 40, 0);
        // anvils placed on the floor, two blocks to the right: facing the player, then turned
        add(5, SELECT, 7);
        add(6, USE, 2, 0);
        add(8, LOOK, 90.0F, 0.0F);
        add(9, USE, 3, 0);
        add(10, SELECT, 8);
        add(11, LOOK, 200.0F, 10.0F);
        add(12, USE, 4, 0);
        add(14, LOOK, 0.0F, 0.0F);
        add(15, SELECT, 0);
        // the menu of the anvil set by the probe (three blocks ahead): a rename with too few levels, then with enough
        add(18, XP, 5);
        add(20, OPEN, 0);
        add(24, CLICK, H, 0, 1);
        add(26, NAME, "Excalibur");
        add(28, CLICK, 2, 0, 1);
        add(30, XP, 40);
        add(32, CLICK, 2, 0, 1);
        add(36, CLOSE);
        // a repair with ingots
        add(40, OPEN, 0);
        add(44, CLICK, H + 1, 0, 1);
        add(46, CLICK, H + 2, 0, 1);
        add(48, CLICK, 2, 0, 1);
        add(52, CLOSE);
        // two damaged diamond swords combined (the enchantment of one carries over), the result put on the cursor and down
        add(56, OPEN, 0);
        add(60, CLICK, H + 3, 0, 1);
        add(62, CLICK, H + 4, 0, 1);
        add(64, CLICK, 2, 0, 0);
        add(66, CLICK, H + 5, 0, 0);
        add(70, CLOSE);
        // the book on the combined sword, with a new name
        add(74, OPEN, 0);
        add(78, CLICK, H + 3, 0, 1);
        add(80, CLICK, H + 5, 0, 1);
        add(82, NAME, "Blade");
        add(84, CLICK, 2, 0, 1);
        add(88, CLOSE);
        // a sword that carries a high prior-work penalty and two enchantments, with another enchanted sword: too expensive
        add(92, NBT, 0, withCost(enchanted(276, 0, 16, 5, 20, 2), 36));
        add(92, NBT, 1, enchanted(276, 0, 19, 2, 21, 3));
        add(94, OPEN, 0);
        add(98, CLICK, H, 0, 1);
        add(100, CLICK, H + 1, 0, 1);
        add(104, CLICK, 2, 0, 1);
        add(108, CLOSE);
        // the same in creative mode would work; here the renaming of sticks (cost 5 each) wears the anvil out
        add(112, XP, 300);
        add(114, OPEN, 0);
        add(116, NAME, "Rod");
        for (int k = 0; k < 24; k++) {
            int t = 120 + 6 * k;
            add(t, SET, 6, 280, 40, 0);
            add(t + 1, CLICK, H + 6, 0, 1);
            add(t + 3, CLICK, 2, 0, 1);
        }
        add(280, CLOSE);
        // the shaft: a zombie under an anvil set in the air (the anvil falls, lands on the zombie; then a second one)
        add(300, FILL, 0);
        add(302, ZOMBIE);
        add(310, FILL, 1);
        add(340, FILL, 2);
        // the player steps to the edge of its block and an anvil falls on the next one: it only overlaps the player's box
        add(380, EDGE);
        add(384, FILL, 3);
    }

    static ItemStack withCost(ItemStack s, int cost) {
        s.setRepairCost(cost);
        return s;
    }

    void open(Ctx c, int dx) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + dx, py, pz + 3, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 1.0F, 0.5F));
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

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        PotionUtil.fill(c, x0, y0, z0, x1, y1, z1, id, meta);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 4, py, pz - 2, px + 7, py + 10, pz + 7, 0, 0);
            fill(c, px - 4, py - 1, pz - 2, px + 7, py - 1, pz + 7, 1, 0);
            // the anvil of the menu, three blocks ahead (facing 3 along z)
            fill(c, px, py, pz + 3, px, py, pz + 3, 145, 3);
        }
        if (c.i < 2) return;
        for (Object[] s : script) {
            if ((Integer) s[0] != c.i) continue;
            switch ((Integer) s[1]) {
                case OPEN: open(c, (Integer) s[2]); break;
                case CLICK: click(c, (Integer) s[2], (Integer) s[3], (Integer) s[4]); break;
                case CLOSE: PlayerProbe.queue(c.conn, c.lines, c.i, new CloseInventoryMenuPacket(menuId)); break;
                case SET:
                    if ((Integer) s[3] < 0) PotionUtil.clear(c, (Integer) s[2]);
                    else PotionUtil.give(c, (Integer) s[2], (Integer) s[3], (Integer) s[4], (Integer) s[5]);
                    break;
                case NBT: nbt(c, (Integer) s[2], (ItemStack) s[3]); break;
                case NAME: {
                    byte[] data = ((String) s[2]).getBytes();
                    PlayerProbe.queue(c.conn, c.lines, c.i, new CustomPayloadPacket("MC|ItemName", data));
                    break;
                }
                case XP:
                    c.p.addXp((Integer) s[2]);
                    c.lines.add("xplevels i:" + c.i + " i:" + s[2]);
                    break;
                case SELECT: selectSlot(c, (Integer) s[2]); break;
                case LOOK: ScenarioBow.look(c, (Float) s[2], (Float) s[3]); break;
                case USE: {
                    ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
                    // the floor block at (px + dx, py - 1, pz + 1), its top face
                    PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + (Integer) s[2], py - 1, pz + 1, 1, held.id, held.size, held.getMetadata(), 0.5F, 1.0F, 0.5F));
                    break;
                }
                case FILL: {
                    int k = (Integer) s[2];
                    int zx = px + 5, zz = pz + 4;
                    if (k == 0) {
                        // a shaft one block wide with walls, a roof, and the first anvil under the roof
                        fill(c, zx - 1, py, zz - 1, zx + 1, py + 9, zz + 1, 1, 0);
                        fill(c, zx, py, zz, zx, py + 8, zz, 0, 0);
                    } else if (k == 3) {
                        fill(c, px + 1, py + 8, pz, px + 1, py + 8, pz, 145, 0);
                    } else if (k == 1) {
                        fill(c, zx, py + 7, zz, zx, py + 7, zz, 145, 3);
                    } else {
                        fill(c, zx, py + 7, zz, zx, py + 7, zz, 145, 4);
                    }
                    break;
                }
                case EDGE:
                    PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(px + 0.95, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
                    break;
                case ZOMBIE: D157.place(c, 54, px + 5 + 0.5, py, pz + 4 + 0.5, 0.0F); break;
                default: throw new IllegalStateException();
            }
        }
    }
}
