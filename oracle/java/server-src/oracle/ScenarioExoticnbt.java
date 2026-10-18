package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtList;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "exoticnbt" (S1 of the coverage gaps): entities written with save data the game itself never writes (an NBT editor
 * could): a falling block with {@code TileEntityData} (sand: ignored on landing) and with {@code TileID} 0 (becomes sand), minecarts with a
 * custom display block (a valid one, one that does not exist, a furnace cart's default metadata), pigs with knockback resistance
 * attributes (base above 1, modifiers of operation 1 and 2), with 14 and 30 modifiers (the written order of a {@code HashSet}
 * that has grown past 12 and past 24), and a pig with active effects whose ids do not exist (dump only: ticking one is a
 * NullPointerException in the original). The probe takes an entity's full save data, changes it, makes the entity from it
 * ({@code Entities.create(nbt)}) and records {@code exent i:tick i:idx i:add x:input x:saved-again}; entities marked {@code add}
 * enter the world (the pigs with kick resistance are hit by the player). A second player joins at 40.
 */
final class ScenarioExoticnbt extends Scenario {
    static final int TICKS = 90;
    int px, py, pz, idx;
    int pigA = -1, pigB = -1;

    static NbtList dlist(double... v) {
        NbtList l = new NbtList();
        for (double d : v) l.addElement(new NbtDouble(null, d));
        return l;
    }

    static byte[] bytes(NbtCompound n) throws Exception {
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        return bo.toByteArray();
    }

    /** An attribute modifier compound. */
    static NbtCompound mod(String name, double amount, int op, long most, long least) {
        NbtCompound m = new NbtCompound();
        m.putString("Name", name);
        m.putDouble("Amount", amount);
        m.putInt("Operation", op);
        m.putLong("UUIDMost", most);
        m.putLong("UUIDLeast", least);
        return m;
    }

    /** Replaces the attribute {@code name} of the saved entity: base and the modifiers. */
    static void attr(NbtCompound nb, String name, double base, NbtCompound... mods) {
        NbtList list = nb.getList("Attributes");
        for (int k = 0; k < list.size(); k++) {
            NbtCompound a = (NbtCompound) list.get(k);
            if (!a.getString("Name").equals(name)) continue;
            a.putDouble("Base", base);
            if (mods.length > 0) {
                NbtList ml = new NbtList();
                for (NbtCompound m : mods) ml.addElement(m);
                a.put("Modifiers", ml);
            }
            return;
        }
        throw new IllegalStateException("no attribute " + name);
    }

    /** Makes the entity from the (changed) save data, records it, and adds it when asked. */
    int exent(Ctx c, NbtCompound nb, boolean add) throws Exception {
        nb.putLong("UUIDMost", 0L);
        nb.putLong("UUIDLeast", 0L);
        byte[] in = bytes(nb);
        Entity e = Entities.create(nb, c.world);
        if (e == null) throw new IllegalStateException("no entity from " + nb);
        NbtCompound back = new NbtCompound();
        if (!e.writeNbt(back)) throw new IllegalStateException("not saved");
        back.putLong("UUIDMost", 0L);
        back.putLong("UUIDLeast", 0L);
        int id = idx++;
        c.lines.add("exent i:" + c.i + " i:" + id + " i:" + (add ? 1 : 0) + " " + ServerProbe.hex(in) + " " + ServerProbe.hex(bytes(back)));
        if (add) c.world.addEntity(e);
        return e.networkId;
    }

    NbtCompound saved(Entity e) {
        NbtCompound nb = new NbtCompound();
        e.writeNbt(nb);
        return nb;
    }

    NbtCompound pig(Ctx c, double dx, double dz) {
        Entity e = Entities.create(90, c.world);
        e.setPositionAndAngles(px + dx, py, pz + dz, 0.0F, 0.0F);
        return saved(e);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 6, py, pz - 6, px + 10, py + 12, pz + 10, 0, 0);
            PotionUtil.fill(c, px - 6, py - 1, pz - 6, px + 10, py - 1, pz + 10, 1, 0);
        }
        if (i == 6) {
            // falling blocks: sand with block entity data lands (the data is ignored); TileID 0 becomes sand; a chest is only saved
            NbtCompound s = saved(new net.minecraft.entity.FallingBlockEntity(c.world, px + 4.5, py + 6.0, pz + 0.5, 12));
            NbtCompound data = new NbtCompound();
            data.putString("id", "Chest");
            data.putInt("x", px + 4);
            data.putInt("y", py);
            data.putInt("z", pz);
            s.putCompound("TileEntityData", data);
            s.putByte("Time", (byte) 5);
            exent(c, s, true);
            NbtCompound z = saved(new net.minecraft.entity.FallingBlockEntity(c.world, px + 6.5, py + 6.0, pz + 0.5, 13));
            z.putInt("TileID", 0);
            z.putByte("Tile", (byte) 0);
            z.putByte("Time", (byte) 5);
            exent(c, z, true);
            NbtCompound chest = saved(new net.minecraft.entity.FallingBlockEntity(c.world, px + 8.5, py + 6.0, pz + 0.5, 54));
            NbtCompound cd = new NbtCompound();
            cd.putString("id", "Chest");
            NbtList items = new NbtList();
            NbtCompound it = new NbtCompound();
            it.putByte("Slot", (byte) 3);
            it.putShort("id", (short) 276);
            it.putByte("Count", (byte) 1);
            it.putShort("Damage", (short) 5);
            items.addElement(it);
            cd.put("Items", items);
            chest.putCompound("TileEntityData", cd);
            exent(c, chest, false);
        }
        if (i == 8) {
            // minecarts: a custom glass block with data and offset; a block that does not exist; a furnace cart with only a block
            net.minecraft.entity.vehicle.RideableMinecartEntity r = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, px + 2.5, py + 0.5, pz + 3.5);
            NbtCompound a = saved(r);
            a.putBoolean("CustomDisplayTile", true);
            a.putInt("DisplayTile", 20);
            a.putInt("DisplayData", 3);
            a.putInt("DisplayOffset", 9);
            exent(c, a, true);
            net.minecraft.entity.vehicle.ChestMinecartEntity ch = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, px + 5.5, py + 0.5, pz + 3.5);
            NbtCompound b = saved(ch);
            b.putBoolean("CustomDisplayTile", true);
            b.putInt("DisplayTile", 5000);
            b.putInt("DisplayData", 7);
            b.putInt("DisplayOffset", -4);
            exent(c, b, true);
            net.minecraft.entity.vehicle.FurnaceMinecartEntity fu = new net.minecraft.entity.vehicle.FurnaceMinecartEntity(c.world, px + 8.5, py + 0.5, pz + 3.5);
            NbtCompound d = saved(fu);
            d.putBoolean("CustomDisplayTile", true);
            d.putInt("DisplayTile", 41);
            d.putInt("DisplayData", 0);
            d.putInt("DisplayOffset", 6);
            exent(c, d, true);
            NbtCompound plain = saved(new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, px - 2.5, py + 0.5, pz + 3.5));
            plain.putBoolean("CustomDisplayTile", false);
            plain.putInt("DisplayTile", 20);
            exent(c, plain, false);
        }
        if (i == 10) {
            // a pig whose knockback resistance is 0.4 (+) then 50 % more, then 25 % less: 0.45; one with a base of 5 (clamped to 1)
            NbtCompound a = pig(c, 1.5, 0.5);
            attr(a, "generic.knockbackResistance", 0.0,
                    mod("a", 0.4, 0, 1L, 1L), mod("b", 0.5, 1, 2L, 2L), mod("c", -0.25, 2, 3L, 3L));
            pigA = exent(c, a, true);
            NbtCompound b = pig(c, 1.5, -1.5);
            attr(b, "generic.knockbackResistance", 5.0);
            pigB = exent(c, b, true);
        }
        if (i == 12) {
            // 14 modifiers on the speed (a table of 16, grown to 32 at the 13th), 30 on the follow range (to 64 at the 25th)
            NbtCompound s = pig(c, -2.5, 0.5);
            NbtCompound[] m = new NbtCompound[14];
            for (int k = 0; k < m.length; k++) m[k] = mod("s" + k, 0.01 * (k + 1), k % 3, 0x1234567L * (k + 3), 0x9abcdefL * (k * 7 + 1));
            attr(s, "generic.movementSpeed", 0.25, m);
            exent(c, s, true);
            NbtCompound f = pig(c, -2.5, -1.5);
            NbtCompound[] n = new NbtCompound[30];
            for (int k = 0; k < n.length; k++) n[k] = mod("f" + k, 0.5 * (k + 1), k % 3, 0x7654321L * (k + 5), 0xfedcbaL * (k * 13 + 2));
            attr(f, "generic.followRange", 16.0, n);
            exent(c, f, false);
            // exactly 12 and exactly 24 modifiers: the tables do not grow yet
            for (int cnt = 12; cnt <= 24; cnt += 12) {
                NbtCompound q = pig(c, 4.5, -3.5 - cnt / 12);
                NbtCompound[] qm = new NbtCompound[cnt];
                for (int k = 0; k < cnt; k++) qm[k] = mod("q" + k, 0.01 * (k + 1), k % 3, 0x2468ace1L * (k + 11), 0x13579bdfL * (k * 5 + 3));
                attr(q, "generic.followRange", 16.0, qm);
                exent(c, q, false);
            }
            // three modifiers with one id: each replaces the one before
            NbtCompound dup = pig(c, 8.5, -1.5);
            attr(dup, "generic.followRange", 16.0, mod("d1", 1.0, 0, 5L, 5L), mod("d2", 2.0, 1, 5L, 5L), mod("d3", 3.0, 2, 5L, 5L));
            exent(c, dup, false);
            // effects whose types do not exist
            NbtCompound e = pig(c, 6.5, 0.5);
            NbtList fx = new NbtList();
            int[] ids = {5, 24, 31, 17};
            for (int k = 0; k < ids.length; k++) {
                NbtCompound ef = new NbtCompound();
                ef.putByte("Id", (byte) ids[k]);
                ef.putByte("Amplifier", (byte) k);
                ef.putInt("Duration", 1000 + k);
                ef.putBoolean("Ambient", k == 2);
                fx.addElement(ef);
            }
            e.put("ActiveEffects", fx);
            exent(c, e, false);
        }
        // the player hits the pigs with the resistance (the knockback draws a Random value each)
        if (i == 20 || i == 26 || i == 32) {
            if (pigA >= 0) interact(c, pigA, 1);
        }
        if (i == 22 || i == 28 || i == 34) {
            if (pigB >= 0) interact(c, pigB, 1);
        }
    }
}
