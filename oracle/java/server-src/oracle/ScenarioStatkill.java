package oracle;

import net.minecraft.enchantment.Enchantment;
import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "statkill" (A1 part 1, the statistics and achievements the server sends): kills and pickups. A bow with Power 100
 * (one arrow kills) is drawn in full and shot along a roofed lane at two skeletons: one 57 blocks away (the "snipeSkeleton"
 * achievement at 50 blocks or more, and "killEnemy"), one 46 blocks away (killEnemy only). The pitch is solved by simulating the
 * arrow's flight. Then a diamond sword with Sharpness 100 kills a zombie ("killEnemy", "overkill", damage dealt, used sword) and
 * a cow, and item entities are dropped on the player: a log, leather, a diamond, a blaze rod ("mineWood", "killCow", "diamonds",
 * "blazeRod") and a stone (no achievement).
 */
final class ScenarioStatkill extends Scenario {
    int px, py, pz;
    int skelA = -1, skelB = -1;
    int[] near;

    static Enchantment ench(int id) {
        return Enchantment.BY_ID[id];
    }

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    /**
     * The pitch (degrees, negative looks up) at which a full-draw arrow shot from the player's eyes at {@code yaw} is at height
     * {@code targetY} when it has travelled {@code dist} blocks horizontally (the flight: position += motion, motion *= 0.99,
     * motionY -= 0.05 each tick; speed 3.0).
     */
    double solve(Ctx c, double yawDeg, double dist, double targetY) {
        double lo = -30.0, hi = 10.0;
        double yaw = Math.toRadians(yawDeg);
        for (int it = 0; it < 60; it++) {
            double mid = (lo + hi) / 2.0;
            double pitch = Math.toRadians(mid);
            double mx = -Math.sin(yaw) * Math.cos(pitch) * 3.0, mz = Math.cos(yaw) * Math.cos(pitch) * 3.0, my = -Math.sin(pitch) * 3.0;
            double x = 0.0, z = 0.0, y = c.p.y + 1.62 - 0.1;
            double h = 0.0;
            while (h < dist) {
                double nx = x + mx, nz = z + mz, ny = y + my;
                double seg = Math.sqrt((nx - x) * (nx - x) + (nz - z) * (nz - z));
                if (h + seg >= dist) {
                    y = y + (ny - y) * ((dist - h) / seg);
                    h = dist;
                    break;
                }
                h += seg;
                x = nx;
                z = nz;
                y = ny;
                mx *= 0.99;
                my *= 0.99;
                mz *= 0.99;
                my -= 0.05;
            }
            if (y > targetY) lo = mid;
            else hi = mid;
        }
        return (lo + hi) / 2.0;
    }

    /** A pen: stone walls on three sides (and a roof) around the cell column at (x, z); the front (towards the player) stays open. */
    void pen(Ctx c, int x0, int x1, int z) {
        PotionUtil.fill(c, x0, py, z - 1, x1, py + 2, z - 1, 1, 0);
        PotionUtil.fill(c, x0, py, z + 1, x1, py + 2, z + 1, 1, 0);
        PotionUtil.fill(c, x1, py, z, x1, py + 2, z, 1, 0);
        PotionUtil.fill(c, x0, py + 3, z - 1, x1, py + 3, z + 1, 1, 0);
    }

    void shoot(Ctx c, int skel) throws Exception {
        Entity e = entity(c, skel);
        if (e == null) throw new IllegalStateException("no skeleton");
        double dx = e.x - c.p.x, dz = e.z - c.p.z;
        float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
        float pitch = (float) solve(c, yaw, Math.sqrt(dx * dx + dz * dz), e.y + 0.9);
        c.lines.add("aim i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(pitch)));
        ScenarioBow.look(c, yaw, pitch);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        // the bow's sound pitch comes from the static Item.random
        if (i == 1) PotionUtil.pinItemRandom(c, 95L);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 3, px + 62, py + 8, pz + 8, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 3, px + 62, py - 1, pz + 8, 1, 0);
            pen(c, px + 54, px + 58, pz);
            pen(c, px + 43, px + 47, pz + 4);
        }
        if (i == 3) {
            skelA = D157.place(c, 51, px + 57.5, py, pz + 0.5, 90.0F).networkId;
            skelB = D157.place(c, 51, px + 46.5, py, pz + 4.5, 90.0F).networkId;
        }
        // the bow (Power 100: the arrow's damage is 128 and more) and the arrows
        if (i == 6) {
            ItemStack bow = new ItemStack(261, 1, 0);
            bow.addEnchantment(ench(48), 100);
            nbt(c, 0, bow);
            PotionUtil.give(c, 1, 262, 40, 0);
        }
        // skeleton A: 57 blocks
        if (i == 8) shoot(c, skelA);
        if (i == 10) ScenarioBow.useBow(c);
        if (i == 33) ScenarioBow.release(c);
        // skeleton B: 46 blocks
        if (i == 60) shoot(c, skelB);
        if (i == 62) ScenarioBow.useBow(c);
        if (i == 85) ScenarioBow.release(c);
        // the sword, a zombie and a cow next to the player
        if (i == 120) {
            ScenarioBow.look(c, 0.0F, 0.0F);
            ItemStack sword = new ItemStack(276, 1, 0);
            sword.addEnchantment(ench(16), 100);
            nbt(c, 2, sword);
            selectSlot(c, 2);
        }
        if (i == 122) {
            near = new int[]{D157.place(c, 54, px + 0.5 + 1.4, py, pz + 0.5, 90.0F).networkId, D157.place(c, 92, px + 0.5, py, pz + 0.5 + 1.4, 0.0F).networkId};
        }
        if (i == 124) interact(c, near[0], 1);
        if (i == 128) interact(c, near[1], 1);
        // items dropped on the player
        if (i == 140) {
            int[][] items = {{17, 1}, {334, 1}, {264, 1}, {369, 2}, {1, 1}};
            for (int k = 0; k < items.length; k++) {
                double x = c.p.x + 0.3 * (k - 2), z = c.p.z + 0.2;
                c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, c.p.y + 0.5, z, new ItemStack(items[k][0], items[k][1], 0)));
                c.lines.add("itemat i:" + c.i + " d:" + D157.d(x) + " d:" + D157.d(c.p.y + 0.5) + " d:" + D157.d(z) + " i:" + items[k][0] + " i:" + items[k][1] + " i:0");
            }
        }
    }
}
