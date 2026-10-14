package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "storm" (D200): a thunderstorm and its lightning, difficulty normal (2). A flat grass platform is built around the
 * player at tick 2 ({@code wfill i:tick i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id i:meta i:flags}), and at tick 1 the weather is
 * set to rain and thunder for a long time ({@code wstorm i:tick i:rainTime i:thunderTime}: raining and thundering, the
 * gradients ramp up from 0, so it thunders for real from about tick 96).
 *
 * <p>Bolts the probe makes ({@code wbolt i:tick d:x d:y d:z}: {@code addGlobalEntity(new LightningBoltEntity(..))}):
 * <ul>
 * <li>65: at the player (5 fire damage and burning; the 60 ticks of spawn protection are over); a second player joins at 40;</li>
 * <li>115: the player gets Resistance V ({@code effect i:tick i:id i:duration i:amplifier}) against the charged creeper;</li>
 * <li>120: a pig, a creeper and a villager are placed 11 blocks east ({@code mobat}), a bolt strikes them at once (the pig
 * becomes a zombie pigman, the creeper is charged and comes to the player and blows up with twice the power);</li>
 * <li>130: a bolt on the zombie pigman (it burns not) and the villager;</li>
 * <li>160/170: a wooden house of planks, wool and leaves west of the player, and a bolt on top of it (fire at difficulty 2
 * on the planks, spreading in the rain);</li>
 * <li>200/201: a bolt over a free spot, and water placed at its feet one tick later: the bolt splashes (the draws of
 * {@code checkWaterCollisions} from its own Random, the sound);</li>
 * <li>320: {@code World.random.nextInt(100000)} is pinned to 0 for one tick ({@code wpin}): every ticking chunk's thunder
 * roll succeeds, so a bolt strikes at the LCG position in each of the 225 chunks around the player.</li>
 * </ul>
 * After each tick the bolts in {@code World.globalEntities} are recorded:
 * {@code gbolt i:tick i:networkId d:x d:y d:z i:stage i:fireAttempts l:seed l:randomSeed}.
 */
final class ScenarioStorm extends Scenario {
    int px, py, pz;
    java.lang.reflect.Field fStage, fFire, fRandom, fRandSeed;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta, int flags) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:" + flags);
    }

    void bolt(Ctx c, double x, double y, double z) {
        c.world.addGlobalEntity(new net.minecraft.entity.global.LightningBoltEntity(c.world, x, y, z));
        c.lines.add("wbolt i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z));
    }

    /** The bolts as they are after the previous tick. */
    void bolts(Ctx c, int tick) throws Exception {
        if (fStage == null) {
            fStage = Names.field(net.minecraft.entity.global.LightningBoltEntity.class, "stage");
            fStage.setAccessible(true);
            fFire = Names.field(net.minecraft.entity.global.LightningBoltEntity.class, "fireAttempts");
            fFire.setAccessible(true);
            fRandom = Names.field(net.minecraft.entity.Entity.class, "random");
            fRandom.setAccessible(true);
            fRandSeed = java.util.Random.class.getDeclaredField("seed");
            fRandSeed.setAccessible(true);
        }
        for (Object o : c.world.globalEntities) {
            net.minecraft.entity.global.LightningBoltEntity b = (net.minecraft.entity.global.LightningBoltEntity) o;
            long rs = ((java.util.concurrent.atomic.AtomicLong) fRandSeed.get(fRandom.get(b))).get();
            c.lines.add("gbolt i:" + tick + " i:" + b.networkId + " d:" + d(b.x) + " d:" + d(b.y) + " d:" + d(b.z) + " i:" + fStage.getInt(b)
                    + " i:" + fFire.getInt(b) + " l:" + b.seed + " l:" + rs);
        }
    }

    void before(Ctx c) throws Exception {
        if (c.i > 1) bolts(c, c.i - 1);
        standStill(c);
        if (c.i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(24000);
            c.world.getData().setThundering(true);
            c.world.getData().setThunderTime(24000);
            c.lines.add("wstorm i:1 i:24000 i:24000");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 12, py, pz - 12, px + 16, py + 8, pz + 12, 0, 0, 2);
            fill(c, px - 12, py - 1, pz - 12, px + 16, py - 1, pz + 12, 2, 0, 2);
        }
        if (c.i == 65) bolt(c, c.p.x, c.p.y, c.p.z);
        if (c.i == 115) {
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:115 i:11 i:100000 i:4");
        }
        if (c.i == 120) {
            D157.place(c, 90, px + 10.5, py, pz + 0.5, 0.0F);
            D157.place(c, 50, px + 11.5, py, pz + 0.5, 90.0F);
            D157.place(c, 120, px + 10.5, py, pz + 1.5, 180.0F);
            bolt(c, px + 11.0, py, pz + 1.0);
        }
        if (c.i == 130) {
            net.minecraft.entity.Entity pigman = D157.first(c, net.minecraft.entity.living.mob.monster.ZombiePigmanEntity.class);
            bolt(c, pigman.x, pigman.y, pigman.z);
        }
        if (c.i == 160) {
            fill(c, px - 9, py, pz + 3, px - 7, py + 1, pz + 5, 5, 0, 2);
            fill(c, px - 8, py, pz + 4, px - 8, py + 1, pz + 4, 0, 0, 2);
            fill(c, px - 10, py, pz + 3, px - 10, py, pz + 5, 35, 0, 2);
            fill(c, px - 9, py + 2, pz + 3, px - 7, py + 2, pz + 5, 18, 0, 2);
        }
        if (c.i == 170) bolt(c, px - 8 + 0.5, py + 3, pz + 4 + 0.5);
        if (c.i == 200) bolt(c, px - 4 + 0.5, py, pz - 6 + 0.5);
        if (c.i == 201) fill(c, px - 4, py, pz - 6, px - 4, py, pz - 6, 9, 0, 2);
        if (c.i == 320) PinRandom.world(c, 100000, 0);
        if (c.i == 321) PinRandom.world(c, 0, 0);
    }
}
