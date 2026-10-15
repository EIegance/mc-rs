package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "throwmobs" (D220): snowballs and eggs hitting what the earlier throw tests never hit. A flat stone stage at night (15000),
 * difficulty normal (2): 18 walled cells (5 x 5 outside, open at the top, 3 high, a hole of 1 x 1 inside - 3 x 3 for the spider and the
 * slime -, so that the throwables hit; two rows at z -8 and +8, x pitch 5 from +3, nine a row) with an enderman, a zombie, a skeleton, a creeper, a spider, a zombie pigman, a villager, a slime, a silverfish, a witch, a
 * wolf, an ocelot, a snow golem, a blaze, a second enderman, a bat, a minecart and a boat. At 20 a snowball falls from 6 blocks above
 * into each cell, at 45 an egg, at 70 a snowball again; none has a thrower (a dispenser's): {@code DamageSource.thrown(entity, null)}
 * has no attacker (an enderman teleports instead of taking it; a blaze takes 3 from a snowball). On the corridor east of the player
 * (clear of the cells) two endermen stand at +7 and +12 (level with it), a minecart at (+8, +4) and a boat at (+8, -4): the player
 * selects the snowballs at 59, looks at the first enderman and throws one at 62; at 80 an egg goes at the second enderman
 * ({@code ProjectileDamageSource} with a player as the attacker: the enderman's {@code attackedByPlayer} is cleared by the projectile);
 * at 100 a snowball at the minecart, at 110 one at the boat ({@code takeDamage(thrown, 0)} with a player as the attacker: the swing).
 * {@code Item.random} is pinned. 130 ticks.
 * The records are {@code hdiff}, {@code wtime}, {@code wfill}, {@code give}, {@code bmmob i:tick i:kind d:x d:y d:z f:yaw} (kind 1000:
 * a minecart, 1001: a boat) and {@code bmthrow i:tick d:x d:y d:z d:dx d:dy d:dz f:force f:scale i:item}.
 */
final class ScenarioThrowmobs extends Scenario {
    static final int[] KINDS = {58, 54, 51, 50, 52, 57, 120, 55, 60, 66, 95, 98, 97, 61, 58, 65, 1000, 1001};
    int px, py, pz;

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

    int cellX(int k) {
        return px + 3 + 5 * (k % 9);
    }

    static int radius(int kind) {
        return kind == 52 || kind == 55 ? 1 : 0;
    }

    int cellZ(int k) {
        return k < 9 ? pz - 8 : pz + 8;
    }

    void mob(Ctx c, int kind, double x, double y, double z) {
        Entity m;
        // (a vehicle made at the floor's height sinks into it: made 0.4 above)
        if (kind == 1000) m = new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y + 0.4, z);
        else if (kind == 1001) m = new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y + 0.4, z);
        else {
            MobEntity e = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
            e.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
            m = e;
        }
        c.world.addEntity(m);
        c.lines.add("bmmob i:" + c.i + " i:" + kind + " d:" + d(x) + " d:" + d(kind >= 1000 ? y + 0.4 : y) + " d:" + d(z) + " f:" + f(0.0F));
    }

    void wave(Ctx c, int item) {
        for (int k = 0; k < KINDS.length; k++) {
            double x = cellX(k) + 0.5, y = py + 6.0, z = cellZ(k) + 0.5;
            net.minecraft.entity.projectile.ThrownEntity t = item == 332
                    ? new net.minecraft.entity.projectile.SnowballEntity(c.world, x, y, z)
                    : new net.minecraft.entity.projectile.EggEntity(c.world, x, y, z);
            t.dispense(0.0, -1.0, 0.0, 1.5F, 1.0F);
            c.world.addEntity(t);
            c.lines.add("bmthrow i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " d:" + d(0.0) + " d:" + d(-1.0) + " d:" + d(0.0) + " f:" + f(1.5F) + " f:" + f(1.0F) + " i:" + item);
        }
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    /** The client looks at the point (dx, dz) from the player, at the height h above the feet. */
    void aim(Ctx c, double dx, double dz, double h) throws Exception {
        double dist = Math.sqrt(dx * dx + dz * dz);
        float yaw = (float) Math.toDegrees(Math.atan2(-dx, dz));
        // (the throwable moves 1.5 a tick and falls by 0.03 more each tick: aimed higher by what it falls on the way)
        double n = dist / 1.5;
        double drop = 0.03 * n * (n + 1.0) / 2.0;
        float pitch = (float) Math.toDegrees(Math.atan2(1.62 - h - drop, dist));
        look(c, yaw, pitch);
    }

    void give(Ctx c, int slot, int id, int count) {
        c.p.inventory.items[slot] = new net.minecraft.item.ItemStack(id, count, 0);
        c.lines.add("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:0 i:0");
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getData().setTimeOfDay(15000L);
            c.lines.add("wtime i:1 l:15000");
            PotionUtil.pinItemRandom(c, 221);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 3, py, pz - 14, px + 52, py + 10, pz + 14, 0);
            fill(c, px - 3, py - 1, pz - 14, px + 52, py - 1, pz + 14, 1);
            for (int k = 0; k < KINDS.length; k++) {
                int cx = cellX(k), cz = cellZ(k);
                fill(c, cx - 2, py, cz - 2, cx + 2, py + 3, cz + 2, 1);
                int r = radius(KINDS[k]);
                fill(c, cx - r, py, cz - r, cx + r, py + 3, cz + r, 0);
            }
            give(c, 0, 332, 16);
            give(c, 1, 344, 16);
        }
        if (i == 5) {
            for (int k = 0; k < KINDS.length; k++) mob(c, KINDS[k], cellX(k) + 0.5, py, cellZ(k) + 0.5);
            mob(c, 58, c.p.x + 7.0, py, c.p.z);
            mob(c, 58, c.p.x + 12.0, py, c.p.z);
            mob(c, 1000, c.p.x + 8.0, py, c.p.z + 4.0);
            mob(c, 1001, c.p.x + 8.0, py, c.p.z - 4.0);
        }
        if (i == 20 || i == 70) wave(c, 332);
        if (i == 45) wave(c, 344);
        if (i == 59 || i == 98) selectSlot(c, 0);
        if (i == 78) selectSlot(c, 1);
        if (i == 60) aim(c, 7.0, 0.0, 1.0);
        if (i == 79) aim(c, 12.0, 0.0, 1.0);
        if (i == 99) aim(c, 8.0, 4.0, 0.3);
        if (i == 109) aim(c, 8.0, -4.0, 0.3);
        if (i == 62 || i == 100 || i == 110) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 332, 1, 0, 0.0F, 0.0F, 0.0F));
        if (i == 80) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 344, 1, 0, 0.0F, 0.0F, 0.0F));
    }
}
