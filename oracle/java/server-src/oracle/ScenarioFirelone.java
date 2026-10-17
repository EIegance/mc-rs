package oracle;

import net.minecraft.entity.projectile.FireballEntity;
import net.minecraft.entity.projectile.SmallFireballEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "firelone" (Q24): fireballs with no shooter ({@code DamageSource.fireball(fireball, null)} =
 * {@code ProjectileDamageSource("onFire", fireball, fireball)}: the fireball is its own attacker) hitting a player, a pig and each other.
 * A glass stage (eight layers thick: the blasts' fire needs a solid-rendering block under an air block, and its roll uses an unseeded
 * Random), difficulty normal, no second player, a pig 5 blocks south of the player. Every 20 ticks (health 20 before each shot):
 * 20 a large fireball at the player, 40 a large one at the pig, 60 a small one at the player, 80 a small one at the pig, 90 two large
 * fireballs flying at each other far away (one hits the other: {@code ProjectileEntity.takeDamage} with the fireball as the attacker),
 * 100 a dispenser's fire charge (a stocked dispenser four blocks north, a redstone block pulsed above it), 120 a large fireball at the
 * player whose health was set to 3 at 118: it dies, the death message names the fireball. 240 ticks.
 * Records: {@code hdiff}, {@code itemrandom}, {@code wfill} (7 ints), {@code cmob i:tick i:kind d:x d:y d:z i:networkId},
 * {@code cfire2 i:tick i:kind d:x d:y d:z d:ax d:ay d:az} (kind 0 large, 1 small), {@code dfill}/{@code dmeta}/{@code ditem}/{@code circpin}
 * (the dispenser, as in "dispense"), {@code health}.
 */
final class ScenarioFirelone extends Scenario {
    int px, py, pz;

    boolean secondPlayer() {
        return false;
    }

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void dfill(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("dfill i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    int mob(Ctx c, int kind, double x, double y, double z) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " i:" + m.networkId);
        return m.networkId;
    }

    /** A fireball with no shooter, {@code new X(world, x, y, z, ax, ay, az)}. */
    void fire(Ctx c, int kind, double x, double y, double z, double ax, double ay, double az) {
        net.minecraft.entity.Entity f;
        if (kind == 0) {
            // (the server's FireballEntity has no such constructor: ProjectileEntity(world, x, y, z, ax, ay, az) by hand; a large
            // fireball loses its shooter when its chunk is saved and loaded)
            FireballEntity b = new FireballEntity(c.world);
            b.setPositionAndAngles(x, y, z, b.yaw, b.pitch);
            b.setPosition(x, y, z);
            double len = MathHelper.sqrt(ax * ax + ay * ay + az * az);
            b.accelerationX = ax / len * 0.1;
            b.accelerationY = ay / len * 0.1;
            b.accelerationZ = az / len * 0.1;
            f = b;
        } else {
            f = new SmallFireballEntity(c.world, x, y, z, ax, ay, az);
        }
        c.world.addEntity(f);
        c.lines.add("cfire2 i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(ax) + " d:" + hex(ay) + " d:" + hex(az));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getGameRules().set("mobGriefing", "false");
            c.lines.add("rule i:1 i:0");
            PotionUtil.pinItemRandom(c, 223);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            int r = 14;
            ScenarioPvp.fill(c, px - r, py, pz - r, px + r, py + 12, pz + r, 0);
            ScenarioPvp.fill(c, px - r, py - 8, pz - r, px + r, py - 1, pz + r, 20);
            // a glass wall the far fireball ends in (natural terrain there would give the blast's fire a solid block to roll on)
            ScenarioPvp.fill(c, px - r, py, pz - r, px - r + 2, py + 12, pz + r, 20);
        }
        if (i == 4) mob(c, 90, c.p.x, py, c.p.z + 5.0);
        if (i == 6) {
            // the dispenser four blocks north of the player facing south, a fire charge in slot 0, its Random pinned
            dfill(c, px, py, pz - 4, 23, 3, 2);
            c.world.setBlockMetadata(px, py, pz - 4, 3, 2);
            c.lines.add("dmeta i:" + i + " i:" + px + " i:" + py + " i:" + (pz - 4) + " i:3 i:2");
            net.minecraft.item.ItemStack s = new net.minecraft.item.ItemStack(385, 5, 0);
            ((net.minecraft.block.entity.DispenserBlockEntity) c.world.getBlockEntity(px, py, pz - 4)).setItem(0, s);
            net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
            s.writeNbt(t);
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
            c.lines.add("ditem i:" + i + " i:" + px + " i:" + py + " i:" + (pz - 4) + " i:0 " + ServerProbe.hex(bo.toByteArray()));
            ServerProbe.pinDispenser(c.world, c.lines, px, py, pz - 4, 7000);
        }
        if (i == 69 || i == 149) PotionUtil.setHealth(c, 20.0F);
        double y = py + 0.8;
        if (i == 70) fire(c, 0, c.p.x + 3.5, y, c.p.z, -1.0, 0.0, 0.0);
        if (i == 90) fire(c, 0, c.p.x + 3.5, y, c.p.z + 5.0, -1.0, 0.0, 0.0);
        if (i == 110) {
            fire(c, 0, c.p.x - 9.0, py + 1.0, c.p.z - 9.0, 1.0, 0.0, 0.0);
            fire(c, 0, c.p.x - 7.0, py + 1.0, c.p.z - 9.0, -1.0, 0.0, 0.0);
        }
        if (i == 125) mob(c, 90, c.p.x, py, c.p.z + 5.0);
        if (i == 130) fire(c, 1, c.p.x + 3.5, y, c.p.z + 5.0, -1.0, 0.0, 0.0);
        if (i == 150) dfill(c, px, py + 1, pz - 4, 152, 0, 3);
        if (i == 158) dfill(c, px, py + 1, pz - 4, 0, 0, 3);
        if (i == 168) PotionUtil.setHealth(c, 5.0F);
        if (i == 170) fire(c, 0, c.p.x + 3.5, y, c.p.z, -1.0, 0.0, 0.0);
    }
}
