package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "fireblast": a ghast's fireball inside a blast with a living source ({@code ProjectileEntity.takeDamage(explosion
 * source)}: the fireball takes the look vector of {@code Explosion.getSource()}, a tenth of it as its acceleration, and becomes
 * that entity's). At night (time of day 15000 at 1) a glass floor (x -12..+62, z -20..+45 around the player, clear air above:
 * a fireball's explosion lights fires from its own unseeded Random, so no opaque block below) is set at 2. Four groups stand on
 * it far from the player; each has a shooterless large fireball (acceleration along +x, nothing else) put two blocks in front of
 * the blast's source along the source's look vector at 20, and a pig and a zombie on that line past the blast's reach:
 * A (44 east, 9 north): a creeper (yaw 40) explodes (power 3, {@code world.explode(creeper, ..)}) at 24.
 * B (20 east, 9 north): a primed TNT (fuse 20) lit by the player (his look vector).
 * C (20 east, 15 south): a primed TNT with no igniter: the fireball is only marked damaged and pushed.
 * D (44 east, 15 south): a primed TNT lit by a skeleton (yaw 90) standing seven blocks aside.
 * The deflected fireballs hit the pig and the zombie with their new shooter. The static {@code Item.random} is pinned (seed 185).
 * 100 ticks, no second player.
 */
final class ScenarioFireblast extends Scenario {
    int px, py, pz;
    int mobs = 0;
    MobEntity[] made = new MobEntity[16];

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

    /** Adds the mob (yaw in whole degrees) and returns its ordinal (the order of the {@code cmob} lines). */
    int mob(Ctx c, int kind, double x, double y, double z, int yaw) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, (float) yaw, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + yaw);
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

    /** A ghast's large fireball with no shooter (by hand: the server's jar has no such constructor), accelerating along (ax, ay, az). */
    void fireball(Ctx c, double x, double y, double z, double ax, double ay, double az) {
        FireballEntity b = new FireballEntity(c.world);
        b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
        b.setPosition(x, y, z);
        double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
        b.accelerationX = ax / len * 0.1;
        b.accelerationY = ay / len * 0.1;
        b.accelerationZ = az / len * 0.1;
        b.velocityX = 0.0;
        c.world.addEntity(b);
        c.lines.add("cproj i:" + c.i + " i:0 i:0 d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az) + " d:" + hex(0.0));
    }

    /** The pig and the zombie on the line from (cx, cz) along the yaw, at the two distances. */
    void targets(Ctx c, double cx, double cz, double yaw, double near, double far) {
        double lx = -Math.sin(yaw * Math.PI / 180.0), lz = Math.cos(yaw * Math.PI / 180.0);
        mob(c, 90, cx + lx * near, py, cz + lz * near, 0);
        mob(c, 54, cx + lx * far, py, cz + lz * far, 0);
    }

    void ball(Ctx c, double cx, double cz, double yaw) {
        double lx = -Math.sin(yaw * Math.PI / 180.0), lz = Math.cos(yaw * Math.PI / 180.0);
        fireball(c, cx + lx * 2.0, py + 0.8, cz + lz * 2.0, 1.0, 0.0, 0.0);
    }

    int creeper = -1, skeleton = -1;
    double pyaw;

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
            pyaw = c.p.yaw;
            fill(c, px - 12, py - 8, pz - 20, px + 62, py - 1, pz + 45, 20);
            fill(c, px - 12, py, pz - 20, px + 62, py + 24, pz + 45, 0);
            // obsidian walls all around (a deflected fireball that flew on would explode on the terrain outside and light fires from its
            // unseeded Random: no cell of an obsidian wall is destroyed, so no fire)
            fill(c, px - 13, py - 8, pz - 21, px - 13, py + 24, pz + 46, 49);
            fill(c, px + 63, py - 8, pz - 21, px + 63, py + 24, pz + 46, 49);
            fill(c, px - 12, py - 8, pz - 21, px + 62, py + 24, pz - 21, 49);
            fill(c, px - 12, py - 8, pz + 46, px + 62, py + 24, pz + 46, 49);
        }
        if (c.i == 4) {
            // A: the creeper, the pig and the zombie along its look (yaw 40)
            creeper = mob(c, 50, px + 44.5, py, pz - 8.5, 40);
            targets(c, px + 44.5, pz - 8.5, 40.0, 8.0, 12.0);
            // B: the player's look
            targets(c, px + 20.5, pz - 8.5, pyaw, 9.0, 13.0);
            // C: no igniter (along +z like B)
            targets(c, px + 20.5, pz + 15.5, 0.0, 9.0, 13.0);
            // D: the skeleton (yaw 90: it looks along -x) beside the TNT
            skeleton = mob(c, 51, px + 44.5, py, pz + 22.5, 90);
            targets(c, px + 44.5, pz + 15.5, 90.0, 9.0, 13.0);
        }
        if (c.i == 5) {
            tnt(c, px + 20.5, py + 0.5, pz - 8.5, 1, 0);
            tnt(c, px + 20.5, py + 0.5, pz + 15.5, 0, 0);
            tnt(c, px + 44.5, py + 0.5, pz + 15.5, 2, skeleton);
        }
        if (c.i == 20) {
            ball(c, px + 44.5, pz - 8.5, 40.0);
            ball(c, px + 20.5, pz - 8.5, pyaw);
            ball(c, px + 20.5, pz + 15.5, 0.0);
            ball(c, px + 44.5, pz + 15.5, 90.0);
        }
        if (c.i == 24) {
            c.world.explode(made[creeper], px + 44.5, py + 0.5, pz - 8.5, 3.0F, false, true);
            c.lines.add("cexplode i:" + c.i + " i:" + creeper + " d:" + hex(px + 44.5) + " d:" + hex(py + 0.5) + " d:" + hex(pz - 8.5));
        }
    }
}
