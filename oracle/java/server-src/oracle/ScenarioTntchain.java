package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "tntchain": who an explosion is credited to ({@code Explosion.getSource()}). At night (time of day 15000 at 1) a stone floor
 * (x -12..+62, z -20..+45 around the player, clear air above) is set at 2 and four groups stand on it far from the player. Each has
 * a zombie, a pig, a cow and a sheep around a stack of three TNT blocks:
 * A (20 east, 9 north): a primed TNT lit by the player (fuse 20) blows up the stack; the chained TNTs inherit the player.
 * B (20 east, 10 south): the same, lit by a skeleton (a burning arrow's igniter is a mob: it used to crash the port).
 * C (44 east, 9 north): a skeleton-lit primed TNT beside a zombie and a pig, no chain.
 * D (44 east, 10 south): at 8 the probe lets a creeper explode (power 3) beside the stack; the chained TNTs have the creeper as igniter.
 * Mobs killed by a credited blast give XP and player-kill drops, get the knockback and the revenge target of their attacker.
 * The static {@code Item.random} is pinned (seed 185). 100 ticks, no second player.
 */
final class ScenarioTntchain extends Scenario {
    int px, py, pz;
    int mobs = 0;
    MobEntity[] made = new MobEntity[32];

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    boolean secondPlayer() {
        return false;
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    void block(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wblock i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:0");
    }

    /** Adds the mob and returns its ordinal (the order of the {@code cmob} lines). */
    int mob(Ctx c, int kind, double x, double y, double z) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
        made[mobs] = m;
        return mobs++;
    }

    /** A primed TNT (fuse 20) with its igniter: mode 0 none, 1 the player, 2 the mob of that ordinal. */
    void tnt(Ctx c, double x, double y, double z, int mode, int ord) {
        net.minecraft.entity.living.LivingEntity ig = mode == 1 ? c.p : mode == 2 ? made[ord] : null;
        net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, ig);
        t.fuseTimer = 20;
        c.world.addEntity(t);
        c.lines.add("ctnt i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + mode + " i:" + ord);
    }

    void stack(Ctx c, int cx, int cz) {
        block(c, cx + 3, py, cz, 46);
        block(c, cx + 3, py + 1, cz, 46);
        block(c, cx + 4, py, cz, 46);
    }

    void crowd(Ctx c, double cx, double cz) {
        mob(c, 54, cx + 6, py, cz);
        mob(c, 90, cx + 4, py, cz + 3);
        mob(c, 92, cx + 4, py, cz - 3);
        mob(c, 91, cx + 1, py, cz + 4);
    }

    int sk1 = -1, sk2 = -1, creeper = -1;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(15000L);
            PotionUtil.pinItemRandom(c, 185);
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py - 8, pz - 20, px + 62, py - 1, pz + 45, 1);
            fill(c, px - 12, py, pz - 20, px + 62, py + 24, pz + 45, 0);
        }
        if (c.i == 3) {
            stack(c, px + 20, pz - 9);
            stack(c, px + 20, pz + 10);
            stack(c, px + 44, pz + 10);
        }
        if (c.i == 4) {
            crowd(c, px + 20.5, pz - 8.5);
            crowd(c, px + 20.5, pz + 10.5);
            sk1 = mob(c, 51, px + 20.5, py, pz + 16.5);
            mob(c, 54, px + 46.5, py, pz - 8.5);
            mob(c, 90, px + 44.5, py, pz - 5.5);
            sk2 = mob(c, 51, px + 44.5, py, pz - 14.5);
            crowd(c, px + 44.5, pz + 10.5);
            creeper = mob(c, 50, px + 44.5, py, pz + 6.5);
        }
        if (c.i == 5) {
            tnt(c, px + 20.5, py + 0.5, pz - 8.5, 1, 0);
            tnt(c, px + 20.5, py + 0.5, pz + 10.5, 2, sk1);
            tnt(c, px + 44.5, py + 0.5, pz - 8.5, 2, sk2);
        }
        if (c.i == 8) {
            c.world.explode(made[creeper], px + 44.5, py + 0.5, pz + 10.5, 3.0F, false, true);
            c.lines.add("cexplode i:" + c.i + " i:" + creeper + " d:" + hex(px + 44.5) + " d:" + hex(py + 0.5) + " d:" + hex(pz + 10.5));
        }
    }
}
