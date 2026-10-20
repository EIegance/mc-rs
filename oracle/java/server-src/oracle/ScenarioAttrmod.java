package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.network.packet.PlayerHandActionPacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "attrmod" (NP5b, the item {@code AttributeModifiers} tag): stacks whose tag replaces the item's default attribute
 * modifiers ({@code ItemStack.getAttributeModifiers}), held, worn, swapped and dropped by the player, and a zombie that holds one.
 * The overworld at night, a stone stage (air above it), a second player (joined at 40) watching. The stacks, by hotbar slot
 * (given at 5, the NBT recorded as {@code givenbt}):
 * <ul>
 * <li>0: an iron sword with attackDamage operation 0 (+2) and movementSpeed operation 1 (+0.5): the default +6 is gone.</li>
 * <li>1: a diamond sword without a tag: the default +7 (operation 0).</li>
 * <li>2: a stone sword whose list is empty: no attack modifier at all.</li>
 * <li>3: an iron sword with attackDamage operations 1 and 2, the display name "Max Health" (operation 0, +4: the maximum
 * health), an unknown attribute ("generic.foo": nothing), and an attackDamage modifier with a zero UUID (not put).</li>
 * <li>4: a leather helmet with generic.maxHealth (+4) and generic.knockbackResistance (+0.5).</li>
 * <li>5: an iron chestplate with generic.maxHealth (operation 2, x1.5), movementSpeed (+0.1) and generic.followRange (not a
 * player's attribute: nothing).</li>
 * </ul>
 * Then: slot 0 held (5-19 by the swap rule), 1 at 20, 2 at 30, 3 at 42 and 3 dropped at 74, the helmet and chestplate worn by a
 * right-click in the air at 52 and 62, 0 held again at 80. A zombie at 90 holds an iron sword with attackDamage (+1.5), a
 * movementSpeed of operation 2 (x1.2) and maxHealth (+2) ({@code amobnbt}); the player hits it with 0 at 100 and 103 and with 2
 * at 112. The static {@code Item.random} is pinned at tick 1.
 */
final class ScenarioAttrmod extends Scenario {
    int px, py, pz;
    int zombie = -1;

    static NbtCompound mod(String attr, String name, double amount, int op, long most, long least) {
        NbtCompound m = new NbtCompound();
        m.putString("AttributeName", attr);
        m.putString("Name", name);
        m.putDouble("Amount", amount);
        m.putInt("Operation", op);
        m.putLong("UUIDMost", most);
        m.putLong("UUIDLeast", least);
        return m;
    }

    /** A stack of {@code id} whose tag has the modifiers {@code mods} (an empty list when given none). */
    static ItemStack tagged(int id, int meta, NbtCompound... mods) {
        ItemStack s = new ItemStack(id, 1, meta);
        NbtCompound tag = new NbtCompound();
        NbtList list = new NbtList();
        for (NbtCompound m : mods) list.addElement(m);
        tag.put("AttributeModifiers", list);
        s.setNbt(tag);
        return s;
    }

    /** UUID halves for the modifier number k (never zero). */
    static long u(int k) {
        return 0x5A5A0000L + k;
    }

    static long v(int k) {
        return 0x7B7B0000L + k;
    }

    /** The stack in a hotbar slot, recorded as {@code givenbt i:tick i:slot <NBT hex>} (the stack is the server's state). */
    void give(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void stacks(Ctx c) throws Exception {
        give(c, 0, tagged(267, 0,
                mod("generic.attackDamage", "probe damage", 2.0, 0, u(1), v(1)),
                mod("generic.movementSpeed", "probe speed", 0.5, 1, u(2), v(2))));
        give(c, 1, new ItemStack(276, 1, 0));
        give(c, 2, tagged(272, 0));
        give(c, 3, tagged(267, 0,
                mod("generic.attackDamage", "probe op1", 0.5, 1, u(4), v(4)),
                mod("generic.attackDamage", "probe op2", 0.25, 2, u(5), v(5)),
                mod("Max Health", "probe display name", 4.0, 0, u(6), v(6)),
                mod("generic.foo", "probe unknown", 1.0, 0, u(7), v(7)),
                mod("generic.attackDamage", "probe zero uuid", 9.0, 0, 0L, 0L)));
        give(c, 4, tagged(298, 0,
                mod("generic.maxHealth", "probe helmet", 4.0, 0, u(8), v(8)),
                mod("generic.knockbackResistance", "probe kb", 0.5, 0, u(9), v(9))));
        give(c, 5, tagged(307, 0,
                mod("generic.maxHealth", "probe chest", 0.5, 2, u(10), v(10)),
                mod("generic.movementSpeed", "probe chest speed", 0.1, 0, u(11), v(11)),
                mod("generic.followRange", "probe follow", 5.0, 0, u(12), v(12))));
    }

    /**
     * Off: the per-tick entity NBT hash writes each entity's NBT, and {@code EntityNbtProbe.zeroUuids} zeroes the UUIDs in place,
     * which reaches the live stacks' tags (the dropped stack's modifiers lose their UUIDs in the golden: a probe effect, not the
     * original's). The save data at the end is compared with the UUIDs zeroed, as the probe does.
     */
    @Override
    boolean enbt() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            PotionUtil.pinItemRandom(c, 5105);
            c.world.getData().setTimeOfDay(15000L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 8, py - 1, pz - 8, px + 8, py - 1, pz + 8, 1, 0);
            PotionUtil.fill(c, px - 8, py, pz - 8, px + 8, py + 4, pz + 8, 0, 0);
        }
        if (i == 5) stacks(c);
        if (i == 10) selectSlot(c, 0);
        if (i == 20) selectSlot(c, 1);
        if (i == 30) selectSlot(c, 2);
        if (i == 42) selectSlot(c, 3);
        if (i == 50) selectSlot(c, 4);
        if (i == 52) PotionUtil.use(c, 298, 1, 0);
        if (i == 60) selectSlot(c, 5);
        if (i == 62) PotionUtil.use(c, 307, 1, 0);
        if (i == 70) selectSlot(c, 3);
        if (i == 74) {
            // the client's drop of the held stack (action 4: one; 3 would be the whole stack)
            PlayerHandActionPacket drop = new PlayerHandActionPacket();
            drop.action = 4;
            drop.x = 0;
            drop.y = 0;
            drop.z = 0;
            drop.face = 0;
            PlayerProbe.queue(c.conn, c.lines, c.i, drop);
        }
        if (i == 80) selectSlot(c, 0);
        if (i == 90) {
            net.minecraft.entity.living.mob.MobEntity m = D157.place(c, 54, px + 3.5, py, pz + 0.5, 180.0F);
            ItemStack s = tagged(267, 0,
                    mod("generic.attackDamage", "zombie damage", 1.5, 0, u(13), v(13)),
                    mod("generic.movementSpeed", "zombie speed", 0.2, 2, u(14), v(14)),
                    mod("generic.maxHealth", "zombie health", 2.0, 0, u(15), v(15)));
            m.setEquipment(0, s);
            zombie = m.networkId;
            NbtCompound t = new NbtCompound();
            s.writeNbt(t);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            NbtIo.write(t, new java.io.DataOutputStream(bo));
            c.lines.add("amobnbt i:" + c.i + " i:" + zombie + " " + ServerProbe.hex(bo.toByteArray()));
        }
        if (i == 100 || i == 103) interact(c, zombie, 1);
        if (i == 110) selectSlot(c, 2);
        if (i == 112) interact(c, zombie, 1);
        if (i == 130) selectSlot(c, 0);
    }
}
