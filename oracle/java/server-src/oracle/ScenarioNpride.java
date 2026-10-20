package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npride" (NP4, item / vehicle / rider arms): mobs that ride a horse or a pig, in one run. The overworld, the night
 * (15000), difficulty normal, a stone stage: ten sealed pens in a row east of the first player (7 x 7 inside, 17 high, a roof), each
 * started at its own tick (10 + 4 k): a vehicle, a rider, {@code rider.startRiding(vehicle)} (the mount, as a spawner's or a chunk's
 * {@code Riding} compound makes it; no vanilla play mounts a mob on a horse or a pig).
 * <ul>
 * <li>0, 1: a wild horse with a cow / a zombie on its back: {@code HorseBondWithPlayerGoal} bucks the rider off ({@code rider.startRiding(null)},
 * not a player: the temper is not rolled), the horse angry (sound, entity event 6);</li>
 * <li>2, 3, 4: a tame saddled horse with a zombie / a cow / a skeleton: the horse is steered by the mob's own inputs
 * ({@code moveEntityWithHeading} reads the rider's yaw, pitch, sideways and forward speed);</li>
 * <li>5, 6, 9: the same horse with a zombie / a cow / a chicken, 13 blocks up: the fall damage of the horse is the rider's too
 * ({@code rider.takeDamage(FALL, n)}; the chicken dies of it);</li>
 * <li>7: a pig with a cow on its back; 8: a pig with a zombie, 13 blocks up (the rider takes the pig's fall:
 * {@code Entity.takeFallDamage}); the pig's {@code PlayerControlGoal} never starts for a rider that is no player.</li>
 * </ul>
 * Records (replayed by the test's {@code stage/npride.rs}): {@code nprmob i:tick i:kind d:x d:y d:z f:yaw i:flags} (a mob made by its entity
 * id and added, not initialized; flags 1: {@code setTame(true)}, 2: {@code setSaddled(true)}, both before it is added), {@code nprmount
 * i:tick i:riderNid i:vehicleNid} ({@code rider.startRiding(vehicle)}), and the stage's {@code fill}, {@code put}, {@code wdiff}, {@code wtime}.
 * 330 ticks.
 */
final class ScenarioNpride extends CmdBase {
    static final int PENS = 10;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    MobEntity mob(Ctx c, int kind, double x, double y, double z, float yaw, int flags) {
        MobEntity m = (MobEntity) Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        if (kind == 100) {
            HorseBaseEntity h = (HorseBaseEntity) m;
            if ((flags & 1) != 0) h.setTame(true);
            if ((flags & 2) != 0) h.setSaddled(true);
        }
        c.world.addEntity(m);
        c.lines.add("nprmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(yaw) + " i:" + flags);
        return m;
    }

    /** A vehicle and its rider in pen {@code pen}, {@code up} blocks above the floor. */
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void ride(Ctx c, int pen, int vehicle, int vflags, int rider, int up) throws Exception {
        double x = px + 3 + 9 * pen + 4.5, z = pz + 0.5;
        float yaw = 45.0F * pen;
        Entity v = mob(c, vehicle, x, py + up, z, yaw, vflags);
        if (vehicle == 100) D167.hashes(c, hashed);
        Entity r = mob(c, rider, x, py + up, z, 0.0F, 0);
        r.startRiding(v);
        c.lines.add("nprmount i:" + c.i + " i:" + r.networkId + " i:" + v.networkId);
    }

    void before(Ctx c) throws Exception {
        start(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("wdiff i:1 i:2");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px + 3, py - 1, pz - 4, px + 3 + 9 * PENS, py + 17, pz + 4, 1);
            for (int k = 0; k < PENS; k++) {
                int ox = px + 3 + 9 * k;
                fill(c, ox + 1, py, pz - 3, ox + 7, py + 16, pz + 3, 0);
            }
            // bedrock under the player (the fake client never moves)
            put(c, px, py - 1, pz, 7, 0);
        }
        // (horse 100, pig 90, cow 92, zombie 54, skeleton 51, chicken 93; flags 3: tame and saddled)
        if (i == 10) ride(c, 0, 100, 0, 92, 0);
        if (i == 14) ride(c, 1, 100, 0, 54, 0);
        if (i == 18) ride(c, 2, 100, 3, 54, 0);
        if (i == 22) ride(c, 3, 100, 3, 92, 0);
        if (i == 26) ride(c, 4, 100, 3, 51, 0);
        if (i == 30) ride(c, 5, 100, 3, 54, 13);
        if (i == 34) ride(c, 6, 100, 3, 92, 13);
        if (i == 38) ride(c, 7, 90, 0, 92, 0);
        if (i == 46) ride(c, 8, 90, 0, 54, 13);
        if (i == 50) ride(c, 9, 100, 3, 93, 13);
    }
}
