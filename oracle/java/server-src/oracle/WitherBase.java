package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.living.mob.monster.boss.WitherEntity;

/**
 * The part the wither scenarios (witherbuild, witherfight; D223) share on top of {@link StageBase}. Records (replayed by the test's
 * {@code stage/wither.rs}): {@code wdiff i:tick i:difficulty}, {@code wmob i:tick i:kind d:x d:y d:z f:yaw} (a mob made by its entity
 * id and added, not initialized), {@code wsummon i:tick d:x d:y d:z f:yaw i:summoned} (a wither; summoned: {@code onSummoned()} too),
 * {@code wmove i:tick i:networkId d:x d:y d:z f:yaw} (`setPositionAndAngles`), {@code whealth i:tick i:networkId f:health}.
 */
abstract class WitherBase extends StageMode {
    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void difficulty(Ctx c, int level) {
        c.world.difficulty = level;
        c.lines.add("wdiff i:" + c.i + " i:" + level);
    }

    MobEntity mob(Ctx c, int kind, double x, double y, double z, float yaw) {
        MobEntity m = (MobEntity) Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(m);
        c.lines.add("wmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw));
        return m;
    }

    WitherEntity summon(Ctx c, double x, double y, double z, float yaw, boolean summoned) {
        WitherEntity w = new WitherEntity(c.world);
        w.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (summoned) w.onSummoned();
        c.world.addEntity(w);
        c.lines.add("wsummon i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + (summoned ? 1 : 0));
        return w;
    }

    void move(Ctx c, Entity e, double x, double y, double z, float yaw) {
        e.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.lines.add("wmove i:" + c.i + " i:" + e.networkId + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw));
    }

    void health(Ctx c, WitherEntity w, float hp) {
        w.setHealth(hp);
        c.lines.add("whealth i:" + c.i + " i:" + w.networkId + " f:" + f(hp));
    }

    /** A block set between ticks (flags 2), recorded as {@code putlate i:tick i:x i:y i:z i:id i:meta}. */
    void putLate(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    /** The saved NBT of an entity (what {@code Entity.writeNbt} gives, the UUIDs zeroed), recorded as {@code wnbt i:tick i:networkId x:<bytes>}
     * where {@code tick} is the tick after which the state is the one saved. */
    void nbt(Ctx c, Entity e, int tick) throws Exception {
        net.minecraft.nbt.NbtCompound n = new net.minecraft.nbt.NbtCompound();
        if (!e.writeNbt(n)) return;
        EntityNbtProbe.zeroUuids(n);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(n, new java.io.DataOutputStream(bo));
        c.lines.add("wnbt i:" + tick + " i:" + e.networkId + " " + ServerProbe.hex(bo.toByteArray()));
    }

    /** The nth wither of the world (alive or not), or null. */
    WitherEntity wither(Ctx c, int nth) {
        int k = 0;
        for (Object o : c.world.entities) {
            if (o instanceof WitherEntity && k++ == nth) return (WitherEntity) o;
        }
        return null;
    }

    /** The arena: air px-7..px+7 by py..py+9 by pz-3..pz+9, a stone floor, stone walls and ceiling round it. */
    void arena(Ctx c) {
        fill(c, px - 8, py - 1, pz - 4, px + 8, py + 10, pz + 10, 1);
        fill(c, px - 7, py, pz - 3, px + 7, py + 9, pz + 9, 0);
    }
}
