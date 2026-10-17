package oracle;

import java.util.Random;

import net.minecraft.entity.living.player.PlayerEntity;

/**
 * Variant "tntcarts" (B3, mass TNT minecart explosions): a pit (cobblestone walls, stone floor, 36 x 31 blocks cleared round the
 * player) with {@link #count} TNT minecarts packed in it - one per block on a grid, or jittered so that they push each other, or in two
 * layers - or on a grid of activator rails; ignited at tick 60 by a primed TNT dropped among them (ignition 0), by a fire block in
 * the cart at the corner (1), or by the redstone blocks under the rails (2, the carts prime and go off 80 ticks later). Item entities,
 * pigs, sheep, zombies and creepers lie about at 3 to 14 blocks, the first player wears iron armour with Blast Protection
 * ({@link #blastLevel}), the second player (no armour, from 42 at a seeded spot) does not; both are healed every 3 ticks so that
 * nobody dies. TNT blocks stand beside the pit (the blasts set them off). The blocks of a 36 x 14 x 31 box (cdelta), the packets of both
 * players, every entity's state and NBT hash are compared tick by tick.
 *
 * <p>Own records (replayed by {@code stage/blast.rs}): {@code bmob i:tick i:kind d:x d:y d:z f:yaw}, {@code bhealth i:tick f:hp},
 * {@code bp2health i:tick f:hp}, {@code beffect i:tick i:who i:id i:duration i:amplifier}, {@code bctnt i:tick d:x d:y d:z i:fuse i:lit}, {@code bitem i:tick d:x d:y d:z i:id i:count i:damage}.
 */
class ScenarioTntcarts extends EdgeBase {
    Random rnd;

    long seed() {
        return 7001L;
    }

    int count() {
        return 20;
    }

    /** 0: a walled pit, a cart per block; 1: the same, jittered by up to 0.15; 2: two layers (half the grid); 3: activator rails. */
    int layout() {
        return 0;
    }

    /** 0: a primed TNT dropped among the carts; 1: a fire block in the corner cart; 2: powered rails (layout 3). */
    int ignition() {
        return 0;
    }

    boolean night() {
        return false;
    }

    int blastLevel() {
        return 4;
    }

    /** The tick the ignition happens at. */
    int igniteAt() {
        return 60;
    }

    /** Where the second player stands (relative to the player). */
    double[] p2spot() {
        return new double[]{-4.5, 0.0, 6.5};
    }

    /** The larger box: x +-15, y -2..+11, z +-15. */
    @Override
    void box(Ctx c) {
        px = net.minecraft.util.math.MathHelper.floor(c.p.x);
        py = net.minecraft.util.math.MathHelper.floor(c.p.y);
        pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
        bx0 = px - 15;
        bx1 = px + 20;
        by0 = py - 2;
        by1 = py + 11;
        bz0 = pz - 15;
        bz1 = pz + 15;
        bw = bx1 - bx0 + 1;
        bh = by1 - by0 + 1;
        bd = bz1 - bz0 + 1;
        prev = new int[bw * bh * bd];
        snapshot(c, false);
        c.lines.add("cbox i:" + bx0 + " i:" + by0 + " i:" + bz0 + " i:" + bx1 + " i:" + by1 + " i:" + bz1);
    }

    net.minecraft.entity.Entity mob(Ctx c, int kind, double x, double y, double z, float yaw) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, yaw, 0.0F);
        c.world.addEntity(m);
        c.lines.add("bmob i:" + c.i + " i:" + kind + " d:" + D172.d(x) + " d:" + D172.d(y) + " d:" + D172.d(z) + " f:" + D172.f(yaw));
        return m;
    }

    void tnt(Ctx c, double x, double y, double z, int fuse, boolean lit) {
        net.minecraft.entity.PrimedTntEntity t = new net.minecraft.entity.PrimedTntEntity(c.world, x, y, z, lit ? c.p : null);
        t.fuseTimer = fuse;
        c.world.addEntity(t);
        c.lines.add("bctnt i:" + c.i + " d:" + D172.d(x) + " d:" + D172.d(y) + " d:" + D172.d(z) + " i:" + fuse + " i:" + (lit ? 1 : 0));
    }

    void bitem(Ctx c, double x, double y, double z, int id, int count, int damage) {
        c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, y, z, new net.minecraft.item.ItemStack(id, count, damage)));
        c.lines.add("bitem i:" + c.i + " d:" + D172.d(x) + " d:" + D172.d(y) + " d:" + D172.d(z) + " i:" + id + " i:" + count + " i:" + damage);
    }

    void heal1(Ctx c) {
        c.p.setHealth(20.0F);
        c.lines.add("bhealth i:" + c.i + " f:" + D172.f(20.0F));
    }

    void heal2(Ctx c, PlayerEntity p2) {
        p2.setHealth(20.0F);
        c.lines.add("bp2health i:" + c.i + " f:" + D172.f(20.0F));
    }

    /** Resistance IV (id 11, amplifier 3) for player {@code who} (0 first, 1 second): no blast kills anybody. */
    void resist(Ctx c, int who, PlayerEntity p) {
        p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 3));
        c.lines.add("beffect i:" + c.i + " i:" + who + " i:11 i:100000 i:3");
    }

    int cols, rows, x0, z0;

    void second(Ctx c) throws Exception {
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 == null) return;
        int i = c.i;
        if (i == 41) {
            PlayerProbe.queue2(c.conn2, c.lines, i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p2.x, p2.y, p2.y + 1.62, p2.z, p2.yaw, p2.pitch, true));
        }
        if (i == 43) resist(c, 1, p2);
        if (i == 42) {
            double[] s = p2spot();
            p2.setPositionAndAngles(c.p.x + s[0], c.p.y + s[1], c.p.z + s[2], 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + D172.d(p2.x) + " d:" + D172.d(p2.y) + " d:" + D172.d(p2.z) + " f:" + D172.f(p2.yaw) + " f:" + D172.f(p2.pitch));
        }
        if (i >= 42) {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            net.minecraft.network.packet.Packet mv = new net.minecraft.network.packet.PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue2(c.conn2, c.lines, i, mv);
            if (i % 3 == 0) heal2(c, p2);
        }
    }

    void build(Ctx c) {
        int n = count();
        int layers = layout() == 2 ? 2 : 1;
        int per = (n + layers - 1) / layers;
        cols = (int) Math.ceil(Math.sqrt(per));
        rows = (per + cols - 1) / cols;
        x0 = px + 6;
        z0 = pz - rows / 2;
        // the clearing, the floor
        fill(c, px - 15, py, pz - 15, px + 20, py + 12, pz + 15, 0);
        fill(c, px - 15, py - 1, pz - 15, px + 20, py - 1, pz + 15, 1);
        // the walls of the pit (two high); the rails layout has none
        if (layout() != 3) {
            fill(c, x0 - 1, py, z0 - 1, x0 + cols, py + 1, z0 - 1, 4);
            fill(c, x0 - 1, py, z0 + rows, x0 + cols, py + 1, z0 + rows, 4);
            fill(c, x0 - 1, py, z0, x0 - 1, py + 1, z0 + rows - 1, 4);
            fill(c, x0 + cols, py, z0, x0 + cols, py + 1, z0 + rows - 1, 4);
        } else {
            for (int r = 0; r < rows; r++) {
                for (int k = 0; k < cols; k++) put(c, x0 + k, py, z0 + r, 157, 1);
            }
        }
        // TNT blocks beside the pit and in the open: the blasts prime them
        fill(c, x0 + cols + 2, py, z0, x0 + cols + 2, py + 1, z0 + 2, 46);
        put(c, x0 - 3, py, z0 + rows + 1, 46, 0);
        put(c, x0 - 3, py + 1, z0 + rows + 1, 46, 0);
        // cover: a glass wall and a fence in front of the player on the way to the pit, a slab
        fill(c, px + 2, py, pz - 2, px + 2, py + 1, pz + 2, 20);
        fill(c, px + 3, py, pz - 1, px + 3, py, pz + 1, 85);
        put(c, px + 4, py, pz + 3, 44, 0);
        put(c, px + 4, py, pz - 3, 44, 8);
    }

    void fillCarts(Ctx c) {
        int n = count();
        int placed = 0;
        int layers = layout() == 2 ? 2 : 1;
        for (int layer = 0; layer < layers && placed < n; layer++) {
            for (int r = 0; r < rows && placed < n; r++) {
                for (int k = 0; k < cols && placed < n; k++) {
                    double x = x0 + k + 0.5, z = z0 + r + 0.5, y = py + layer * 0.75;
                    if (layout() == 1) {
                        x += (rnd.nextDouble() - 0.5) * 0.3;
                        z += (rnd.nextDouble() - 0.5) * 0.3;
                    }
                    cart(c, 3, x, y, z);
                    placed++;
                }
            }
        }
    }

    void extras(Ctx c) {
        int[] kinds = night() ? new int[]{90, 91, 54, 54, 50, 90} : new int[]{90, 91, 90, 91, 54, 50};
        for (int k = 0; k < 14; k++) {
            double a = rnd.nextDouble() * Math.PI * 2.0, r = 3.0 + rnd.nextDouble() * 11.0;
            double x = px + 0.5 + Math.cos(a) * r, z = pz + 0.5 + Math.sin(a) * r;
            // not inside the pit
            if (x > x0 - 1.5 && x < x0 + cols + 1.5 && z > z0 - 1.5 && z < z0 + rows + 1.5) {
                x = px + 0.5 - 4.0 - rnd.nextDouble() * 6;
            }
            mob(c, kinds[k % kinds.length], x, py, z, 90.0F * rnd.nextInt(4));
        }
        for (int k = 0; k < 16; k++) {
            double x = px - 9 + rnd.nextDouble() * 27, z = pz - 9 + rnd.nextDouble() * 19;
            int[] it = {4, 280, 5, 12, 263, 297, 321};
            bitem(c, x, py + 0.3, z, it[rnd.nextInt(it.length)], 1 + rnd.nextInt(5), 0);
        }
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 1) {
            rnd = new Random(seed());
            PotionUtil.pinItemRandom(c, 2017L + seed());
            D197.pinEnchantRandom(c, 20171L + seed());
            if (night()) {
                c.world.getData().setTimeOfDay(15000L);
                c.lines.add("wtime i:1 l:15000");
            }
        }
        if (i == 2) {
            stage(c);
            build(c);
        }
        if (i == 3) {
            resist(c, 0, c.p);
            if (blastLevel() > 0) {
                armor(c, 3, 306, 3, blastLevel());
                armor(c, 2, 307, 3, blastLevel());
                armor(c, 1, 308, 3, blastLevel());
                armor(c, 0, 309, 3, blastLevel());
            }
        }
        if (i >= 4 && i % 3 == 0) heal1(c);
        if (i == 5) fillCarts(c);
        if (i == 6) extras(c);
        second(c);
        if (i == igniteAt()) {
            switch (ignition()) {
                case 0:
                    tnt(c, x0 + cols / 2 + 0.5, py + 0.2, z0 + rows / 2 + 0.5, 4, false);
                    break;
                case 1:
                    cartPut(c, x0, py, z0, 51, 0, 2);
                    break;
                default:
                    for (int r = 0; r < rows; r++) power(c, x0 + cols / 2, py - 1, z0 + r);
                    break;
            }
        }
    }

    @Override
    boolean pnbt() {
        return true;
    }

    @Override
    boolean poolStats() {
        return true;
    }
}

final class ScenarioTntcarts20 extends ScenarioTntcarts {
}

final class ScenarioTntcarts50 extends ScenarioTntcarts {
    long seed() {
        return 7002L;
    }

    int count() {
        return 50;
    }

    int layout() {
        return 3;
    }

    int ignition() {
        return 2;
    }

    boolean night() {
        return true;
    }

    int blastLevel() {
        return 0;
    }
}

final class ScenarioTntcarts100 extends ScenarioTntcarts {
    long seed() {
        return 7003L;
    }

    int count() {
        return 100;
    }

    int layout() {
        return 1;
    }

    int ignition() {
        return 1;
    }

    int blastLevel() {
        return 2;
    }

    double[] p2spot() {
        return new double[]{-2.5, 0.0, 3.5};
    }
}

final class ScenarioTntcarts100b extends ScenarioTntcarts {
    long seed() {
        return 7004L;
    }

    int count() {
        return 100;
    }

    int layout() {
        return 2;
    }

    int ignition() {
        return 0;
    }

    boolean night() {
        return true;
    }

    int blastLevel() {
        return 0;
    }

    double[] p2spot() {
        return new double[]{3.5, 0.0, -6.5};
    }
}

final class ScenarioTntcarts100r extends ScenarioTntcarts {
    long seed() {
        return 7005L;
    }

    int count() {
        return 100;
    }

    int layout() {
        return 3;
    }

    int ignition() {
        return 2;
    }

    int blastLevel() {
        return 3;
    }
}
