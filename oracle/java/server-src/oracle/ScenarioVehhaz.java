package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "vehhaz" (D218): vehicles with mob riders hit by lightning, and explosions that break boats and minecarts. A flat stone
 * stage (x -12..+22, z -12..+12 around the player), difficulty normal (2), night (15000).
 * <ul>
 * <li>20: four vehicles with a rider each (a zombie in a minecart at (+8.5, -8.5), a creeper in a minecart at (+8.5, 0.5), a pig in a
 * boat at (-8.5, -8.5), a zombie in a boat at (-8.5, +8.5)): {@code vrider i:tick d:x d:y d:z i:vehicle i:mob}, the vehicle added, then
 * the mob, then {@code mob.startRiding(vehicle)}; a bolt on each at 24, 30, 36 and 44 (the vehicle breaks, the rider is struck as
 * well);</li>
 * <li>60: a cluster around a primed TNT at (+12.5, +0.5, +4.5) with fuse 1: an empty boat 2 blocks west, an empty minecart 3 south,
 * a boat with a pig 3 east, a chest minecart 3.5 north and a minecart with a zombie rider 6.4 away: the explosion breaks the ones near
 * enough (the damage of the others is only added);</li>
 * <li>100: the same with a TNT lit by the player (the explosion's source is the player), at (+12.5, +0.5, -4.5): a boat and a minecart
 * with a zombie.</li>
 * </ul>
 * The records are {@code hdiff}, {@code wtime}, {@code wfill}, {@code wbolt i:tick d:x d:y d:z}, {@code vrider}, {@code ctnt i:tick
 * d:x d:y d:z i:fuse i:lit}. {@code Item.random} is pinned. 160 ticks.
 */
final class ScenarioVehhaz extends Scenario {
    int px, py, pz;
    final java.util.List<Entity> vehicles = new java.util.ArrayList<Entity>();

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:0 i:2");
    }

    /** A vehicle (0 boat, 1 minecart, 2 chest minecart) with a rider of the entity kind (-1: none). */
    void rider(Ctx c, double x, double y, double z, int vehicle, int mobKind) {
        Entity v;
        if (vehicle == 0) v = new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z);
        else if (vehicle == 1) v = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z);
        else v = new net.minecraft.entity.vehicle.ChestMinecartEntity(c.world, x, y, z);
        c.world.addEntity(v);
        vehicles.add(v);
        if (mobKind >= 0) {
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(mobKind, c.world);
            m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            c.world.addEntity(m);
            m.startRiding(v);
        }
        c.lines.add("vrider i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " i:" + vehicle + " i:" + mobKind);
    }

    void bolt(Ctx c, int k) {
        Entity v = vehicles.get(k);
        c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, v.x, v.y, v.z));
        c.lines.add("wbolt i:" + c.i + " d:" + d(v.x) + " d:" + d(v.y) + " d:" + d(v.z));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 218);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py, pz - 12, px + 22, py + 8, pz + 12, 0);
            fill(c, px - 12, py - 1, pz - 12, px + 22, py - 1, pz + 12, 1);
        }
        if (i == 20) {
            rider(c, px + 8.5, py, pz - 8.5, 1, 54);
            rider(c, px + 8.5, py, pz + 0.5, 1, 50);
            rider(c, px - 8.5, py, pz - 8.5, 0, 90);
            rider(c, px - 8.5, py, pz + 8.5, 0, 54);
        }
        if (i == 24) bolt(c, 0);
        if (i == 30) bolt(c, 1);
        if (i == 36) bolt(c, 2);
        if (i == 44) bolt(c, 3);
        if (i == 60) {
            double cx = px + 12.5, cz = pz + 4.5;
            rider(c, cx - 2.0, py, cz, 0, -1);
            rider(c, cx, py, cz + 3.0, 1, -1);
            rider(c, cx + 3.0, py, cz, 0, 90);
            rider(c, cx, py, cz - 3.5, 2, -1);
            rider(c, cx + 5.0, py, cz + 4.0, 1, 54);
            D197.tnt(c, cx, py + 0.5, cz, 1);
        }
        if (i == 100) {
            double cx = px + 12.5, cz = pz - 4.5;
            rider(c, cx - 2.0, py, cz, 0, -1);
            rider(c, cx + 2.5, py, cz, 1, 54);
            D197.tnt(c, cx, py + 0.5, cz, 1, true);
        }
        if (i % 20 == 5 && i > 20) PotionUtil.setHealth(c, 20.0F);
    }
}
