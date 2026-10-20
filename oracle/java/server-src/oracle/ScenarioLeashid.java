package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.nbt.NbtCompound;
import net.minecraft.nbt.NbtDouble;
import net.minecraft.nbt.NbtList;

/**
 * Variant "leashid" (COV3b, a leash whose holder is found by UUID): three mobs made from edited NBT ({@code Entities.create(nbt, world)}):
 * a pig with a fixed UUID, a cow 6 blocks from it saved as leashed ({@code Leashed}, {@code Leash} with the pig's UUID: the holder is
 * looked up among the living entities within 10 blocks at the cow's first tick, and the leash pulls the cow along as the pig wanders)
 * and a sheep leashed to a UUID nobody has (no holder is found: the leash is dropped as an item). Each is recorded as
 * {@code leashnbt i:tick i:kind <NbtIo bytes>} (kind: the entity id of the temporary mob whose NBT was edited). 90 ticks.
 */
final class ScenarioLeashid extends CartBase {
    NbtCompound mob(Ctx c, int kind, double x, double y, double z, long most, long least) {
        Entity t = Entities.create(kind, c.world);
        NbtCompound n = new NbtCompound();
        t.writeNbt(n);
        n.putLong("UUIDMost", most);
        n.putLong("UUIDLeast", least);
        NbtList pos = new NbtList("Pos");
        pos.addElement(new NbtDouble("", x));
        pos.addElement(new NbtDouble("", y));
        pos.addElement(new NbtDouble("", z));
        n.put("Pos", pos);
        return n;
    }

    void add(Ctx c, int kind, NbtCompound n) throws Exception {
        Entity e = Entities.create(n, c.world);
        c.world.addEntity(e);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("leashnbt i:" + c.i + " i:" + kind + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void leashed(NbtCompound n, long most, long least) {
        n.putBoolean("Leashed", true);
        NbtCompound l = new NbtCompound("Leash");
        l.putLong("UUIDMost", most);
        l.putLong("UUIDLeast", least);
        n.put("Leash", l);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) stage(c);
        if (c.i == 3) {
            add(c, 90, mob(c, 90, px + 3.5, py, pz + 3.5, 11L, 22L));
            NbtCompound cow = mob(c, 92, px + 9.5, py, pz + 3.5, 33L, 44L);
            leashed(cow, 11L, 22L);
            add(c, 92, cow);
            NbtCompound sheep = mob(c, 91, px - 5.5, py, pz + 3.5, 55L, 66L);
            leashed(sheep, 7L, 7L);
            add(c, 91, sheep);
        }
    }
}
