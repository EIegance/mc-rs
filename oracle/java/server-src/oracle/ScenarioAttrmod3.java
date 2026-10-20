package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "attrmod3" (T10c: two things {@link ScenarioAttrmod2} found). The overworld, a stone stage, a second player (joined at 40)
 * watching, six pigs with stacks in their equipment slots (set before their first tick, recorded as {@code a2eq}), and the
 * autosave at tick 900 ({@code MinecraftServer.tick}: the players, then the chunks).
 *
 * <p>1. A modifier {@code HashSet} (one per operation, {@code modifiersByOperation}) keeps its table size when elements leave. X and Y
 * are two UUIDs in one bucket of a 16-table and in two of a 32-table (X above Y); a stack with 13 modifiers makes the set grow to 32:
 * <ul>
 * <li>pig A (movementSpeed): 13 operation-0 modifiers at 20, then a stack with X, Y (operation 0) at 30: the packet lists Y, X;</li>
 * <li>pig B (maxHealth): the same;</li>
 * <li>pig C (movementSpeed): 13 operation-0 modifiers, then X, Y with operation 1: that set never held more than two, so X, Y.</li>
 * </ul>
 *
 * <p>2. {@code LivingEntity.writeCustomNbt} (a chunk's save, the players' autosave) takes the modifiers of every stack in
 * {@code getEquipment()} off the attributes and puts them on again, each a {@code markDirty}: the next tick sends the maximum health /
 * movement speed of an entity whose equipment has modifiers on them, the modifiers in the new order (the stacks in slot order):
 * <ul>
 * <li>pig D: boots with Y at 20, the held item with X at 40: the packet lists Y, X; after the autosave X, Y;</li>
 * <li>pig E: a held stack with a maxHealth modifier only: after the autosave a maxHealth packet and no movementSpeed one;</li>
 * <li>pig F: boots with knockbackResistance and attackDamage modifiers (neither tracked; a followRange one would change the pig's path search, which the port's equipment sync does not carry over to the navigation: open): no packet at all;</li>
 * <li>player 1: a helmet with Y at 55, boots with X at 65: the speed packet lists Y, X; after the autosave (the armour is the player's
 * {@code getEquipment()}, boots first) X, Y.</li>
 * </ul>
 * The per-tick entity hash is off (it zeroes the UUIDs in the live stacks' tags). A chunk unload saves the same way, but removes the
 * entities before the tracker looks at them: nothing to record.
 */
final class ScenarioAttrmod3 extends Scenario {
    int px, py, pz;
    int[] pig = new int[6];

    static final long[] X = ScenarioAttrmod2.C12[0];
    static final long[] Y = ScenarioAttrmod2.C12[1];

    static NbtCompound m(String attr, String name, double amount, int op, long[] id) {
        return ScenarioAttrmod2.mod(attr, name, amount, op, id[0], id[1]);
    }

    /** 13 modifiers of one attribute (operation 0): the twelve of C12 (X and Y among them) and a thirteenth. */
    static ItemStack thirteen(int item, String attr) {
        NbtCompound[] mods = new NbtCompound[13];
        for (int k = 0; k < 12; k++) mods[k] = m(attr, "thirteen " + k, 0.01 * (k + 1), 0, ScenarioAttrmod2.C12[k]);
        mods[12] = ScenarioAttrmod2.mod(attr, "thirteen 12", 0.13, 0, 0x6C6C0021L, 0x7D7D0021L);
        return ScenarioAttrmod2.tagged(item, 0, mods);
    }

    /** {@code givenbt i:tick i:slot <NBT hex>}: the stack in a hotbar slot. */
    void give(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(ScenarioAttrmod2.bytes(t)));
    }

    /** {@code a2eq i:tick i:networkId i:slot <NBT hex>}: the stack set in an equipment slot of a mob. */
    void equip(Ctx c, int pigIndex, int slot, ItemStack s) throws Exception {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) entity(c, pig[pigIndex]);
        m.setEquipment(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("a2eq i:" + c.i + " i:" + m.networkId + " i:" + slot + " " + ServerProbe.hex(ScenarioAttrmod2.bytes(t)));
    }

    @Override
    boolean enbt() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 8, py - 1, pz - 8, px + 8, py - 1, pz + 8, 1, 0);
            PotionUtil.fill(c, px - 8, py, pz - 8, px + 8, py + 4, pz + 8, 0, 0);
        }
        if (i == 5) {
            give(c, 4, ScenarioAttrmod2.tagged(298, 0, m("generic.movementSpeed", "helmet Y", 0.01, 0, Y)));
            give(c, 5, ScenarioAttrmod2.tagged(301, 0, m("generic.movementSpeed", "boots X", 0.02, 0, X)));
        }
        if (i == 20) {
            for (int k = 0; k < 6; k++) pig[k] = D157.place(c, 90, px + 3.5, py, pz - 3.75 + 1.5 * k, 90.0F).networkId;
            equip(c, 0, 0, thirteen(267, "generic.movementSpeed"));
            equip(c, 1, 0, thirteen(267, "generic.maxHealth"));
            equip(c, 2, 0, thirteen(267, "generic.movementSpeed"));
            equip(c, 3, 1, ScenarioAttrmod2.tagged(301, 0, m("generic.movementSpeed", "boots Y", 0.01, 0, Y)));
            equip(c, 4, 0, ScenarioAttrmod2.tagged(267, 0, ScenarioAttrmod2.mod("generic.maxHealth", "held health", 2.0, 0, 0x6C6C0031L, 0x7D7D0031L)));
            equip(c, 5, 1, ScenarioAttrmod2.tagged(301, 0,
                    ScenarioAttrmod2.mod("generic.knockbackResistance", "kb", 0.25, 0, 0x6C6C0041L, 0x7D7D0041L),
                    ScenarioAttrmod2.mod("generic.attackDamage", "damage", 1.0, 0, 0x6C6C0043L, 0x7D7D0043L)));
        }
        if (i == 30) {
            equip(c, 0, 0, ScenarioAttrmod2.tagged(267, 0, m("generic.movementSpeed", "X", 0.05, 0, X), m("generic.movementSpeed", "Y", 0.07, 0, Y)));
            equip(c, 1, 0, ScenarioAttrmod2.tagged(267, 0, m("generic.maxHealth", "X", 1.0, 0, X), m("generic.maxHealth", "Y", 2.0, 0, Y)));
            equip(c, 2, 0, ScenarioAttrmod2.tagged(267, 0, m("generic.movementSpeed", "X", 0.5, 1, X), m("generic.movementSpeed", "Y", 0.25, 1, Y)));
        }
        if (i == 40) equip(c, 3, 0, ScenarioAttrmod2.tagged(267, 0, m("generic.movementSpeed", "held X", 0.05, 0, X)));
        // the helmet, then the boots, worn by a right-click
        if (i == 50) selectSlot(c, 4);
        if (i == 55) PotionUtil.use(c, 298, 1, 0);
        if (i == 60) selectSlot(c, 5);
        if (i == 65) PotionUtil.use(c, 301, 1, 0);
    }
}
