package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtIo;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "attrmod2" (T10a, the survivors of the NP5b mutation run: what {@link ScenarioAttrmod} does not tell apart). The overworld at
 * night, a stone stage, a second player (joined at 40) watching, a pig 2.5 blocks east. Hotbar stacks (given at 5, the NBT recorded
 * as {@code givenbt}), each selected in turn (10, 25, 45, 70):
 * <ul>
 * <li>0: a wooden sword with 12 maxHealth modifiers (operation 0), two of them (the first two) in one bucket of a 16-table and in
 * different buckets of a 32-table: the item's {@code HashMultimap} keeps the values in a {@code HashSet} that grows at the 13th, so the
 * twelve are still in a 16-table and the two come in the put order;</li>
 * <li>1: 14 maxHealth modifiers, two of them in one bucket of a 32-table (and in two of a 48-table, the first above the second): the
 * table has doubled once;</li>
 * <li>2: an iron sword whose list holds the same UUID under two attributes (maxHealth, movementSpeed), another movementSpeed modifier
 * (another UUID, the same attribute), the first UUID again under movementSpeed with another amount (not put again), and an attackDamage
 * modifier of operation 0 and one of operation 1: the player hits the pig with it at 50, 53, 56 (the damage tells the attack modifiers apart);</li>
 * <li>3: a maxHealth modifier with no {@code Operation} (operation 0) and a movementSpeed one with no {@code Amount} (0.0): the packet shows them.</li>
 * </ul>
 * At 100 a zombie holds an iron sword (attackDamage, movementSpeed, maxHealth) and an iron helmet (maxHealth, knockbackResistance), set
 * before its first tick ({@code a2eq i:tick i:networkId i:slot x:stack}); at 130 its save data ({@code a2save i:tick i:networkId x:nbt})
 * is recorded: the attributes lack the modifiers of the equipment it holds ({@code LivingEntity.writeCustomNbt} takes them off and puts
 * them back). The per-tick entity hash is off: it zeroes the UUIDs in the live stacks' tags. (A modifier set that has held 13 keeps its
 * 32-table when it is down to a few: the later stacks put at most one modifier on the maxHealth, which the port's order, by the current
 * size, would get wrong.)
 */
final class ScenarioAttrmod2 extends Scenario {
    int px, py, pz;
    int pig = -1, zombie = -1;

    /** 12 UUIDs: the first two share a bucket of a 16-table (the first one's bit 4 set), the others have a bucket of their own. */
    static final long[][] C12 = {
        {-4959479170494263828L, 8125632086620913793L},
        {-8748301281512856498L, -2530919740621126636L},
        {-3408895425326657824L, 5957680920890239782L},
        {-7030876760529293864L, 657410901704462139L},
        {-4130081447375551771L, -4249366646411364605L},
        {8415348333096125504L, -8212952949352145273L},
        {2113249966192369709L, 6211220928550068949L},
        {8748861106000184017L, 1354178338168335496L},
        {7492570728665657103L, 3650282237404423738L},
        {7140605692409461331L, 139824604570447552L},
        {-1657013766254088177L, -5119742417536027444L},
        {3192818007747135575L, -763709253178495011L},
    };

    /** 14 UUIDs: the first two share a bucket of a 32-table (the first one's bit 5 set), the others have a bucket of their own. */
    static final long[][] C14 = {
        {3872401296947780669L, -5718676480384894407L},
        {7087449131586877568L, -6431937778546921122L},
        {6027323135094908777L, 9150562983503439463L},
        {6582123818378906630L, 7815040625847046477L},
        {2625651133238329922L, 6600134553787275325L},
        {2044741971401758098L, -6989238830406156882L},
        {7691496623112358695L, 7718674133439860351L},
        {-8684881756780459030L, -7196862602563056790L},
        {-6801686612994326469L, -4416888263848773024L},
        {6552647330952377698L, -1380921316755239313L},
        {-6130077400619598775L, 1381035094799899112L},
        {-7276481582051380166L, -8910073389374572212L},
        {-1194461572518233638L, -5061484559912180834L},
        {-6016926704199859970L, -5935243592369550584L},
    };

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

    static ItemStack tagged(int id, int meta, NbtCompound... mods) {
        ItemStack s = new ItemStack(id, 1, meta);
        NbtCompound tag = new NbtCompound();
        NbtList list = new NbtList();
        for (NbtCompound m : mods) list.addElement(m);
        tag.put("AttributeModifiers", list);
        s.setNbt(tag);
        return s;
    }

    static ItemStack many(long[][] ids, String prefix) {
        NbtCompound[] mods = new NbtCompound[ids.length];
        for (int k = 0; k < ids.length; k++) mods[k] = mod("generic.maxHealth", prefix + k, 0.25 * (k + 1), 0, ids[k][0], ids[k][1]);
        return tagged(268, 0, mods);
    }

    static byte[] bytes(NbtCompound n) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        NbtIo.write(n, new java.io.DataOutputStream(bo));
        return bo.toByteArray();
    }

    /** The stack in a hotbar slot, recorded as {@code givenbt i:tick i:slot <NBT hex>}. */
    void give(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bytes(t)));
    }

    /** {@code a2eq i:tick i:networkId i:slot <NBT hex>}: the stack set in an equipment slot of a mob. */
    void equip(Ctx c, net.minecraft.entity.living.mob.MobEntity m, int slot, ItemStack s) throws Exception {
        m.setEquipment(slot, s);
        NbtCompound t = new NbtCompound();
        s.writeNbt(t);
        c.lines.add("a2eq i:" + c.i + " i:" + m.networkId + " i:" + slot + " " + ServerProbe.hex(bytes(t)));
    }

    void stacks(Ctx c) throws Exception {
        give(c, 0, many(C12, "twelve"));
        give(c, 1, many(C14, "fourteen"));
        give(c, 2, tagged(267, 0,
                mod("generic.maxHealth", "dup a", 2.0, 0, 0x6C6C0001L, 0x7D7D0001L),
                mod("generic.movementSpeed", "dup b", 0.05, 0, 0x6C6C0001L, 0x7D7D0001L),
                mod("generic.movementSpeed", "dup c", 0.03, 0, 0x6C6C0002L, 0x7D7D0002L),
                mod("generic.movementSpeed", "dup d", 0.5, 0, 0x6C6C0001L, 0x7D7D0001L),
                mod("generic.attackDamage", "dup e", 1.0, 0, 0x6C6C0003L, 0x7D7D0003L),
                mod("generic.attackDamage", "dup f", 2.0, 1, 0x6C6C0004L, 0x7D7D0004L)));
        // no Operation (read as 0) and no Amount (read as 0.0)
        NbtCompound noOp = mod("generic.maxHealth", "no operation", 3.0, 0, 0x6C6C0005L, 0x7D7D0005L);
        noOp.remove("Operation");
        NbtCompound noAmount = mod("generic.movementSpeed", "no amount", 0.0, 0, 0x6C6C0006L, 0x7D7D0006L);
        noAmount.remove("Amount");
        give(c, 3, tagged(267, 0, noOp, noAmount));
    }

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
        if (i == 20) pig = D157.place(c, 90, px + 2.5, py, pz + 0.5, 90.0F).networkId;
        if (i == 25) selectSlot(c, 1);
        if (i == 45) selectSlot(c, 2);
        if (i == 50 || i == 53 || i == 56) interact(c, pig, 1);
        if (i == 70) selectSlot(c, 3);
        if (i == 100) {
            net.minecraft.entity.living.mob.MobEntity m = D157.place(c, 54, px - 3.5, py, pz + 0.5, 90.0F);
            zombie = m.networkId;
            equip(c, m, 0, tagged(267, 0,
                    mod("generic.attackDamage", "zombie damage", 1.5, 0, 0x6C6C0011L, 0x7D7D0011L),
                    mod("generic.movementSpeed", "zombie speed", 0.2, 2, 0x6C6C0012L, 0x7D7D0012L),
                    mod("generic.maxHealth", "zombie health", 2.0, 0, 0x6C6C0013L, 0x7D7D0013L)));
            equip(c, m, 4, tagged(306, 0,
                    mod("generic.maxHealth", "helmet health", 4.0, 0, 0x6C6C0014L, 0x7D7D0014L),
                    mod("generic.knockbackResistance", "helmet kb", 0.5, 0, 0x6C6C0015L, 0x7D7D0015L)));
        }
        if (i == 130) {
            // the zombie's save data, as a chunk would write it (the entity UUID zeroed)
            Object e = entity(c, zombie);
            NbtCompound nb = new NbtCompound();
            ((net.minecraft.entity.Entity) e).writeNbt(nb);
            nb.putLong("UUIDMost", 0L);
            nb.putLong("UUIDLeast", 0L);
            c.lines.add("a2save i:" + i + " i:" + zombie + " " + ServerProbe.hex(bytes(nb)));
        }
    }
}
