package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "arrowveh" (D220): the player's arrows against boats and minecarts. A flat stone stage at night (15000), difficulty normal
 * (2), three rows of six vehicles (an empty minecart, an empty boat, a minecart with a zombie rider, a boat with a pig rider, a chest
 * minecart, an empty minecart; x pitch 4 from +3.5), row A at z -6, row B at +6, row C at +12. The player is creative from tick 3.
 * <ul>
 * <li>20: a creative player's arrow falls from 6 blocks above onto every vehicle of row A ({@code BoatEntity} / {@code
 * MinecartEntity.takeDamage} with a creative attacker: removed at once, no drop; the riders are put back on the broken vehicle);</li>
 * <li>60: the player becomes a survival player; 70 and 90: its arrows fall onto row B (30 damage each: the second breaks them, the
 * drops);</li>
 * <li>110 and 130: arrows with no shooter fall onto row C (the arrow is its own attacker, a non-player).</li>
 * </ul>
 * The records are {@code hdiff}, {@code wtime}, {@code wfill}, {@code gamemode}, {@code vrider i:tick d:x d:y d:z i:vehicle i:mob}
 * (vehicle 0 a boat, 1 a minecart, 2 a chest minecart) and {@code bmarrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:shooter}
 * (1: the player, 0: none). {@code Item.random} is pinned. 150 ticks.
 */
final class ScenarioArrowveh extends Scenario {
    int px, py, pz;
    static final int[] VEHICLES = {1, 0, 1, 0, 2, 1};
    static final int[] RIDERS = {-1, -1, 54, 90, -1, -1};

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:0 i:2");
    }

    void rider(Ctx c, double x, double y, double z, int vehicle, int mobKind) {
        Entity v;
        if (vehicle == 0) v = new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z);
        else if (vehicle == 1) v = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
        else v = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, x, y, z);
        c.world.addEntity(v);
        if (mobKind >= 0) {
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(mobKind, c.world);
            m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.world.addEntity(m);
            m.startRiding(v);
        }
        c.lines.add("vrider i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + vehicle + " i:" + mobKind);
    }

    double vx(int k) {
        return px + 3.5 + 4 * k;
    }

    void row(Ctx c, int dz, int shooter) {
        for (int k = 0; k < VEHICLES.length; k++) {
            double x = vx(k), y = py + 6.0, z = pz + dz + 0.5;
            net.minecraft.entity.projectile.ArrowEntity a = new net.minecraft.entity.projectile.ArrowEntity(c.world, x, y, z);
            a.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
            if (shooter == 1) a.shooter = c.p;
            c.world.addEntity(a);
            c.lines.add("bmarrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:" + shooter);
        }
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 222);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 14, px + 30, py + 10, pz + 14, 0);
            fill(c, px - 3, py - 1, pz - 14, px + 30, py - 1, pz + 14, 1);
        }
        if (i == 3) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:3 i:1");
        }
        if (i == 5) {
            for (int k = 0; k < VEHICLES.length; k++) {
                rider(c, vx(k), py, pz - 6 + 0.5, VEHICLES[k], RIDERS[k]);
                rider(c, vx(k), py, pz + 6 + 0.5, VEHICLES[k], RIDERS[k]);
                rider(c, vx(k), py, pz + 12 + 0.5, VEHICLES[k], RIDERS[k]);
            }
        }
        if (i == 20) row(c, -6, 1);
        if (i == 60) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(0));
            c.lines.add("gamemode i:60 i:0");
        }
        if (i == 70 || i == 90) row(c, 6, 1);
        if (i == 110 || i == 130) row(c, 12, 0);
    }
}
